//! Varias sesiones a la vez, cada una en su consola virtual.
//!
//! El `cairn-login` de cada sesión gráfica atiende en
//! `/run/cairn-session-UID.sock`, solo a esa cuenta, la petición `switch`: deja
//! la sesión abierta y muestra la pantalla de inicio en otra consola. Al entrar
//! con una cuenta que ya tenía sesión, se vuelve a ella en vez de abrir otra.
//!
//! `/run/cairn/logins/N` guarda quién ocupa la consola N: `PID UID`, o `PID -`
//! si su pantalla de inicio espera a estar a la vista.
use std::fs;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const VT_OPENQRY: libc::c_ulong = 0x5600;
const VT_ACTIVATE: libc::c_ulong = 0x5606;
const VT_WAITACTIVE: libc::c_ulong = 0x5607;
const DIRECTORY: &str = "/run/cairn/logins";

/// Argumento con el que se abre la pantalla de inicio de otra consola.
pub const ADDED: &str = "--added";

/// Número de la consola virtual de `/dev/ttyN`.
pub fn console(tty: Option<&Path>) -> Option<u32> {
    tty?.to_str()?.strip_prefix("/dev/tty")?.parse().ok().filter(|n| (1..=63).contains(n))
}

fn control() -> Option<fs::File> {
    fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY).open("/dev/tty0").ok()
}

fn vt(request: libc::c_ulong, number: u32) -> bool {
    let Some(tty) = control() else { return false };
    loop {
        if unsafe { libc::ioctl(tty.as_raw_fd(), request, libc::c_ulong::from(number)) } == 0 {
            return true;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return false;
        }
    }
}

/// Espera a que la consola esté a la vista: el compositor solo puede tomar la
/// pantalla de la consola activa.
pub fn wait_visible(number: u32) {
    vt(VT_WAITACTIVE, number);
}

/// Pone la consola a la vista. Si a la vez se cierra la sesión gráfica de la
/// consola actual, `seatd` cambia el modo de esa consola y el kernel olvida el
/// cambio pendiente: se repite hasta que ocurre.
pub fn show(number: u32) -> bool {
    let name = format!("tty{number}");
    let visible = || fs::read_to_string("/sys/class/tty/tty0/active").is_ok_and(|active| active.trim() == name);
    for attempt in 0..100 {
        if visible() {
            return true;
        }
        if attempt % 6 == 0 && !vt(VT_ACTIVATE, number) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    visible()
}

/// Anota quién ocupa la consola; `None`, su pantalla de inicio.
pub fn occupy(number: u32, uid: Option<u32>) {
    let _ = fs::create_dir_all(DIRECTORY);
    let _ = fs::set_permissions(DIRECTORY, fs::Permissions::from_mode(0o700));
    let who = uid.map_or("-".to_owned(), |u| u.to_string());
    let _ = fs::write(Path::new(DIRECTORY).join(number.to_string()), format!("{} {who}", std::process::id()));
}

pub fn leave(number: u32) {
    let _ = fs::remove_file(Path::new(DIRECTORY).join(number.to_string()));
}

fn parse(text: &str) -> Option<(u32, Option<u32>)> {
    let (pid, who) = text.trim().split_once(' ')?;
    Some((pid.parse().ok()?, if who == "-" { None } else { Some(who.parse().ok()?) }))
}

/// Consola ocupada por `uid` (o, con `None`, por una pantalla de inicio).
pub fn find(uid: Option<u32>) -> Option<u32> {
    fs::read_dir(DIRECTORY).ok()?.flatten().find_map(|entry| {
        let number = entry.file_name().to_str()?.parse().ok()?;
        let (pid, who) = parse(&fs::read_to_string(entry.path()).ok()?)?;
        let alive = fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c.trim() == "cairn-login");
        (alive && who == uid).then_some(number)
    })
}

/// Muestra la pantalla de inicio en otra consola, sin cerrar esta.
fn switch(own: u32) -> bool {
    use std::os::unix::process::CommandExt;
    if let Some(number) = find(None) {
        return show(number);
    }
    let Some(tty) = control() else { return false };
    let mut number: libc::c_int = -1;
    if unsafe { libc::ioctl(tty.as_raw_fd(), VT_OPENQRY, &raw mut number) } != 0 || !(1..=63).contains(&number) {
        return false;
    }
    let path = format!("/dev/tty{number}");
    let open = || fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY).open(&path);
    let (Ok(input), Ok(output), Ok(errors), Ok(program)) = (open(), open(), open(), std::env::current_exe()) else {
        return false;
    };
    let mut login = std::process::Command::new(program);
    login.arg0("cairn-login").arg(ADDED).stdin(input).stdout(output).stderr(errors);
    unsafe {
        login.pre_exec(|| {
            // Sesión propia, con esta consola como terminal de control.
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as libc::c_ulong, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let Ok(mut child) = login.spawn() else { return false };
    std::thread::spawn(move || {
        // Si la pantalla de inicio falla, no se queda una consola en negro.
        if !child.wait().is_ok_and(|status| status.success()) {
            show(own);
        }
    });
    show(number as u32)
}

fn socket(uid: u32) -> PathBuf {
    format!("/run/cairn-session-{uid}.sock").into()
}

/// Atiende `switch` mientras dure la sesión de `uid`, en la consola `own`.
pub fn serve(uid: u32, own: u32) {
    let path = socket(uid);
    let _ = fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else { return };
    let _ = std::os::unix::fs::chown(&path, Some(uid), None);
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
            let mut request = [0u8; 7];
            if stream.read_exact(&mut request).is_ok() && &request == b"switch\n" {
                let done = switch(own);
                let _ = stream.write_all(if done { b"ok\n" } else { b"error\n" });
            }
        }
    });
}

pub fn stop_serving(uid: u32) {
    let _ = fs::remove_file(socket(uid));
}

/// Pide el apagado a `cairn-power`; `false` si no está.
pub fn power_off() -> bool {
    let Ok(mut stream) = UnixStream::connect("/run/cairn-power.sock") else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut reply = [0u8; 3];
    stream.write_all(b"poweroff\n").is_ok() && stream.read_exact(&mut reply).is_ok() && &reply == b"ok\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_virtual_consoles_can_hold_sessions() {
        assert_eq!(console(Some(Path::new("/dev/tty2"))), Some(2));
        for other in ["/dev/ttyS0", "/dev/tty0", "/dev/tty64", "/dev/console", "/dev/pts/1"] {
            assert_eq!(console(Some(Path::new(other))), None, "{other}");
        }
        assert_eq!(console(None), None);
    }

    #[test]
    fn records_tell_sessions_from_waiting_greeters() {
        assert_eq!(parse("41 1000"), Some((41, Some(1000))));
        assert_eq!(parse("41 -\n"), Some((41, None)));
        assert_eq!(parse("41"), None);
        assert_eq!(parse("x -"), None);
    }
}
