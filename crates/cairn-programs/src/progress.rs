//! Conversación con la tienda: con `CAIRN_STORE=1`, `cairn` cuenta su avance en
//! líneas que empiezan por `@` y pide por ahí la contraseña de administrador.
use std::ffi::OsStr;
use std::io::{BufRead, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::Command;

pub fn wanted() -> bool {
    std::env::var_os("CAIRN_STORE").is_some()
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// Paso actual: para la tienda, una clave; en la terminal, una frase.
pub fn step(id: &str, text: &str) {
    if wanted() {
        say(&format!("@paso {id}"));
    } else {
        println!("{text}");
    }
}

pub fn download(done: u64, total: u64) {
    say(&format!("@descarga {done} {total}"));
}

/// Avance sin cifras de descarga, en milésimas.
pub fn advance(thousandths: u64) {
    say(&format!("@avance {thousandths}"));
}

/// Ejecuta `sudo` en una terminal propia y le pasa la contraseña que escribe la
/// persona en la tienda. `sudo` es quien la comprueba; aquí no se guarda.
pub fn sudo(args: &[&OsStr]) -> Result<bool, String> {
    let failed = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
    let (mut master, mut slave) = (0, 0);
    if unsafe { libc::openpty(&raw mut master, &raw mut slave, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) } != 0 {
        return Err(failed("terminal"));
    }
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    let end = || slave.try_clone().map_err(|e| e.to_string());
    let mut command = Command::new("/usr/bin/sudo");
    command.arg("/usr/bin/cairn").args(args).env("LC_ALL", "C.UTF-8").env_remove("CAIRN_STORE");
    command.stdin(end()?).stdout(end()?).stderr(end()?);
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(|e| format!("sudo: {e}"))?;
    drop(command);
    drop(slave);
    let mut terminal = std::fs::File::from(master);
    let mut seen = Vec::new();
    let mut pending = Vec::new();
    let mut asked = 0;
    let mut chunk = [0u8; 1024];
    // La lectura falla con EIO cuando sudo termina y cierra su extremo.
    while let Ok(n) = terminal.read(&mut chunk) {
        if n == 0 {
            break;
        }
        seen.extend_from_slice(&chunk[..n]);
        // Las líneas `@` que escribe `cairn` como administrador siguen hacia la tienda.
        pending.extend_from_slice(&chunk[..n]);
        while let Some(end) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if line.starts_with('@') {
                say(line);
            }
        }
        let text = String::from_utf8_lossy(&seen).to_lowercase();
        let last = text.lines().last().unwrap_or("").trim_end();
        if last.ends_with(':') && last.contains("contrase") {
            say(if asked == 0 { "@clave" } else { "@clave-mal" });
            asked += 1;
            seen.clear();
            pending.clear();
            let mut line = Vec::new();
            let read = std::io::stdin().lock().take(600).read_until(b'\n', &mut line);
            // Sin respuesta (canceló o cerró la tienda): Ctrl+C.
            if read.is_err() || !line.ends_with(b"\n") || line.len() < 2 {
                line = vec![3];
            }
            let sent = terminal.write_all(&line);
            line.fill(0);
            if sent.is_err() {
                break;
            }
            say("@paso comprobar");
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() && asked > 0 {
        let text = String::from_utf8_lossy(&seen).into_owned();
        // Lo que dijo `cairn` al otro lado; si no dijo nada, fue la contraseña.
        if let Some(line) = text.lines().rev().find_map(|l| l.trim().strip_prefix("cairn: ")) {
            return Err(line.to_owned());
        }
        return Ok(false);
    }
    if !status.success() {
        let text = String::from_utf8_lossy(&seen).into_owned();
        let said = text.lines().rev().find_map(|l| l.trim().strip_prefix("cairn: "));
        return Err(said.or(text.lines().last()).unwrap_or("sudo no respondió").trim().to_owned());
    }
    Ok(true)
}
