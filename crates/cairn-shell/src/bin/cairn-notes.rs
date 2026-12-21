fn main() {
    cairn_shell::clock::follow_system_zone();
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    if let Err(e) = cairn_shell::notes::run() {
        eprintln!("cairn-notes: {e}");
        std::process::exit(1)
    }
}
