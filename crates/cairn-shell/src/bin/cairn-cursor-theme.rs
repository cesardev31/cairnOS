//! Genera el tema de cursores Cairn (Xcursor) dentro del tema de iconos indicado.
use std::path::PathBuf;

fn main() {
    let Some(theme) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("uso: cairn-cursor-theme <directorio del tema>");
        std::process::exit(2);
    };
    match cairn_shell::cursor_theme::write_theme(&theme) {
        Ok(count) => println!(
            "Tema de cursores Cairn: {count} cursores en {}",
            theme.display()
        ),
        Err(error) => {
            eprintln!("cairn-cursor-theme: {error}");
            std::process::exit(1);
        }
    }
}
