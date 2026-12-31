//! Canal de desarrollo autenticado para sustituir componentes propios en vivo.
//! Desactivado por omisión: requiere un token privado instalado por el banco de pruebas.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
const MAX_FILE: u64 = 64 * 1024 * 1024;
fn target(name: &str) -> Option<&'static str> {
    Some(match name {
        "cairn-shell" => "usr/bin/cairn-shell",
        "cairn-settings" => "usr/bin/cairn-settings",
        "cairn-monitor" => "usr/bin/cairn-monitor",
        "cairn-calculator" => "usr/bin/cairn-calculator",
        "cairn-games" => "usr/bin/cairn-games",
        "cairn-files" => "usr/bin/cairn-files",
        "org.cairnos.Files.desktop" => "usr/share/applications/org.cairnos.Files.desktop",
        "cairn-notes" => "usr/bin/cairn-notes",
        "cairn-store" => "usr/bin/cairn-store",
        "cairn-terminal" => "usr/bin/cairn-terminal",
        "cairn-dialog" => "usr/bin/cairn-dialog",
        "cairn-compositor" => "usr/bin/cairn-compositor",
        "cairn-screencast" => "usr/bin/cairn-screencast",
        "org.cairnos.Monitor.desktop" => "usr/share/applications/org.cairnos.Monitor.desktop",
        "org.cairnos.Calculator.desktop" => "usr/share/applications/org.cairnos.Calculator.desktop",
        "org.cairnos.Games.desktop" => "usr/share/applications/org.cairnos.Games.desktop",
        "org.cairnos.Notes.desktop" => "usr/share/applications/org.cairnos.Notes.desktop",
        _ => return None,
    })
}
fn error(s: &str) -> io::Error {
    io::Error::other(s)
}
fn line(r: &mut impl BufRead) -> io::Result<String> {
    let mut v = Vec::new();
    r.take(513).read_until(b'\n', &mut v)?;
    if v.len() > 512 || v.last() != Some(&b'\n') {
        return Err(error("línea inválida"));
    }
    v.pop();
    String::from_utf8(v).map_err(|_| error("UTF-8 inválido"))
}
fn equal(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |n, (a, b)| n | (a ^ b)) == 0
}
struct Staged {
    path: PathBuf,
    temp: PathBuf,
    backup: PathBuf,
    had_old: bool,
    committed: bool,
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temp);
    }
}
fn receive(r: &mut impl BufRead, root: &Path) -> io::Result<Vec<Staged>> {
    let count: usize = line(r)?.parse().map_err(|_| error("cantidad inválida"))?;
    if !(1..=16).contains(&count) {
        return Err(error("cantidad fuera de límite"));
    }
    let mut staged: Vec<Staged> = Vec::new();
    for _ in 0..count {
        let header = line(r)?;
        let f: Vec<_> = header.split_whitespace().collect();
        if f.len() != 3 {
            return Err(error("cabecera inválida"));
        }
        let rel = target(f[0]).ok_or_else(|| error("componente no permitido"))?;
        let size: u64 = f[1].parse().map_err(|_| error("tamaño inválido"))?;
        if size == 0 || size > MAX_FILE || f[2].len() != 64 {
            return Err(error("tamaño o hash inválido"));
        }
        let path = root.join(rel);
        if staged.iter().any(|s| s.path == path) {
            return Err(error("componente repetido"));
        }
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let temp = parent.join(format!(".{}.{}.new", f[0], std::process::id()));
        let backup = parent.join(format!(".{}.{}.old", f[0], std::process::id()));
        let mut s = Staged {
            path,
            temp,
            backup,
            had_old: false,
            committed: false,
        };
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&s.temp)?;
        let mut left = size;
        let mut hash = Sha256::new();
        let mut buf = [0u8; 65536];
        while left > 0 {
            let limit = left.min(buf.len() as u64) as usize;
            let n = r.read(&mut buf[..limit])?;
            if n == 0 {
                return Err(error("archivo incompleto"));
            }
            file.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            left -= n as u64;
        }
        if format!("{:x}", hash.finalize()) != f[2] {
            return Err(error("hash incorrecto"));
        }
        let monitor = rel == "usr/bin/cairn-monitor" && root == Path::new("/");
        if root == Path::new("/") {
            use std::os::fd::AsRawFd;
            if unsafe { libc::fchown(file.as_raw_fd(), u32::MAX, if monitor { 26 } else { 0 }) }
                != 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        file.set_permissions(fs::Permissions::from_mode(if monitor {
            0o2755
        } else if rel.ends_with(".desktop") {
            0o644
        } else {
            0o755
        }))?;
        file.sync_all()?;
        s.had_old = s.path.exists();
        staged.push(s);
    }
    if line(r)? != "APPLY" {
        return Err(error("falta APPLY"));
    }
    Ok(staged)
}
use std::os::unix::fs::OpenOptionsExt;
fn commit(staged: &mut [Staged]) -> io::Result<()> {
    for i in 0..staged.len() {
        let result = (|| {
            let s = &mut staged[i];
            if s.had_old {
                fs::hard_link(&s.path, &s.backup)?;
            }
            fs::rename(&s.temp, &s.path)?;
            s.committed = true;
            File::open(s.path.parent().unwrap())?.sync_all()
        })();
        if let Err(e) = result {
            for s in staged.iter_mut().rev() {
                if s.backup.exists() {
                    let _ = fs::rename(&s.backup, &s.path);
                } else if s.committed {
                    let _ = fs::remove_file(&s.path);
                }
            }
            return Err(e);
        }
    }
    for s in staged {
        let _ = fs::remove_file(&s.backup);
    }
    Ok(())
}
fn restart_shell() -> io::Result<usize> {
    let mut restarted = 0;
    let entries: Vec<_> = fs::read_dir("/proc")?.flatten().collect();
    for e in entries {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else {
            continue;
        };
        if fs::read_to_string(e.path().join("comm"))
            .unwrap_or_default()
            .trim()
            != "cairn-shell"
        {
            continue;
        }
        let status = fs::read_to_string(e.path().join("status"))?;
        let uid = status
            .lines()
            .find_map(|l| {
                l.strip_prefix("Uid:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u32>()
                    .ok()
            })
            .unwrap_or(0);
        if uid == 0 {
            continue;
        }
        // El supervisor de la sesión relanza el shell como su usuario, sin
        // heredar las restricciones ni los privilegios de este servicio.
        let marker = PathBuf::from(format!("/run/user/{uid}/cairn-shell-supervisor"));
        let Ok(meta) = fs::symlink_metadata(&marker) else {
            continue;
        };
        if !meta.is_file() || meta.uid() != uid {
            continue;
        }
        let guardian = fs::read_to_string(&marker)?
            .trim()
            .parse::<i32>()
            .map_err(|_| error("supervisor inválido"))?;
        if !Path::new(&format!("/proc/{guardian}")).exists() {
            continue;
        }
        unsafe {
            let fd = libc::syscall(libc::SYS_pidfd_open, pid, 0) as i32;
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let rc = libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd,
                libc::SIGTERM,
                std::ptr::null::<u8>(),
                0,
            );
            libc::close(fd);
            if rc != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        restarted += 1;
    }
    Ok(restarted)
}
fn handle(stream: &mut TcpStream, token: &str, root: &Path) -> io::Result<String> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(15)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    if !equal(&line(&mut reader)?, &format!("CAIRN-DEVSYNC-1 {token}")) {
        return Err(error("autenticación rechazada"));
    }
    let mut staged = receive(&mut reader, root)?;
    let shell = staged
        .iter()
        .any(|s| s.path == root.join("usr/bin/cairn-shell"));
    let compositor = staged
        .iter()
        .any(|s| s.path == root.join("usr/bin/cairn-compositor"));
    let count = staged.len();
    commit(&mut staged)?;
    let restarted = if shell && root == Path::new("/") {
        restart_shell()?
    } else {
        0
    };
    Ok(format!(
        "OK files={count} shell_restarted={restarted} compositor_next_session={compositor}\n"
    ))
}
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let value = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    if !args.iter().any(|s| s == "--serve") {
        eprintln!(
            "Uso: cairn-devsync --serve [--listen DIRECCIÓN] [--token ARCHIVO] [--root DIRECTORIO]"
        );
        return Ok(());
    }
    let tokenfile =
        PathBuf::from(value("--token").unwrap_or_else(|| "/etc/cairn/devsync.token".into()));
    let meta = fs::symlink_metadata(&tokenfile)?;
    if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(error(
            "el token debe ser privado y de la cuenta del servicio",
        ));
    }
    let token = fs::read_to_string(tokenfile)?.trim().to_string();
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error("token inválido"));
    }
    let root = PathBuf::from(value("--root").unwrap_or_else(|| "/".into()));
    if root == Path::new("/") && unsafe { libc::geteuid() } != 0 {
        return Err(error("se requiere root para actualizar el sistema"));
    }
    let listener = TcpListener::bind(value("--listen").unwrap_or_else(|| "127.0.0.1:7823".into()))?;
    for connection in listener.incoming() {
        let Ok(mut stream) = connection else { continue };
        let result = handle(&mut stream, &token, &root).unwrap_or_else(|e| format!("ERROR {e}\n"));
        let _ = stream.write_all(result.as_bytes());
        unsafe { while libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) > 0 {} }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_components() {
        for n in ["cairn-monitor", "cairn-files", "cairn-notes", "cairn-calculator", "org.cairnos.Notes.desktop"] {
            assert!(target(n).is_some())
        }
        for n in ["../etc/shadow", "/usr/bin/cairn-shell", "sh", "cairn-init"] {
            assert!(target(n).is_none())
        }
    }
    #[test]
    fn rejects_oversized_header() {
        assert!(line(&mut std::io::Cursor::new(vec![b'a'; 514])).is_err());
    }
    #[test]
    fn verifies_before_modifying_destination() {
        let root = std::env::temp_dir().join(format!("cairn-devsync-{}", std::process::id()));
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::write(root.join("usr/bin/cairn-monitor"), b"old").unwrap();
        let data = format!("1\ncairn-monitor 3 {}\nnewAPPLY\n", "0".repeat(64));
        assert!(receive(&mut std::io::Cursor::new(data), &root).is_err());
        assert_eq!(
            fs::read(root.join("usr/bin/cairn-monitor")).unwrap(),
            b"old"
        );
        let hash = format!("{:x}", Sha256::digest(b"new"));
        let data = format!("1\ncairn-monitor 3 {hash}\nnewAPPLY\n");
        let mut staged = receive(&mut std::io::Cursor::new(data), &root).unwrap();
        commit(&mut staged).unwrap();
        assert_eq!(
            fs::read(root.join("usr/bin/cairn-monitor")).unwrap(),
            b"new"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
