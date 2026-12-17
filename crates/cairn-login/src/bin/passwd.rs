//! Cambio de credenciales de la cuenta invocante. Ninguna clave viaja en argv.
use cairn_login::{account, hash, shadow, verify};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

#[path = "common/terminal.rs"]
mod terminal;

struct Secret(Vec<u8>);
impl Drop for Secret {
    fn drop(&mut self) {
        unsafe { libc::explicit_bzero(self.0.as_mut_ptr().cast(), self.0.len()) }
    }
}

fn ask(prompt: &str, gui: bool) -> io::Result<Secret> {
    let mut buf = Secret(Vec::with_capacity(129));
    if gui {
        io::stdin().lock().take(129).read_until(b'\n', &mut buf.0)?;
    } else {
        buf.0.resize(129, 0);
        let n = terminal::prompt(prompt, &mut buf.0).map_err(io::Error::other)?;
        buf.0.truncate(n);
    }
    if buf.0.pop() != Some(b'\n') || buf.0.is_empty() {
        return Err(io::Error::other("Contraseña vacía o demasiado larga"));
    }
    Ok(buf)
}

fn replace(path: &Path, data: &str, mode: u32) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&tmp)?;
    let result = (|| {
        f.write_all(data.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(path.parent().unwrap())?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn updated(db: &str, name: &str, encoded: &str, day: u64) -> io::Result<String> {
    let mut out = String::new();
    let mut found = false;
    for line in db.split_inclusive('\n') {
        if line.split(':').next() != Some(name) {
            out.push_str(line);
            continue;
        }
        let mut parts = line.splitn(4, ':');
        let rest = parts
            .nth(3)
            .filter(|_| !found)
            .ok_or_else(|| io::Error::other("Registro de cuenta inválido"))?;
        found = true;
        out.push_str(&format!("{name}:{encoded}:{day}:{rest}"));
    }
    if !found {
        return Err(io::Error::other("Cuenta ausente"));
    }
    Ok(out)
}

fn run() -> io::Result<()> {
    let uid = unsafe { libc::getuid() };
    if uid < 1000 || unsafe { libc::geteuid() } != 0 {
        return Err(io::Error::other("Ejecuta passwd desde tu cuenta personal"));
    }
    unsafe {
        libc::umask(0o022);
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let op = match args.as_slice() {
        [] => "change",
        [arg] if arg == "--change" => "change",
        [arg] if arg == "--enable" => "enable",
        [arg] if arg == "--disable" => "disable",
        _ => return Err(io::Error::other("Uso: passwd")),
    };
    let gui = !args.is_empty();
    let old = ask("Contraseña actual", gui)?;
    let passwd = fs::read_to_string("/etc/passwd")?;
    let user = passwd
        .lines()
        .filter_map(|l| account(l, l.split(':').next()?))
        .find(|a| a.uid == uid && cairn_login::valid_name(&a.name))
        .ok_or_else(|| io::Error::other("Cuenta desconocida"))?;
    let name = &user.name;
    let path = Path::new("/etc/shadow");
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o077 != 0 {
        return Err(io::Error::other("Permisos de shadow inválidos"));
    }
    let db = fs::read_to_string(path)?;
    if !shadow(&db, name).is_some_and(|s| verify(&old.0, s)) {
        std::thread::sleep(std::time::Duration::from_secs(1));
        return Err(io::Error::other("Contraseña actual incorrecta"));
    }
    let next = if op == "change" {
        let new = ask("Nueva contraseña (mínimo 12 caracteres)", gui)?;
        if !std::str::from_utf8(&new.0)
            .is_ok_and(|s| s.chars().count() >= 12 && !s.chars().any(char::is_control))
        {
            return Err(io::Error::other("Usa al menos 12 caracteres sin controles"));
        }
        if new.0 != ask("Repite la nueva contraseña", gui)?.0 {
            return Err(io::Error::other("Las contraseñas no coinciden"));
        }
        let mut bytes = [0; 16];
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        let salt: String = bytes
            .iter()
            .map(|b| {
                b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"
                    [(b & 63) as usize] as char
            })
            .collect();
        let encoded =
            hash(&new.0, &salt).ok_or_else(|| io::Error::other("No se pudo crear la clave"))?;
        let day = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs()
            / 86400;
        Some(updated(&db, name, &encoded, day)?)
    } else {
        None
    };
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open("/etc/.pwd.lock")?;
    use std::os::fd::AsRawFd;
    if unsafe { libc::lockf(lock.as_raw_fd(), libc::F_TLOCK, 0) } != 0
        || fs::read_to_string(path)? != db
        || fs::read_to_string("/etc/passwd")? != passwd
    {
        return Err(io::Error::other("Cuenta ocupada. Vuelve a intentarlo"));
    }
    if let Some(next) = next {
        return replace(path, &next, 0o600);
    }
    let config = Path::new("/etc/cairn-autologin");
    let entry = format!("{uid}:{name}\n");
    if config.try_exists()? && fs::read_to_string(config)? != entry {
        return Err(io::Error::other("Otra cuenta usa el inicio automático"));
    }
    if op == "enable" {
        replace(config, &entry, 0o644)
    } else if config.exists() {
        fs::remove_file(config)
    } else {
        Ok(())
    }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
    println!("Cambio guardado.");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_own_row() {
        assert_eq!(
            updated("root:!:1::::::\nana:x:2:0:99:7:::\n", "ana", "y", 3).unwrap(),
            "root:!:1::::::\nana:y:3:0:99:7:::\n"
        );
        assert!(updated("ana:x:1:\nana:z:2:\n", "ana", "y", 3).is_err());
        assert!(updated("root:!:1:\n", "ana", "y", 3).is_err());
    }
}
