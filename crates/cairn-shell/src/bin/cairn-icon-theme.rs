//! Genera el tema de iconos «Cairn» en el directorio indicado
//! (normalmente `sysroot/usr/share/icons/Cairn`).

fn main() -> std::process::ExitCode {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("uso: cairn-icon-theme DIRECTORIO");
        return std::process::ExitCode::FAILURE;
    };
    match cairn_shell::icon_theme::write_theme(std::path::Path::new(&dir)) {
        Ok(count) => {
            println!("Tema de iconos Cairn: {count} PNG en {dir}");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("cairn-icon-theme: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
