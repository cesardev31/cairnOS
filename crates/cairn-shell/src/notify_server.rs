//! Servidor de notificaciones de escritorio (`org.freedesktop.Notifications`,
//! especificación 1.2) en el bus de sesión. Las aplicaciones (Brave,
//! `notify-send`, cualquier cliente de libnotify) envían aquí sus avisos y el
//! escritorio los muestra en la isla dinámica.
//!
//! Corre en un hilo propio con zbus; cada aviso llega al bucle del shell por
//! un canal y un byte en un socket que despierta su `poll`.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;

use zbus::interface;
use zbus::OwnedVariant;

/// Conexión al bus, para emitir las señales hacia las aplicaciones.
static CONNECTION: OnceLock<zbus::Connection> = OnceLock::new();

// Conservar las acciones anunciadas, también cuando se reemplaza un aviso.
static DEFAULT_ACTIONS: LazyLock<Mutex<HashMap<u32, bool>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn has_default_action(actions: &[String]) -> bool {
    actions.chunks_exact(2).any(|pair| pair[0] == "default")
}

const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";

/// El usuario pulsó la notificación: la aplicación recibe la acción
/// `default` (Brave enfoca la pestaña que la envió) y se da por cerrada.
pub fn invoke(id: u32) {
    let supported = DEFAULT_ACTIONS.lock().ok().and_then(|a| a.get(&id).copied()).unwrap_or(false);
    if supported && let Some(connection) = CONNECTION.get() {
        report("ActionInvoked", zbus::block_on(connection.emit_signal(None::<()>, PATH, IFACE, "ActionInvoked", &(id, "default"))));
    }
    closed(id, 2);
}

/// `NotificationClosed`: 2 descartada por el usuario, 3 cerrada por la aplicación.
pub fn closed(id: u32, reason: u32) {
    if let Ok(mut actions) = DEFAULT_ACTIONS.lock() { actions.remove(&id); }
    if let Some(connection) = CONNECTION.get() {
        report("NotificationClosed", zbus::block_on(connection.emit_signal(None::<()>, PATH, IFACE, "NotificationClosed", &(id, reason))));
    }
}

fn report(signal: &str, result: zbus::Result<()>) {
    if let Err(error) = result {
        eprintln!("{{\"shell\":\"notifications\",\"signal\":{signal:?},\"error\":{:?}}}", error.to_string());
    }
}

/// Mensajes del servidor al bucle del escritorio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// `entry` es la pista `desktop-entry` (p. ej. `brave-browser`).
    Notify { id: u32, app: String, entry: String, title: String, body: String },
    Close { id: u32 },
}

struct Server {
    tx: Sender<Event>,
    wake: Mutex<UnixStream>,
    next: AtomicU32,
}

impl Server {
    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            let _ = self.wake.lock().map(|mut s| s.write_all(&[1]));
        }
    }
}

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    /// Chromium (Brave) solo usa el servidor del sistema si anuncia `body` y
    /// `actions`; si falta alguna, pinta sus propias ventanas de aviso.
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "actions".into()]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        _expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.next.fetch_add(1, Ordering::Relaxed)
        };
        if let Ok(mut known) = DEFAULT_ACTIONS.lock() { known.insert(id, has_default_action(&actions)); }
        let entry = hints
            .get("desktop-entry")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
            .unwrap_or_default();
        self.send(Event::Notify { id, app: app_name, entry, title: summary, body: plain(&body) });
        id
    }

    fn close_notification(&self, id: u32) {
        self.send(Event::Close { id });
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("cairn-shell".into(), "CairnOS".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

/// El cuerpo admite un marcado mínimo; la isla muestra solo el texto.
pub fn plain(body: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in body.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(if c == '\n' { ' ' } else { c }),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
}

/// Arranca el servidor en segundo plano. Sin bus de sesión, o si otro proceso
/// ya tiene el nombre, el escritorio sigue sin notificaciones.
pub fn spawn(tx: Sender<Event>, wake: UnixStream) {
    std::thread::spawn(move || {
        let server = Server { tx, wake: Mutex::new(wake), next: AtomicU32::new(1) };
        let result: zbus::Result<()> = zbus::block_on(async move {
            let connection = zbus::connection::Builder::session()
                .name("org.freedesktop.Notifications")
                .serve_at("/org/freedesktop/Notifications", server)
                .build()
                .await?;
            let _ = CONNECTION.set(connection);
            eprintln!("{{\"shell\":\"notifications\",\"bus\":true}}");
            std::future::pending::<()>().await;
            Ok(())
        });
        if let Err(error) = result {
            eprintln!("{{\"shell\":\"notifications\",\"bus\":false,\"error\":{:?}}}", error.to_string());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{plain, has_default_action};

    #[test]
    fn only_an_advertised_default_action_opens_notification_content() {
        let action = |values: &[&str]| values.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(has_default_action(&action(&["default", "Abrir mensaje"])));
        assert!(!has_default_action(&action(&["reply", "Responder"])));
        assert!(!has_default_action(&action(&["reply", "default"])));
        assert!(!has_default_action(&action(&["default"])));
        assert!(!has_default_action(&[]));
    }

    #[test]
    fn markup_becomes_plain_text() {
        assert_eq!(plain("<b>Hola</b> &amp; adiós\nmundo"), "Hola & adiós mundo");
    }
}
