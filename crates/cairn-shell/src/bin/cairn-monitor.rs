fn main() {
    cairn_shell::clock::follow_system_zone();
    if std::env::args().any(|a| a == "--snapshot") {
        let s = cairn_shell::monitor::Sample::read(None);
        println!(
            "{{\"memory_total\":{},\"memory_available\":{},\"processes\":{},\"cores\":{},\"uptime\":{}}}",
            s.total,
            s.available,
            s.processes.len(),
            s.cores,
            s.uptime
        );
        return;
    }
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    if let Err(e) = cairn_shell::monitor::run() {
        eprintln!("cairn-monitor: {e}");
        std::process::exit(1)
    }
}
