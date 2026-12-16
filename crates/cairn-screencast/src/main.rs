//! Envía la pantalla o una ventana a PipeWire.
//!
//! - `cairn-screencast --list`: qué se puede compartir, una fuente por línea:
//!   `output:NOMBRE<TAB><TAB>descripción` o `window:ID<TAB>app<TAB>título`.
//! - `cairn-screencast --source FUENTE [--cursor]`: publica el flujo, escribe
//!   `NODO ANCHO ALTO` y sigue hasta que se cierre la fuente o la entrada
//!   estándar (así no sobrevive al portal que lo lanzó).
//! - `cairn-screencast --shot ARCHIVO.png`: guarda la pantalla una vez.

#[cfg(target_os = "linux")]
mod capture;

use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["--list"] => capture::list(),
        ["--source", source] => capture::cast(source, false),
        ["--source", source, "--cursor"] => capture::cast(source, true),
        ["--shot", path] => capture::shot(path),
        _ => Err("uso: cairn-screencast --list | --source FUENTE [--cursor] | --shot ARCHIVO".into()),
    }
}

#[cfg(not(target_os = "linux"))]
fn run(_: &[&str]) -> Result<(), String> {
    Err("solo funciona en Linux".into())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cairn-screencast: {e}");
            ExitCode::FAILURE
        }
    }
}
