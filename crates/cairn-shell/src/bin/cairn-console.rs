fn main() {
    cairn_shell::clock::follow_system_zone();
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    if let Err(e) = cairn_shell::console::run(std::env::args_os().skip(1).collect()) {
        eprintln!("cairn-console: {e}");
        std::process::exit(1)
    }
}
