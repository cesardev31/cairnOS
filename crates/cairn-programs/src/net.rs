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

/// Descarga un archivo con el nombre que le da el servidor.
pub fn fetch_named(url: &str, directory: &Path) -> Result<std::path::PathBuf, String> {
    let total = Command::new(CURL)
        .args(OPTIONS)
        .args(["--silent", "--head", "--output", "/dev/null", "--write-out", "%header{content-length} %{url_effective}", "--url", url])
        .output()
        .map_err(|e| format!("{CURL}: {e}"))?;
    let text = String::from_utf8_lossy(&total.stdout).into_owned();
    let (length, last) = text.split_once(' ').unwrap_or(("", url));
    let name = last.split(['?', '#']).next().and_then(|u| u.rsplit('/').next()).unwrap_or("");
    let name = match crate::package::clean_name_keeping_case(name) {
        n if n.is_empty() => "descarga".into(),
        n => n,
    };
    let path = directory.join(name);
    let mut command = Command::new(CURL);
    command.args(OPTIONS).arg("--output").arg(&path).args(["--url", url]);
    run(command, crate::progress::wanted() || std::io::IsTerminal::is_terminal(&std::io::stderr()), directory, length.parse().unwrap_or(0))?;
    Ok(path)
}

/// Espera a `curl`; para la tienda cuenta lo que va llegando a `directory`.
fn run(mut command: Command, progress: bool, directory: &Path, total: u64) -> Result<(), String> {
    let store = crate::progress::wanted();
    command.arg(if progress && !store { "--progress-bar" } else { "--silent" });
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).spawn().map_err(|e| format!("{CURL}: {e}"))?;
    let status = loop {
        if !store || !progress {
            break child.wait();
        }
        if let Ok(Some(status)) = child.try_wait() {
            break Ok(status);
        }
        let done: u64 = fs::read_dir(directory).into_iter().flatten().flatten().filter_map(|e| Some(e.metadata().ok()?.len())).sum();
        crate::progress::download(done, total);
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    .map_err(|e| format!("{CURL}: {e}"))?;
    if status.success() { Ok(()) } else { Err(explain(status.code())) }
}

/// Descarga varios archivos a la vez con una barra de progreso.
/// El contenido se comprueba después, contra la suma firmada.
pub fn fetch(files: &[(String, std::path::PathBuf)], progress: bool, total: u64) -> Result<(), String> {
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
    let result = run(command, progress, files[0].1.parent().unwrap_or(Path::new("/")), total);
    let _ = fs::remove_file(config);
    result
}

fn quote(path: &Path) -> String {
    path.display().to_string().replace('\\', "\\\\").replace('"', "\\\"")
}
