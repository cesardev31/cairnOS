//! Abre la terminal de CairnOS: foot con la transparencia elegida en Ajustes.

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn main() -> std::process::ExitCode {
    cairn_shell::clock::follow_system_zone();
    use std::os::unix::process::CommandExt;
    if std::env::args().nth(1).as_deref() == Some("--menu") {
        let asked = cairn_shell::terminal::menu_path().is_some_and(|path| std::fs::write(path, "").is_ok());
        return if asked { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE };
    }
    if std::env::args().nth(1).as_deref() == Some("--tab") {
        return open_tab();
    }
    let transparency = cairn_shell::preferences::load().unwrap_or_default().transparency;
    let error = std::process::Command::new("foot")
        .args(cairn_shell::terminal::arguments(transparency))
        .args(std::env::args_os().skip(1))
        .exec();
    eprintln!("cairn-terminal: foot: {error}");
    std::process::ExitCode::FAILURE
}

/// Ctrl+T (`pipe-visible` de foot): pide al compositor que la próxima
/// ventana de la Terminal sea una pestaña de esta y la abre en la misma
/// carpeta que el shell de la pestaña actual.
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn open_tab() -> std::process::ExitCode {
    use std::io::{Read, Write};
    // foot escribe el texto visible por la entrada: se lee y se descarta.
    let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
    let foot = std::os::unix::process::parent_id();
    let me = std::process::id().to_string();
    let cwd = std::fs::read_to_string(format!("/proc/{foot}/task/{foot}/children"))
        .ok()
        .and_then(|children| {
            children
                .split_whitespace()
                .filter(|pid| *pid != me)
                .find_map(|pid| std::fs::read_link(format!("/proc/{pid}/cwd")).ok())
        });
    let asked = std::env::var_os("XDG_RUNTIME_DIR")
        .and_then(|runtime| std::os::unix::net::UnixStream::connect(std::path::Path::new(&runtime).join("cairn-workspaces.sock")).ok())
        .is_some_and(|mut stream| {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut reply = [0; 2];
            stream.write_all(b"tab\n").is_ok() && stream.read_exact(&mut reply).is_ok() && &reply == b"ok"
        });
    let mut terminal = std::process::Command::new(std::env::current_exe().unwrap_or_else(|_| "cairn-terminal".into()));
    if let Some(cwd) = cwd {
        terminal.arg(format!("--working-directory={}", cwd.display()));
    }
    let spawned = terminal
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn()
        .is_ok();
    eprintln!("{{\"terminal\":\"tab\",\"asked\":{asked},\"spawned\":{spawned}}}");
    if spawned { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE }
}

#[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
fn main() {}
