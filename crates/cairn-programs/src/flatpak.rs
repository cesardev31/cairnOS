//! Flathub por cuenta. Flatpak valida las firmas y administra sus propios runtimes.
use serde_json::{json, Value};
use std::{io::{BufReader, Read}, path::{Path, PathBuf}, process::{Command, Stdio}};

const BIN: &str = "/usr/bin/flatpak";
const REPO: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

pub fn available() -> bool { Path::new(BIN).is_file() }

/// Idioma de la sesión; sin él, el del sistema, que es español.
fn locale() -> String {
    let value = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    value.filter(|v| !matches!(v.split('.').next(), Some("C" | "POSIX"))).unwrap_or_else(|| "es_CO.UTF-8".into())
}

fn command(args: &[&str]) -> Command {
    let mut cmd = Command::new(BIN);
    // Los accesos directos que exporta Flatpak abren la app con `cairn run`.
    // Con el idioma, Flatpak elige también qué traducciones descarga.
    cmd.env("LANG", locale());
    cmd.env("FLATPAK_BINARY", "/usr/bin/cairn").arg("--user").args(args);
    cmd
}

/// Motivo de un fallo: la última línea `error:` que escribió Flatpak.
fn reason(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("Flatpak no completó la operación").trim();
    line.strip_prefix("error: ").unwrap_or(line).to_owned()
}

fn output(args: &[&str]) -> Result<String, String> {
    let out = command(args).stdin(Stdio::null()).output().map_err(|e| format!("Flatpak: {e}"))?;
    if !out.status.success() {
        return Err(reason(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Avance de «Installing 2/9… ███ 45%», en milésimas del total.
fn fraction(line: &str) -> Option<u64> {
    let words = || line.split(|c: char| c.is_whitespace() || c == '…');
    let operation = words().find_map(|w| {
        let (a, b) = w.split_once('/')?;
        Some((a.parse::<u64>().ok()?, b.trim_end_matches('.').parse::<u64>().ok()?))
    });
    // Flatpak omite 1/1 y algunas traducciones separan el signo del número.
    let percent = line.split_once('%').and_then(|(left, _)| left.split_whitespace().last()?.parse::<u64>().ok());
    if operation.is_none() && (!line.contains('…') || percent.is_none()) { return None; }
    let (step, steps) = operation.unwrap_or((1, 1));
    let percent = percent.unwrap_or(0);
    (step > 0 && step <= steps && percent <= 100).then(|| ((step - 1) * 100 + percent) * 10 / steps)
}

/// Operación que cambia lo instalado. A la tienda se le cuenta el avance; en la
/// terminal se ve el de Flatpak.
fn transaction(args: &[&str]) -> Result<(), String> {
    let mut cmd = command(args);
    cmd.stdin(Stdio::null());
    if !crate::progress::wanted() {
        let status = cmd.status().map_err(|e| format!("Flatpak: {e}"))?;
        return if status.success() { Ok(()) } else { Err("Flatpak no completó la operación".into()) };
    }
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Flatpak: {e}"))?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        err.and_then(|mut e| e.read_to_end(&mut text).ok());
        text
    });
    let (mut line, mut last) = (Vec::new(), None);
    for byte in out.into_iter().flat_map(|o| BufReader::new(o).bytes()).map_while(Result::ok) {
        if !matches!(byte, b'\r' | b'\n') {
            line.push(byte);
            continue;
        }
        let now = fraction(&String::from_utf8_lossy(&line));
        line.clear();
        if now.is_some() && now != last {
            last = now;
            crate::progress::advance(now.unwrap_or(0));
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err(reason(&errors.join().unwrap_or_default())) }
}

fn setup() -> Result<(), String> {
    output(&["remote-add", "--if-not-exists", "flathub", REPO])?;
    let remotes = output(&["remotes", "--columns=name,url,options"])?;
    if !remotes.lines().any(|line| {
        let mut fields = line.split('\t');
        fields.next()==Some("flathub") && matches!(fields.next(),Some("https://dl.flathub.org/repo/" | "https://flathub.org/repo/"))
            && !line.contains("no-gpg-verify")
    }) {
        return Err("Comprueba la dirección y firma del repositorio Flathub".into());
    }
    Ok(())
}

pub fn id(name: &str) -> Option<&str> {
    let raw = name.strip_prefix("flathub:").unwrap_or(name);
    if raw.split('.').count() >= 3 && raw.split('.').all(|part| !part.is_empty()
        && !part.starts_with('-') && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))) {
        return Some(raw);
    }
    crate::sources::items().into_iter().find(|i| i.id==name && i.id!="ghostty" && !i.flathub.is_empty()).map(|i|i.flathub)
}

/// Permisos de pantalla de una app, leídos de sus metadatos.
fn sockets(metadata: &str) -> Vec<&str> {
    metadata.lines().find_map(|l| l.strip_prefix("sockets=")).map(|l| l.split(';').collect()).unwrap_or_default()
}

/// ¿Necesita un servidor X11? Solo si pide X11 y no Wayland: las que piden los dos
/// (Brave, Firefox, Discord…) y las de `fallback-x11` abren en Wayland.
fn wants_x11(id: &str, metadata: &str) -> bool {
    let sockets = sockets(metadata);
    sockets.contains(&"x11") && (!sockets.contains(&"wayland") || X11_CLIENTS.contains(&id))
}

/// Apps que piden Wayland pero cuya ventana principal solo funciona con X11:
/// el cliente de Steam y sus juegos de Proton.
const X11_CLIENTS: [&str; 1] = ["com.valvesoftware.Steam"];

/// Navegadores basados en Chromium: piden Wayland y X11, pero sin esta opción
/// eligen X11. Con ella usan Wayland si está (siempre, en CairnOS).
const CHROMIUM: [&str; 8] = ["com.brave.Browser", "com.google.Chrome", "com.google.ChromeDev", "org.chromium.Chromium",
    "io.github.ungoogled_software.ungoogled_chromium", "com.microsoft.Edge", "com.vivaldi.Vivaldi", "com.opera.Opera"];
const OZONE: &str = "--ozone-platform-hint=auto";

/// Argumentos de `flatpak run` con la opción de Wayland tras el id, si hace falta.
fn with_wayland(args: &[String], id: &str, metadata: &str) -> Vec<String> {
    let mut out = args.to_vec();
    if CHROMIUM.contains(&id) && sockets(metadata).contains(&"wayland") && !args.iter().any(|a| a.starts_with("--ozone-platform")) {
        if let Some(at) = args.iter().position(|a| !a.starts_with('-')) {
            out.insert(at + 1, OZONE.into());
        }
    }
    out
}

/// Comprueba que la app existe y dice si necesita X11.
pub fn prepare(id: &str) -> Result<bool, String> {
    setup()?;
    output(&["remote-info", "--show-metadata", "flathub", id])
        .map(|m| wants_x11(id, &m))
        .map_err(|e| format!("no se pudo consultar {id} en Flathub: {e}"))
}

pub fn install(id: &str) -> Result<(), String> {
    crate::progress::step("descargar", "Descargando desde Flathub…");
    transaction(&["install", "--app", "-y", "--or-update", "flathub", id])
}

pub fn remove(id: &str, data: bool) -> Result<(), String> {
    let mut args = vec!["uninstall", "--app", "-y"];
    if data { args.push("--delete-data"); }
    args.push(id);
    transaction(&args)
}

pub fn update() -> Result<(), String> {
    crate::progress::step("descargar", "Actualizando lo instalado desde Flathub…");
    transaction(&["update", "-y"])
}

/// Quita las bibliotecas compartidas que ya no usa ninguna app.
pub fn clean() -> Result<(), String> {
    if !root().is_some_and(|p| p.join("runtime").is_dir()) { return Ok(()); }
    transaction(&["uninstall", "--unused", "-y"])
}

/// Abre una app. `args` es lo que iría tras `flatpak run`: opciones, el
/// identificador y lo que reciba la app. Las de X11 comparten el servidor de la sesión.
pub fn run(args: &[String], satellite: Option<PathBuf>) -> Result<i32, String> {
    use std::os::unix::process::CommandExt;
    let id = args.iter().find(|a| !a.starts_with('-')).ok_or("uso: cairn run APP")?;
    let base = id.split('/').next().unwrap_or(id);
    let metadata = root().map(|p| p.join("app").join(base).join("current/active/metadata")).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let args = with_wayland(args, base, &metadata);
    let mut words = vec!["run"];
    words.extend(args.iter().map(String::as_str));
    let mut cmd = command(&words);
    if std::env::var_os("ELECTRON_OZONE_PLATFORM_HINT").is_none() {
        cmd.env("ELECTRON_OZONE_PLATFORM_HINT", "auto");
    }
    if !wants_x11(base, &metadata) || std::env::var_os("DISPLAY").is_some() {
        return Err(format!("Flatpak: {}", cmd.exec()));
    }
    let Some(satellite) = satellite else {
        return Err("falta la compatibilidad con X11; repárala con: cairn x11".into());
    };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).ok_or("falta XDG_RUNTIME_DIR")?;
    let number = crate::session_x11::display(&satellite, &runtime.join("cairn-x11"), activation_display)?;
    Err(format!("Flatpak: {}", cmd.env("DISPLAY", format!(":{number}")).exec()))
}

/// Publica el `DISPLAY` de la sesión en el entorno de activación de D-Bus, como
/// `dbus-update-activation-environment DISPLAY`: Steam se niega a abrir sin él
/// y los servicios que la app arranque por D-Bus usan su mismo servidor X11.
/// Solo al arrancar el servidor: abrir otra app no toca nada de esto.
pub fn activation_display(number: &str) {
    let mut send = std::process::Command::new("dbus-send");
    // Un lanzador de juegos puede llamar con el entorno recortado.
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() && let Ok(run) = std::env::var("XDG_RUNTIME_DIR") {
        send.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={run}/bus"));
    }
    let ok = send
        .args(activation_args(number))
        .stdout(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("cairn: no se pudo publicar DISPLAY en D-Bus");
        return;
    }
    // Lo nuevo solo vale para servicios que arrancan después. Steam pregunta el
    // DISPLAY a flatpak-portal: si ya corría sin él, se cierra y D-Bus lo vuelve
    // a arrancar, con el entorno nuevo, en cuanto alguien lo use.
    let wanted = format!("DISPLAY=:{number}");
    let uid = std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).ok();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let path = entry.path();
        let ours = std::fs::metadata(&path).map(|m| Some(std::os::unix::fs::MetadataExt::uid(&m)) == uid).unwrap_or(false);
        if !ours || std::fs::read_to_string(path.join("comm")).map(|c| c.trim() != "flatpak-portal").unwrap_or(true) {
            continue;
        }
        let environ = std::fs::read(path.join("environ")).unwrap_or_default();
        if !portal_needs_restart(&environ, &wanted) {
            continue;
        }
        if let Some(pid) = entry.file_name().to_str().and_then(|p| p.parse::<i32>().ok()) {
            let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
            eprintln!("{{\"cairn\":\"flatpak-portal\",\"restart\":{pid}}}");
        }
    }
}

/// El portal ya corre con otro DISPLAY (o ninguno).
fn portal_needs_restart(environ: &[u8], wanted: &str) -> bool {
    !environ.split(|b| *b == 0).any(|var| var == wanted.as_bytes())
}

fn activation_args(number: &str) -> Vec<String> {
    ["--session", "--print-reply", "--type=method_call", "--dest=org.freedesktop.DBus", "/org/freedesktop/DBus",
     "org.freedesktop.DBus.UpdateActivationEnvironment"]
        .into_iter().map(String::from)
        .chain([format!("dict:string:string:DISPLAY,:{number}")])
        .collect()
}

fn root() -> Option<PathBuf> {
    std::env::var_os("FLATPAK_USER_DIR").map(PathBuf::from).or_else(||
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .map(|p| p.join("flatpak")))
}

pub fn installed() -> Result<Vec<Value>,String> {
    if !available() || !root().is_some_and(|p|p.join("app").is_dir()) { return Ok(vec![]); }
    let lines = output(&["list","--app","--columns=application,name,description,version,origin"])?;
    Ok(lines.lines().filter_map(|line| {
        let mut f = line.split('\t');
        let id=f.next()?;
        let title=f.next()?;
        let summary=f.next().unwrap_or_default();
        let version=f.next().unwrap_or_default();
        (f.next()==Some("flathub")).then(||json!({"id":id,"title":title,"summary":summary,"version":version,"entries":entries(id)}))
    }).collect())
}

/// Entradas de escritorio que publica una app instalada.
fn entries(id: &str) -> Vec<String> {
    let directory = root().map(|p| p.join("app").join(id).join("current/active/export/share/applications"));
    let mut list: Vec<String> = directory.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".desktop")?.to_owned()))
        .collect();
    // Primero la principal, que se llama como la app.
    list.sort_by_key(|e| (e != id, e.clone()));
    list
}

pub fn has(id: &str) -> bool {
    root().is_some_and(|p|p.join("app").join(id).join("current").exists())
}

fn category(component: &str) -> &'static str {
    for (tag, key) in [("Game","games"),("Development","dev"),("Office","office"),("Graphics","create"),
        ("AudioVideo","media"),("Audio","media"),("Video","media"),("Network","internet"),
        ("Education","education"),("Science","education"),("Utility","util"),("System","util"),("Settings","util")] {
        if component.contains(&format!("<category>{tag}</category>")) { return key; }
    }
    "other"
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// Texto de `<tag>`, en el idioma pedido si lo hay.
fn localized(head: &str, tag: &str, languages: &[&str]) -> Option<String> {
    let find = |open: &str| Some(unescape(head.split_once(open)?.1.split_once('<')?.0.trim())).filter(|t| !t.is_empty());
    languages.iter().find_map(|l| find(&format!("<{tag} xml:lang=\"{l}\">"))).or_else(|| find(&format!("<{tag}>")))
}

/// Apps de un índice AppStream de Flathub. Los complementos y las bibliotecas no
/// llevan un paquete `app/…`, así que quedan fuera.
fn parse(xml: &str, languages: &[&str]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    xml.split("<component ").skip(1).filter_map(|component| {
        let bundle = component.split_once("<bundle ")?.1.split_once('>')?.1;
        let id = bundle.strip_prefix("app/")?.split('/').next()?;
        let opening = component.split_once('>')?.0;
        if opening.contains("type=\"addon\"") || opening.contains("date_eol=") || self::id(id) != Some(id) || !seen.insert(id) { return None; }
        // El nombre y el resumen van antes que los del desarrollador y la descripción.
        let head = component.split("<developer").next()?.split("<description").next()?;
        let release = component.split_once("<release ").and_then(|r| r.1.split_once('>')).map_or("", |r| r.0);
        let version = release.split_once("version=\"").and_then(|v| v.1.split_once('"')).map_or("", |v| v.0);
        Some(json!({"id": id, "title": localized(head, "name", languages)?, "summary": localized(head, "summary", languages).unwrap_or_default(),
            "version": version, "category": category(component)}))
    }).collect()
}

/// Catálogo completo. El índice se renueva cada día; si ya hay uno, se entrega
/// enseguida y el nuevo llega por detrás.
pub fn catalog() -> Result<Value, String> {
    let directory = root().ok_or("falta HOME")?.join("appstream/flathub/x86_64");
    let active = directory.join("active");
    let xml = active.join("appstream.xml");
    if !xml.is_file() {
        setup()?;
        output(&["update", "--appstream", "flathub"])?;
    } else if !directory.join(".timestamp").metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 86400) {
        let _ = command(&["update", "--appstream", "flathub"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
    let data = std::fs::read_to_string(xml).map_err(|e| format!("índice de Flathub: {e}"))?;
    let locale = locale();
    let full = locale.split('.').next().unwrap_or_default();
    let apps = parse(&data, &[full, full.split('_').next().unwrap_or_default()]);
    if apps.is_empty() { return Err("Flathub no devolvió aplicaciones".into()); }
    Ok(json!({"icons": active.join("icons/128x128"), "apps": apps}))
}

#[test]
fn identifiers() {
    assert_eq!(id("firefox"),Some("org.mozilla.firefox"));
    assert_eq!(id("flathub:org.gnome.Calculator"),Some("org.gnome.Calculator"));
    for name in ["git","../etc/passwd","--app.test.demo","foo..bar","org.test.Bad/branch"] {
        assert!(id(name).is_none());
    }
}

pub fn info(id: &str) -> Result<(), String> {
    setup()?;
    println!("{}", output(&["remote-info", "flathub", id])?.trim());
    Ok(())
}

#[test]
fn progress_of_every_operation_adds_up() {
    assert_eq!(fraction("Installing 1/4… ██ 50%  1.2 MB/s"), Some(125));
    assert_eq!(fraction("Instalando 4/4…  100%"), Some(1000));
    assert_eq!(fraction("Instalando… ███ 42 %  1 MB/s"), Some(420));
    assert_eq!(fraction("Installing… ███ 65%"), Some(650));
    assert_eq!(fraction("Instalando 2/4… 20 %"), Some(300));
    for line in ["Installing 5/4… 10%", "Installation complete.", "org.gnome.Platform/x86_64/51"] {
        assert_eq!(fraction(line), None);
    }
}

#[test]
fn only_apps_enter_the_catalog() {
    let xml = r#"<components><component type="desktop-application"><id>org.test.One.desktop</id><name>One &amp; Two</name><name xml:lang="es">Uno</name>
        <summary>First</summary><developer id="x"><name>Dev</name></developer><categories><category>Game</category></categories>
        <releases><release type="stable" version="1.2"/></releases><bundle type="flatpak" runtime="r">app/org.test.One/x86_64/stable</bundle></component>
        <component type="addon"><id>org.test.One.Plugin</id><name>P</name><bundle type="flatpak">runtime/org.test.One.Plugin/x86_64/stable</bundle></component></components>"#;
    let spanish = parse(xml, &["es_CO", "es"]);
    assert_eq!(spanish.len(), 1);
    assert_eq!((spanish[0]["title"].as_str(), spanish[0]["summary"].as_str()), (Some("Uno"), Some("First")));
    assert_eq!((spanish[0]["version"].as_str(), spanish[0]["category"].as_str()), (Some("1.2"), Some("games")));
    assert_eq!(parse(xml, &["en"])[0]["title"], "One & Two");
}

#[test]
fn x11_is_only_for_apps_that_need_it() {
    assert!(wants_x11("a.b", "[Context]\nsockets=x11;pulseaudio;\n"));
    assert!(!wants_x11("a.b", "[Context]\nsockets=x11;wayland;pulseaudio;\n"));
    assert!(!wants_x11("a.b", "[Context]\nsockets=fallback-x11;wayland;\n"));
    assert!(wants_x11("com.valvesoftware.Steam", "[Context]\nsockets=pulseaudio;wayland;x11;\n"));
}

#[test]
fn chromium_browsers_open_in_wayland() {
    let both = "[Context]\nsockets=x11;wayland;\n";
    let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let exported = args(&["--branch=stable", "--command=brave", "com.brave.Browser", "@@u", "%U", "@@"]);
    assert_eq!(with_wayland(&exported, "com.brave.Browser", both),
        args(&["--branch=stable", "--command=brave", "com.brave.Browser", OZONE, "@@u", "%U", "@@"]));
    // Otras apps, las que no piden Wayland o las que ya traen la opción, no cambian.
    let firefox = args(&["org.mozilla.firefox"]);
    assert_eq!(with_wayland(&firefox, "org.mozilla.firefox", both), firefox);
    let chrome = args(&["com.google.Chrome"]);
    assert_eq!(with_wayland(&chrome, "com.google.Chrome", "[Context]\nsockets=x11;\n"), chrome);
    let own = args(&["com.google.Chrome", "--ozone-platform=x11"]);
    assert_eq!(with_wayland(&own, "com.google.Chrome", both), own);
}

#[cfg(test)]
mod activation_tests {
    #[test]
    fn publica_display_en_la_activacion_de_dbus() {
        let args = super::activation_args("3");
        assert!(args.contains(&"org.freedesktop.DBus.UpdateActivationEnvironment".to_string()));
        assert_eq!(args.last().unwrap(), "dict:string:string:DISPLAY,:3");
    }

    #[test]
    fn el_portal_sin_display_se_reinicia() {
        assert!(super::portal_needs_restart(b"HOME=/h\0PATH=/bin\0", "DISPLAY=:3"));
        assert!(super::portal_needs_restart(b"DISPLAY=:1\0", "DISPLAY=:3"));
        assert!(!super::portal_needs_restart(b"HOME=/h\0DISPLAY=:3\0", "DISPLAY=:3"));
    }
}
