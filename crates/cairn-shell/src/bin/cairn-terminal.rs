//! Abre la terminal de CairnOS: foot con la transparencia elegida en Ajustes.

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn main() -> std::process::ExitCode {
    cairn_shell::clock::follow_system_zone();
    use std::os::unix::process::CommandExt;
    if std::env::args().nth(1).as_deref() == Some("--menu") {
        let asked = cairn_shell::terminal::menu_path().is_some_and(|path| std::fs::write(path, "").is_ok());
        return if asked { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE };
    }
    let transparency = cairn_shell::preferences::load().unwrap_or_default().transparency;
    let error = std::process::Command::new("foot")
        .args(cairn_shell::terminal::arguments(transparency))
        .args(std::env::args_os().skip(1))
        .exec();
    eprintln!("cairn-terminal: foot: {error}");
    std::process::ExitCode::FAILURE
}

#[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
fn main() {}
