//! Abrir enlaces desde dentro del encierro.
//!
//! Electron, Chromium y casi todos los programas abren un enlace con `xdg-open`.
//! Dentro del encierro no hay navegador ni escritorio, así que `cairn run` pone
//! ahí un `xdg-open` (el propio `cairn`) que manda el enlace por un socket.
//! Fuera, `cairn run` lo abre con el `xdg-open` del sistema, en el navegador que
//! se eligió.
//!
//! Solo pasan enlaces `http`, `https` y `mailto`: el programa no puede usarlo
//! para ejecutar nada ni para abrir archivos del sistema.
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

pub const SOCKET_VAR: &str = "CAIRN_OPEN_SOCKET";
const MAX_URL: usize = 64 * 1024;

/// ¿Se puede abrir este enlace fuera?
pub fn allowed(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let scheme_ok = ["http://", "https://", "mailto:"].iter().any(|s| lower.starts_with(s));
    scheme_ok && url.len() <= MAX_URL && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Lado de fuera: atiende hasta que termina el programa.
pub fn serve(listener: UnixListener) {
    for stream in listener.incoming().flatten() {
        let _ = handle(stream);
    }
}

fn handle(mut stream: UnixStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut data = Vec::new();
    Read::take(&mut stream, MAX_URL as u64 + 1).read_to_end(&mut data)?;
    let url = String::from_utf8_lossy(&data).trim().to_owned();
    let ok = allowed(&url)
        && std::process::Command::new("/usr/bin/xdg-open")
            .arg(&url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok();
    stream.write_all(if ok { b"ok" } else { b"no" })
}

/// Lado de dentro: `xdg-open URL`.
pub fn request(args: &[String]) -> Result<(), String> {
    let url = args.first().ok_or("uso: xdg-open ENLACE")?;
    if !allowed(url) {
        return Err(format!("solo se abren enlaces web o de correo: {url}"));
    }
    let socket = std::env::var_os(SOCKET_VAR).ok_or("este programa no puede abrir enlaces")?;
    let mut stream = UnixStream::connect(socket).map_err(|e| e.to_string())?;
    stream.write_all(url.as_bytes()).map_err(|e| e.to_string())?;
    stream.shutdown(std::net::Shutdown::Write).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    if reply == "ok" { Ok(()) } else { Err("no se pudo abrir el enlace".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_enlaces_web_y_de_correo() {
        assert!(allowed("https://orca.dev/login?code=abc"));
        assert!(allowed("http://localhost:3000"));
        assert!(allowed("mailto:alguien@example.com"));
        assert!(allowed("HTTPS://EXAMPLE.COM"));
        assert!(!allowed("file:///etc/passwd"));
        assert!(!allowed("/home/cesar/.ssh/id_ed25519"));
        assert!(!allowed("javascript:alert(1)"));
        assert!(!allowed("https://a.com/ x"));
        assert!(!allowed("https://a.com/\nrm"));
        assert!(!allowed("smb://servidor/carpeta"));
    }

    #[test]
    fn peticion_rechazada_sin_socket() {
        // SAFETY: la prueba no comparte el entorno con hilos que lo lean.
        unsafe { std::env::remove_var(SOCKET_VAR) };
        assert!(request(&["file:///etc/passwd".into()]).unwrap_err().contains("solo se abren"));
        assert!(request(&["https://example.com".into()]).unwrap_err().contains("no puede abrir"));
    }

    #[test]
    fn ida_y_vuelta_por_el_socket() {
        let dir = std::env::temp_dir().join(format!("cairn-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("open.sock");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        // El servidor rechaza lo que no es un enlace aunque llegue saltándose el cliente.
        std::thread::spawn(move || serve(listener));
        let mut s = UnixStream::connect(&path).unwrap();
        s.write_all(b"file:///etc/shadow").unwrap();
        s.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        assert_eq!(reply, "no");
        let _ = std::fs::remove_dir_all(dir);
    }
}
