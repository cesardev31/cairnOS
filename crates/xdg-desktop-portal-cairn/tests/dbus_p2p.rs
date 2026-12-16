//! Pruebas del portal sobre un par de sockets Unix, con un diálogo de guion
//! en lugar de `cairn-dialog`: guarda sus argumentos y responde lo pedido.

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use xdg_desktop_portal_cairn::OBJECT_PATH;
use xdg_desktop_portal_cairn::access::AccessPortal;
use xdg_desktop_portal_cairn::app_chooser::AppChooserPortal;
use xdg_desktop_portal_cairn::dialog::Dialogs;
use xdg_desktop_portal_cairn::file_chooser::FileChooserPortal;
use xdg_desktop_portal_cairn::settings::SettingsPortal;
use zbus::{ObjectPath, OwnedVariant, Variant};

type Dict = HashMap<String, OwnedVariant>;
type Options<'a> = HashMap<&'a str, Variant<'a>>;

struct Bench {
    dir: PathBuf,
    client: zbus::Connection,
    done: mpsc::Sender<()>,
    server: Option<thread::JoinHandle<()>>,
}

impl Bench {
    /// `answer`: cuerpo del guion que hace de diálogo.
    fn new(name: &str, answer: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("cairn-portal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("dialogo");
        std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n{answer}\n", dir.join("args").display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("desktop.conf"), "mode=light\nreduced_motion=true\n").unwrap();

        let (a, b) = UnixStream::pair().unwrap();
        let (done, wait) = mpsc::channel::<()>();
        let (dialogs, settings, defaults) =
            (Dialogs { program }, SettingsPortal { file: Some(dir.join("desktop.conf")) }, dir.join("mimeapps.list"));
        let server = thread::spawn(move || {
            let connection = zbus::block_on(async move {
                zbus::connection::Builder::unix_stream(a)
                    .server(zbus::Guid::generate())
                    .p2p()
                    .serve_at(OBJECT_PATH, settings.clone())
                    .serve_at(OBJECT_PATH, FileChooserPortal { dialogs: dialogs.clone() })
                    .serve_at(OBJECT_PATH, AccessPortal { dialogs: dialogs.clone() })
                    .serve_at(OBJECT_PATH, AppChooserPortal { dialogs, defaults })
                    .build()
                    .await
                    .map(|c| (c, settings))
                    .unwrap()
            });
            connection.1.watch(&connection.0).unwrap();
            let _ = wait.recv();
        });
        let client = zbus::block_on(async { zbus::connection::Builder::unix_stream(b).p2p().build().await.unwrap() });
        Self { dir, client, done, server: Some(server) }
    }

    fn proxy(&self, interface: &'static str) -> zbus::Proxy<'static> {
        zbus::block_on(zbus::Proxy::new(&self.client, "org.freedesktop.impl.portal.desktop.cairn", OBJECT_PATH, interface)).unwrap()
    }

    fn args(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("args")).unwrap().lines().map(str::to_string).collect()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = self.done.send(());
        if let Some(s) = self.server.take() {
            let _ = s.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn handle() -> ObjectPath<'static> {
    ObjectPath::try_from("/org/freedesktop/portal/desktop/request/1_1/t").unwrap()
}

fn strings(d: &Dict, key: &str) -> Vec<String> {
    d[key].try_clone().unwrap().try_into().unwrap()
}

#[test]
fn open_file_passes_options_and_returns_uris() {
    let b = Bench::new("abrir", r"printf '1\0/home/ana/foto 1.png\0/home/ana/b.png'");
    let p = b.proxy("org.freedesktop.impl.portal.FileChooser");
    let filters = vec![
        ("Todo".to_string(), vec![(0u32, "*".to_string())]),
        ("Imágenes".to_string(), vec![(1u32, "image/*".to_string()), (0, "*.svg".to_string())]),
    ];
    let options: Options = HashMap::from([
        ("multiple", Variant::from(true)),
        ("accept_label", Variant::from("_Subir")),
        ("current_folder", Variant::from(b"/home/ana\0".to_vec())),
        ("filters", Variant::from(filters.clone())),
        ("current_filter", Variant::from(filters[1].clone())),
    ]);
    let (code, results): (u32, Dict) =
        zbus::block_on(p.call("OpenFile", &(handle(), "com.discordapp.Discord", "", "Elige", options))).unwrap();
    assert_eq!(code, 0);
    assert_eq!(strings(&results, "uris"), ["file:///home/ana/foto%201.png", "file:///home/ana/b.png"]);
    let current: (String, Vec<(u32, String)>) = results["current_filter"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(current, filters[1]);
    assert_eq!(
        b.args(),
        [
            "open", "--title", "Elige", "--accept", "Subir", "--multiple", "--filter", "Todo\tglob:*", "--filter",
            "Imágenes\tmime:image/*\tglob:*.svg", "--current-filter", "1", "--folder", "/home/ana"
        ]
    );
}

#[test]
fn save_file_never_takes_a_path_from_the_app() {
    let b = Bench::new("guardar", r"printf '0\0/home/ana/x.txt'");
    let p = b.proxy("org.freedesktop.impl.portal.FileChooser");
    let options: Options = HashMap::from([("current_name", Variant::from("../../etc/passwd"))]);
    let (code, results): (u32, Dict) = zbus::block_on(p.call("SaveFile", &(handle(), "a.b.C", "", "", options))).unwrap();
    assert_eq!((code, strings(&results, "uris")), (0, vec!["file:///home/ana/x.txt".to_string()]));
    assert_eq!(b.args(), ["save", "--title", "Guardar", "--name", "passwd", "--current-filter", "0"]);
}

#[test]
fn cancelling_and_failing_are_different() {
    for (exit, expected) in [("exit 1", 1), ("exit 2", 2), ("printf 0", 2)] {
        let b = Bench::new(&format!("sale{expected}{}", exit.len()), exit);
        let p = b.proxy("org.freedesktop.impl.portal.FileChooser");
        let (code, results): (u32, Dict) =
            zbus::block_on(p.call("OpenFile", &(handle(), "", "", "", Options::new()))).unwrap();
        assert_eq!((code, results.len()), (expected, 0), "{exit}");
    }
}

#[test]
fn closing_the_request_closes_the_dialog() {
    let b = Bench::new("cierra", "exec sleep 30");
    let p = b.proxy("org.freedesktop.impl.portal.FileChooser");
    let client = b.client.clone();
    let closer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        zbus::block_on(client.call_method(None::<&str>, handle(), Some("org.freedesktop.impl.portal.Request"), "Close", &()))
            .map(|_| ())
    });
    let start = std::time::Instant::now();
    let (code, _): (u32, Dict) = zbus::block_on(p.call("OpenFile", &(handle(), "", "", "", Options::new()))).unwrap();
    assert_eq!(code, 1);
    assert!(start.elapsed() < Duration::from_secs(5));
    closer.join().unwrap().unwrap();
}

#[test]
fn access_depends_on_the_person() {
    for (exit, expected) in [("printf 0", 0), ("exit 1", 1)] {
        let b = Bench::new(&format!("permiso{expected}"), exit);
        let p = b.proxy("org.freedesktop.impl.portal.Access");
        let options: Options = HashMap::from([("icon", Variant::from("camera-web-symbolic")), ("deny_label", Variant::from("_No"))]);
        let (code, _): (u32, Dict) =
            zbus::block_on(p.call("AccessDialog", &(handle(), "a.b.C", "", "¿Usar la cámara?", "", "Detalle", options))).unwrap();
        assert_eq!(code, expected);
        assert_eq!(
            b.args(),
            [
                "ask", "--title", "Una aplicación", "--heading", "¿Usar la cámara?", "--body", "Detalle", "--icon",
                "Aperture", "--deny", "No"
            ]
        );
    }
}

#[test]
fn always_use_is_remembered_and_unknown_apps_are_refused() {
    let choose = |b: &Bench, choices: Vec<&str>| -> (u32, Dict) {
        let options: Options = HashMap::from([("content_type", Variant::from("x-scheme-handler/spotify"))]);
        let p = b.proxy("org.freedesktop.impl.portal.AppChooser");
        zbus::block_on(p.call("ChooseApplication", &(handle(), "", "", choices, options))).unwrap()
    };
    let b = Bench::new("siempre", r"printf '1\0com.spotify.Client'");
    let (code, results) = choose(&b, vec!["brave-browser", "com.spotify.Client"]);
    assert_eq!(code, 0);
    let choice: String = results["choice"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(choice, "com.spotify.Client");
    std::fs::remove_file(b.dir.join("args")).unwrap();
    assert_eq!(choose(&b, vec!["brave-browser", "com.spotify.Client"]).0, 0);
    assert!(!Path::new(&b.dir.join("args")).exists(), "la segunda vez no pregunta");
    // Si la app elegida ya no está entre las opciones, vuelve a preguntar.
    assert_eq!(choose(&b, vec!["brave-browser"]).0, 2);
    assert!(b.dir.join("args").exists());
}

#[test]
fn settings_follow_the_preferences_file() {
    let b = Bench::new("ajustes", "exit 1");
    let p = b.proxy("org.freedesktop.impl.portal.Settings");
    let scheme = || -> u32 {
        let v: OwnedVariant = zbus::block_on(p.call("Read", &("org.freedesktop.appearance", "color-scheme"))).unwrap();
        v.try_into().unwrap()
    };
    assert_eq!(scheme(), 2);
    let all: HashMap<String, Dict> = zbus::block_on(p.call("ReadAll", &(vec!["org.freedesktop.*"],))).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(u32::try_from(all["org.freedesktop.appearance"]["reduced-motion"].try_clone().unwrap()).unwrap(), 1);

    let mut changes = zbus::block_on(p.receive_signal("SettingChanged")).unwrap();
    std::fs::write(b.dir.join("nuevo"), "mode=dark\nreduced_motion=true\n").unwrap();
    std::fs::rename(b.dir.join("nuevo"), b.dir.join("desktop.conf")).unwrap();
    let message = zbus::block_on(std::future::poll_fn(|cx| {
        use zbus::export::futures_core::Stream;
        std::pin::Pin::new(&mut changes).poll_next(cx)
    }))
    .unwrap();
    let body = message.body();
    let (namespace, key, _): (String, String, OwnedVariant) = body.deserialize().unwrap();
    assert!(namespace.starts_with("org."), "{namespace} {key}");
    assert_eq!(scheme(), 1);
}
