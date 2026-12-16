//! Tienda de CairnOS. `cairn-store [ARCHIVO]`: con un archivo descargado, abre
//! directamente la hoja para instalarlo.

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn main() {
    cairn_shell::clock::follow_system_zone();
    let prefs = cairn_shell::preferences::load().unwrap_or_default();
    let mut store = cairn_shell::store::Store::new(prefs, "/usr/bin/cairn".into());
    store.start();
    if let Some(file) = std::env::args_os().nth(1) {
        let path = std::path::PathBuf::from(file);
        store.open_file(std::path::absolute(&path).unwrap_or(path));
    }
    if let Err(e) = cairn_shell::app_window::run(store) {
        eprintln!("cairn-store: {e}");
        std::process::exit(1)
    }
}

#[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
fn main() {
    eprintln!("cairn-store necesita Linux y Wayland");
}
