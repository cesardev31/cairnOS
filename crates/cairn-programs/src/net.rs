//! Descargas por HTTPS con el `curl` del sistema.
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const CURL: &str = "/usr/bin/curl";
const OPTIONS: &[&str] = &[
    "-q", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--retry", "3",
    "--connect-timeout", "20", "--speed-limit", "1", "--speed-time", "60", "--user-agent", "cairn",
];

fn explain(code: Option<i32>) -> String {
    match code {
        Some(5 | 6) => "no hay conexión a internet (no se resolvió el servidor)".into(),
        Some(7 | 28 | 35 | 52 | 56) => "el servidor no respondió; inténtalo de nuevo".into(),
        Some(22) => "no existe".into(),
        Some(60) => "no se pudo comprobar la identidad del servidor (revisa la fecha del equipo)".into(),
        Some(c) => format!("falló la descarga (curl {c})"),
        None => "descarga interrumpida".into(),
    }
}

/// Descarga en memoria, para respuestas pequeñas.
pub fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let output = Command::new(CURL)
        .args(OPTIONS)
        .args(["--silent", "--max-filesize", &limit.to_string(), "-H", "Accept: application/json, */*", "--url", url])
        .output()
        .map_err(|e| format!("{CURL}: {e}"))?;
    if !output.status.success() {
        return Err(explain(output.status.code()));
    }
    Ok(output.stdout)
}

/// Descarga varios archivos a la vez con una barra de progreso.
/// El contenido se comprueba después, contra la suma firmada.
pub fn fetch(files: &[(String, std::path::PathBuf)], progress: bool) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    let list: String = files
        .iter()
        .map(|(url, path)| format!("url = \"{url}\"\noutput = \"{}\"\n", quote(path)))
        .collect();
    let config = files[0].1.with_file_name("lista.curl");
    fs::write(&config, list).map_err(|e| e.to_string())?;
    let mut command = Command::new(CURL);
    command.args(OPTIONS).args(["--fail-early", "--parallel", "--parallel-max", "16", "--config"]).arg(&config);
    if progress {
        command.arg("--progress-bar");
    } else {
        command.arg("--silent");
    }
    let status = command.stdout(Stdio::null()).status().map_err(|e| format!("{CURL}: {e}"))?;
    let _ = fs::remove_file(config);
    if status.success() { Ok(()) } else { Err(explain(status.code())) }
}

fn quote(path: &Path) -> String {
    path.display().to_string().replace('\\', "\\\\").replace('"', "\\\"")
}
