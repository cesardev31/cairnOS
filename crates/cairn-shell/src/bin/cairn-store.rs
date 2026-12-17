//! Tienda de CairnOS. `cairn-store [ARCHIVO]`: con un archivo descargado, abre
//! directamente la hoja para instalarlo.

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn main() {
    cairn_shell::clock::follow_system_zone();
    use std::io::Write;
    use std::os::unix::net::{UnixListener, UnixStream};
    let file = std::env::args_os().nth(1).map(|f| {
        let path = std::path::PathBuf::from(f);
        std::path::absolute(&path).unwrap_or(path)
    });
    // Si ya hay una tienda abierta, el archivo va a ella.
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
    let socket = runtime.map(|r| r.join("cairn-store.sock"));
    if let Some(socket) = &socket
        && let Ok(mut stream) = UnixStream::connect(socket)
    {
        let text = file.as_ref().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = stream.write_all(text.as_bytes());
        return;
    }
    let prefs = cairn_shell::preferences::load().unwrap_or_default();
    let mut store = cairn_shell::store::Store::new(prefs, "/usr/bin/cairn".into());
    store.start();
    if let Some(socket) = &socket {
        let _ = std::fs::remove_file(socket);
        if let Ok(listener) = UnixListener::bind(socket) {
            store.listen(listener);
        }
    }
    if let Some(path) = file {
        store.open_file(path);
    }
    let result = cairn_shell::app_window::run(store);
    if let Some(socket) = &socket {
        let _ = std::fs::remove_file(socket);
    }
    if let Err(e) = result {
        eprintln!("cairn-store: {e}");
        std::process::exit(1)
    }
}

#[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
fn main() {
    eprintln!("cairn-store necesita Linux y Wayland");
}
