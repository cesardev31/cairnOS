fn main() {
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    if let Err(error) = cairn_shell::onboarding_wayland::run() {
        eprintln!("cairn-onboarding: {error}");
        std::process::exit(1)
    }
    #[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
    eprintln!("El asistente requiere Wayland en Linux");
}
