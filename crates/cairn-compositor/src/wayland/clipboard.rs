//! Historial del portapapeles, lado del compositor.
//!
//! Cada vez que una aplicación copia texto, el compositor se lo pide (como
//! haría quien pega) y lo deja para el escritorio con
//! [`cairn_shell::clipboard::spool`]. Cuando el escritorio pide volver a poner
//! una entrada, el compositor pasa a ser el dueño del portapapeles y la entrega
//! a quien pegue.
//!
//! No se guarda lo que los gestores de contraseñas marcan como secreto.
use smithay::reexports::rustix;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Tipos de texto, del preferido al último recurso.
pub const TEXT_MIMES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
/// Marca de KeePassXC, Bitwarden y otros: el texto es una contraseña.
const SECRET: &str = "x-kde-passwordManagerHint";
/// Cuánto se espera a que la aplicación entregue el texto.
const READ_LIMIT: Duration = Duration::from_secs(2);

/// Tipo con el que pedir el texto, o nada si no es texto o es secreto.
pub fn pick(mimes: &[String]) -> Option<String> {
    if mimes.iter().any(|m| m == SECRET) {
        return None;
    }
    TEXT_MIMES.iter().find(|t| mimes.iter().any(|m| m == *t)).map(|t| (*t).to_owned())
}

#[derive(Default)]
pub struct Clipboard {
    /// Copia nueva que leer en el próximo ciclo (aún no está en el asiento).
    pub pending: Option<String>,
    serial: u64,
    checked: Option<Instant>,
}

impl Clipboard {
    /// Turno del ciclo: lee lo recién copiado y atiende al escritorio.
    /// `request` pide el texto a la aplicación; `set` pone el texto elegido.
    pub fn tick(
        &mut self,
        request: impl FnOnce(String, OwnedFd) -> bool,
        set: impl FnOnce(Arc<[u8]>, &[&str]),
    ) {
        if let Some(mime) = self.pending.take() {
            match std::io::pipe() {
                Ok((reader, writer)) => {
                    if request(mime, OwnedFd::from(writer)) {
                        self.serial += 1;
                        let serial = self.serial;
                        let _ = std::thread::Builder::new()
                            .name("cairn-clipboard".into())
                            .spawn(move || capture(OwnedFd::from(reader), serial));
                    }
                }
                Err(e) => eprintln!("{{\"clipboard\":\"pipe\",\"error\":{:?}}}", e.to_string()),
            }
        }
        if self.checked.is_some_and(|at| at.elapsed() < Duration::from_millis(200)) {
            return;
        }
        self.checked = Some(Instant::now());
        if let Some(png) = cairn_shell::clipboard::take_image_request() {
            eprintln!("{{\"clipboard\":\"set-image\",\"bytes\":{}}}", png.len());
            set(Arc::from(png), &["image/png"]);
        } else if let Some(data) = cairn_shell::clipboard::take_request() {
            eprintln!("{{\"clipboard\":\"set\",\"bytes\":{}}}", data.len());
            set(Arc::from(data), &TEXT_MIMES);
        }
    }
}

/// Lee lo que entrega la aplicación, con tiempo y tamaño máximos.
fn capture(fd: OwnedFd, serial: u64) {
    let _ = rustix::fs::fcntl_setfl(&fd, rustix::fs::OFlags::NONBLOCK);
    let mut file = std::fs::File::from(fd);
    let limit = cairn_shell::clipboard::MAX_BYTES;
    let deadline = Instant::now() + READ_LIMIT;
    let mut data = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&chunk[..n]);
                if data.len() > limit {
                    eprintln!("{{\"clipboard\":\"too-large\"}}");
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    eprintln!("{{\"clipboard\":\"timeout\"}}");
                    return;
                }
                let nanos = (left.min(Duration::from_millis(100)).as_nanos() as i64).max(1_000_000);
                let timeout = rustix::event::Timespec { tv_sec: 0, tv_nsec: nanos };
                let mut fds = [rustix::event::PollFd::new(&file, rustix::event::PollFlags::IN)];
                let _ = rustix::event::poll(&mut fds, Some(&timeout));
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                eprintln!("{{\"clipboard\":\"read\",\"error\":{:?}}}", e.to_string());
                return;
            }
        }
    }
    if data.is_empty() || std::str::from_utf8(&data).is_err() {
        return;
    }
    match cairn_shell::clipboard::spool(&data, serial) {
        Ok(()) => eprintln!("{{\"clipboard\":\"copied\",\"bytes\":{}}}", data.len()),
        Err(e) => eprintln!("{{\"clipboard\":\"spool\",\"error\":{:?}}}", e.to_string()),
    }
}

/// Entrega el texto elegido a quien pega, sin bloquear al compositor.
pub fn send(data: Arc<[u8]>, fd: OwnedFd) {
    let _ = std::thread::Builder::new().name("cairn-clipboard-send".into()).spawn(move || {
        use std::io::Write;
        let _ = std::fs::File::from(fd).write_all(&data);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_text_and_skips_secrets() {
        let m = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pick(&m(&["text/html", "text/plain", "UTF8_STRING"])).as_deref(), Some("UTF8_STRING"));
        assert_eq!(pick(&m(&["image/png"])), None);
        assert_eq!(pick(&m(&["text/plain", SECRET])), None);
    }

    #[test]
    fn captures_what_the_app_writes() {
        let dir = std::env::temp_dir().join(format!("cairn-clip-test-{}", std::process::id()));
        // SAFETY: la prueba es la única que usa esta variable en el proceso.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        let (reader, mut writer) = std::io::pipe().unwrap();
        std::thread::spawn(move || {
            use std::io::Write;
            writer.write_all("hola ñandú".as_bytes()).unwrap();
        });
        capture(OwnedFd::from(reader), 1);
        assert_eq!(cairn_shell::clipboard::take_copied(), vec!["hola ñandú".to_string()]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
