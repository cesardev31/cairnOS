//! `org.freedesktop.impl.portal.ScreenCast`: compartir la pantalla o una ventana.
//!
//! La persona elige qué se comparte. La elección solo se reutiliza mientras la
//! app siga abierta y si ella lo pide: los navegadores abren una sesión para la
//! vista previa y otra para compartir, y sin esto preguntarían dos veces.
//! Cada fuente la envía un proceso `cairn-screencast`, que termina al cerrarse
//! su entrada estándar. Mientras se comparte hay un aviso que permite pararlo.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

use cairn_shell::apps::catalog;
use zbus::{Connection, ObjectPath, ObjectServer, OwnedVariant, Variant, interface};

use crate::dialog::{CANCELLED, Dialogs, FAILED, OK, Outcome, offload};
use crate::notification::{Blocking, NAME, PATH};
use crate::{Dict, identify, option};

const MONITOR: u32 = 1;
const WINDOW: u32 = 2;
const CURSOR_HIDDEN: u32 = 1;
const CURSOR_EMBEDDED: u32 = 2;

#[derive(Default)]
struct Cast {
    types: u32,
    multiple: bool,
    cursor: bool,
    persist: bool,
    /// Fuentes que eligió la persona en una sesión anterior de la misma app.
    restore: Vec<String>,
    /// Entradas de los emisores: soltarlas los detiene.
    running: Vec<ChildStdin>,
    notice: Option<u32>,
}

#[derive(Clone)]
pub struct ScreenCastPortal {
    pub dialogs: Dialogs,
    pub program: PathBuf,
    /// Por ruta del objeto `Session`.
    casts: Arc<Mutex<HashMap<String, Cast>>>,
}

/// Algo que se puede compartir, según `cairn-screencast --list`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Source {
    id: String,
    app_id: String,
    title: String,
}

impl Source {
    fn parse(line: &str) -> Option<Self> {
        let mut parts = line.splitn(3, '\t').map(str::to_string);
        Some(Self { id: parts.next().filter(|id| id.contains(':'))?, app_id: parts.next()?, title: parts.next()? })
    }

    fn kind(&self) -> u32 {
        if self.id.starts_with("output:") { MONITOR } else { WINDOW }
    }

    /// Opción para `cairn-dialog`: id, título, detalle y dibujo.
    fn choice(&self) -> String {
        if self.kind() == MONITOR {
            return format!("{}\tToda la pantalla\t{}\tMonitor", self.id, self.title);
        }
        let title = if self.title.is_empty() { "Ventana sin título" } else { &self.title };
        format!("{}\t{title}\tVentana\tapp:{}", self.id, self.app_id)
    }
}

/// Quien guarda la elección es `xdg-desktop-portal`, que la ata a la app.
const VENDOR: &str = "CairnOS";

fn restore_data(ids: Vec<String>) -> Option<OwnedVariant> {
    Variant::from((VENDOR, 1u32, Variant::from(ids))).try_into().ok()
}

fn restored(options: &Dict) -> Vec<String> {
    let Some(Variant::Structure(data)) = options.get("restore_data").map(|v| &**v) else { return Vec::new() };
    let [Variant::Str(vendor), Variant::U32(1), Variant::Variant(ids)] = data.fields() else { return Vec::new() };
    if vendor.as_str() != VENDOR {
        return Vec::new();
    }
    ids.try_clone().ok().and_then(|ids| Vec::try_from(ids).ok()).unwrap_or_default()
}

fn sources(program: &Path, types: u32) -> Option<Vec<Source>> {
    let output = Command::new(program).arg("--list").stdin(Stdio::null()).stderr(Stdio::inherit()).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let list = text.lines().filter_map(Source::parse).filter(|s| s.kind() & types != 0);
    output.status.success().then(|| list.collect())
}

/// Lanza un emisor y espera a que publique su nodo: (nodo, ancho, alto).
fn launch(program: &Path, source: &str, cursor: bool) -> Option<(Child, u32, [i32; 2])> {
    let mut command = Command::new(program);
    command.args(["--source", source]).stdin(Stdio::piped()).stdout(Stdio::piped());
    if cursor {
        command.arg("--cursor");
    }
    let mut child = command.spawn().inspect_err(|e| eprintln!("xdg-desktop-portal-cairn: {}: {e}", program.display())).ok()?;
    let mut line = String::new();
    // Si falla, cierra la salida y la línea llega vacía.
    let read = child.stdout.take().map(|out| BufReader::new(out).read_line(&mut line));
    let mut numbers = line.split_whitespace().map(|n| n.parse::<u32>().ok());
    let mut next = || numbers.next().flatten();
    match (read, next(), next(), next()) {
        (Some(Ok(_)), Some(node), Some(w), Some(h)) => Some((child, node, [w as i32, h as i32])),
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

/// Objeto `Session`: la app (o el portal, si la app muere) lo cierra.
struct Session {
    portal: ScreenCastPortal,
    path: String,
}

#[interface(name = "org.freedesktop.impl.portal.Session")]
impl Session {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }

    async fn close(&self, #[zbus(connection)] connection: &Connection, #[zbus(object_server)] server: &ObjectServer) {
        self.portal.stop(connection, &self.path).await;
        let _ = server.remove::<Session, _>(self.path.as_str()).await;
    }
}

impl ScreenCastPortal {
    pub fn new(dialogs: Dialogs) -> Self {
        Self { dialogs, program: "/usr/bin/cairn-screencast".into(), casts: Arc::default() }
    }

    /// Detiene los emisores y retira el aviso. `false` si ya estaba cerrada.
    async fn stop(&self, connection: &Connection, path: &str) -> bool {
        let Some(cast) = self.casts.lock().ok().and_then(|mut c| c.remove(path)) else { return false };
        let notice = cast.notice;
        drop(cast);
        if let Some(number) = notice {
            let _ = connection.call_method(Some(NAME), PATH, Some(NAME), "CloseNotification", &(number,)).await;
        }
        true
    }

    /// Cierra la sesión desde este lado y lo comunica a la app.
    async fn end(&self, connection: &Connection, path: &str) {
        if !self.stop(connection, path).await {
            return;
        }
        let interface = "org.freedesktop.impl.portal.Session";
        if let Err(e) = connection.emit_signal(None::<()>, path, interface, "Closed", &()).await {
            eprintln!("xdg-desktop-portal-cairn: {path}: {e}");
        }
        let _ = connection.object_server().remove::<Session, _>(path).await;
    }

    /// Tocar el aviso deja de compartir.
    pub fn watch(&self, connection: &Connection) -> zbus::Result<()> {
        let (portal, connection) = (self.clone(), connection.clone());
        let clicks = zbus::block_on(async {
            zbus::Proxy::new(&connection, NAME, PATH, NAME).await?.receive_signal("ActionInvoked").await
        })?;
        std::thread::spawn(move || {
            for message in Blocking(clicks) {
                let Ok((number, _)) = message.body().deserialize::<(u32, String)>() else { continue };
                let path = portal
                    .casts
                    .lock()
                    .ok()
                    .and_then(|c| c.iter().find(|(_, c)| c.notice == Some(number)).map(|(p, _)| p.clone()));
                if let Some(path) = path {
                    zbus::block_on(portal.end(&connection, &path));
                }
            }
        });
        Ok(())
    }

    /// Pregunta qué compartir y devuelve los identificadores elegidos.
    async fn ask(&self, server: &ObjectServer, handle: ObjectPath<'_>, app_id: &str, sources: &[Source], multiple: bool) -> Result<Vec<String>, u32> {
        let body = match identify(app_id, &catalog()) {
            Some((_, name)) => format!("{name} verá lo que elijas aquí."),
            None => "Se verá hasta que dejes de compartir.".into(),
        };
        let mut args: Vec<OsString> = [
            "ask", "--title", "Compartir pantalla", "--heading", "¿Qué quieres compartir?", "--body", &body,
            "--icon", "Monitor", "--accept", "Compartir", "--deny", "Cancelar",
        ]
        .map(OsString::from)
        .into();
        // Sin nada preseleccionado: un Intro tecleado por accidente no comparte.
        if multiple {
            args.push("--multiple".into());
        }
        for source in sources {
            args.extend(["--choice".into(), source.choice().into()]);
        }
        match self.dialogs.run(server, handle, args).await {
            // El primer campo es «recordar», que aquí no se ofrece.
            Outcome::Accepted(fields) => Ok(fields.iter().skip(1).filter_map(|f| f.to_str().map(str::to_string)).collect()),
            other => Err(other.code()),
        }
    }

    async fn announce(&self, connection: &Connection, app_id: &str, what: &str) -> Option<u32> {
        let (entry, name) = identify(app_id, &catalog()).unwrap_or_else(|| (String::new(), "CairnOS".into()));
        let hints: HashMap<&str, Variant<'_>> = HashMap::from([("desktop-entry", Variant::from(entry))]);
        let (title, body) = ("Compartiendo", format!("{what} · toca para parar"));
        let reply = connection
            .call_method(Some(NAME), PATH, Some(NAME), "Notify", &(name, 0u32, "", title, body, vec!["default", "Dejar de compartir"], hints, -1i32))
            .await;
        match reply {
            Ok(reply) => reply.body().deserialize().ok(),
            Err(e) => {
                eprintln!("xdg-desktop-portal-cairn: aviso de pantalla compartida: {e}");
                None
            }
        }
    }
}

#[interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl ScreenCastPortal {
    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        MONITOR | WINDOW
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        CURSOR_HIDDEN | CURSOR_EMBEDDED
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        5
    }

    async fn create_session(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        _handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        _app_id: &str,
        _options: Dict,
    ) -> (u32, Dict) {
        let path = session_handle.to_string();
        if !matches!(server.at(path.as_str(), Session { portal: self.clone(), path: path.clone() }).await, Ok(None)) {
            return (FAILED, Dict::new());
        }
        let cast = Cast { types: MONITOR, ..Default::default() };
        self.casts.lock().expect("sesiones").insert(path.clone(), cast);
        let id = OwnedVariant::try_from(Variant::from(path)).map(|v| Dict::from([("session_id".into(), v)]));
        (OK, id.unwrap_or_default())
    }

    fn select_sources(&self, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, _app_id: &str, options: Dict) -> (u32, Dict) {
        let mut casts = self.casts.lock().expect("sesiones");
        let Some(cast) = casts.get_mut(session_handle.as_str()) else { return (FAILED, Dict::new()) };
        cast.types = option(&options, "types").unwrap_or(MONITOR);
        cast.multiple = option(&options, "multiple").unwrap_or(false);
        cast.cursor = option(&options, "cursor_mode") == Some(CURSOR_EMBEDDED);
        cast.persist = option(&options, "persist_mode").unwrap_or(0u32) > 0;
        cast.restore = restored(&options);
        (OK, Dict::new())
    }

    #[allow(clippy::too_many_arguments)]
    async fn start(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
        handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        app_id: &str,
        _parent_window: &str,
        _options: Dict,
    ) -> (u32, Dict) {
        let path = session_handle.to_string();
        let wanted = self.casts.lock().expect("sesiones").get(&path).map(|c| (c.types, c.multiple, c.cursor, c.persist, c.restore.clone()));
        let Some((types, multiple, cursor, persist, restore)) = wanted else { return (FAILED, Dict::new()) };
        let program = self.program.clone();
        let Some(sources) = offload(move || sources(&program, types)).await.filter(|s| !s.is_empty()) else {
            return (FAILED, Dict::new());
        };
        // Todo lo elegido antes debe seguir existiendo; si no, se pregunta.
        let again = !restore.is_empty() && restore.iter().all(|id| sources.iter().any(|s| s.id == *id));
        let picked = if again {
            restore
        } else {
            match self.ask(server, handle, app_id, &sources, multiple).await {
                Ok(ids) => ids,
                Err(code) => return (code, Dict::new()),
            }
        };
        let chosen: Vec<Source> = sources.into_iter().filter(|s| picked.contains(&s.id)).collect();
        if chosen.is_empty() {
            return (CANCELLED, Dict::new());
        }
        let ids = chosen.iter().map(|s| s.id.clone()).collect();
        let what = match chosen.as_slice() {
            [one] if one.kind() == MONITOR => "Toda la pantalla".to_string(),
            [one] if !one.title.is_empty() => format!("«{}»", one.title),
            [_] => "Una ventana".into(),
            many => format!("{} fuentes", many.len()),
        };

        let program = self.program.clone();
        let launched = offload(move || {
            let mut out = Vec::new();
            for source in chosen {
                // Si uno falla, soltar los demás los detiene.
                out.push((source.kind(), launch(&program, &source.id, cursor)?));
            }
            Some(out)
        })
        .await;
        let Some(launched) = launched else { return (FAILED, Dict::new()) };

        let mut streams: Vec<(u32, HashMap<&str, Variant<'_>>)> = Vec::new();
        let mut children = Vec::new();
        let mut inputs = Vec::new();
        for (kind, (mut child, node, [w, h])) in launched {
            let mut properties = HashMap::from([("size", Variant::from((w, h))), ("source_type", Variant::from(kind))]);
            if kind == MONITOR {
                properties.insert("position", Variant::from((0i32, 0i32)));
            }
            streams.push((node, properties));
            inputs.extend(child.stdin.take());
            children.push(child);
        }
        {
            let mut casts = self.casts.lock().expect("sesiones");
            // La app pudo cerrar la sesión mientras se elegía.
            let Some(cast) = casts.get_mut(&path) else { return (CANCELLED, Dict::new()) };
            cast.running = inputs;
        }
        // Si se cierra la ventana compartida, se acaba la sesión.
        let (portal, bus, session) = (self.clone(), connection.clone(), path.clone());
        std::thread::spawn(move || {
            for mut child in children {
                let _ = child.wait();
            }
            zbus::block_on(portal.end(&bus, &session));
        });
        let notice = self.announce(connection, app_id, &what).await;
        let alive = self.casts.lock().expect("sesiones").get_mut(&path).map(|cast| cast.notice = notice).is_some();
        if let (false, Some(number)) = (alive, notice) {
            let _ = connection.call_method(Some(NAME), PATH, Some(NAME), "CloseNotification", &(number,)).await;
        }
        let Ok(streams) = OwnedVariant::try_from(Variant::from(streams)) else { return (FAILED, Dict::new()) };
        let mut results = Dict::from([("streams".into(), streams)]);
        // 1: solo mientras la app siga abierta, aunque pida más.
        if persist && let (Some(data), Ok(mode)) = (restore_data(ids), OwnedVariant::try_from(Variant::from(1u32))) {
            results.extend([("restore_data".into(), data), ("persist_mode".into(), mode)]);
        }
        (OK, results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_can_be_restored() {
        // La firma que exige el portal.
        assert_eq!(restore_data(vec!["x".into()]).unwrap().value_signature().to_string(), "(suv)");
        let options = Dict::from([("restore_data".into(), restore_data(vec!["output:eDP-1".into()]).unwrap())]);
        assert_eq!(restored(&options), ["output:eDP-1"]);
        let foreign = Variant::from(("GNOME", 1u32, Variant::from(vec!["x"])));
        assert!(restored(&Dict::from([("restore_data".into(), foreign.try_into().unwrap())])).is_empty());
    }

    #[test]
    fn sources_become_choices() {
        let screen = Source::parse("output:eDP-1\t\t1920 × 1080").unwrap();
        assert_eq!(screen.choice(), "output:eDP-1\tToda la pantalla\t1920 × 1080\tMonitor");
        let window = Source::parse("window:ab12\tbrave-browser\tCairnOS").unwrap();
        assert_eq!((window.kind(), window.choice().as_str()), (WINDOW, "window:ab12\tCairnOS\tVentana\tapp:brave-browser"));
        assert_eq!(Source::parse("basura"), None);
    }
}
