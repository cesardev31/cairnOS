//! `cairn-timezone`: consulta o cambia la zona horaria del sistema.
//!
//! Es setuid de root porque `/etc/localtime` es del sistema y Ajustes corre con
//! la cuenta del usuario. Por eso hace una sola cosa: apuntar ese enlace a una
//! zona que exista en `/usr/share/zoneinfo`. Solo lo permite a root y a los
//! administradores (grupo `wheel`), no lee variables de entorno y no ejecuta
//! otros programas.
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

const ZONEINFO: &str = "/usr/share/zoneinfo";
const LOCALTIME: &str = "/etc/localtime";

/// Nombre de zona bien formado: `Región/Ciudad`, sin salir de la base.
fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && name.split('/').count() <= 3
        && name.split('/').all(|part| {
            part.starts_with(|c: char| c.is_ascii_alphabetic())
                && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
        })
}

/// La zona existe en la base y es un archivo TZif.
fn exists(base: &Path, name: &str) -> bool {
    let path = base.join(name);
    let mut magic = [0u8; 4];
    path.is_file()
        && std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut magic)).is_ok()
        && &magic == b"TZif"
}

/// ¿La cuenta `uid` está en el grupo `wheel`?
fn is_admin(passwd: &str, group: &str, uid: u32) -> bool {
    let user = passwd.lines().find_map(|line| {
        let mut f = line.split(':');
        let name = f.next()?;
        (f.nth(1)?.parse() == Ok(uid)).then_some(name)
    });
    let Some(user) = user.filter(|u| !u.is_empty()) else { return false };
    group.lines().any(|line| {
        let f: Vec<&str> = line.split(':').collect();
        f.len() == 4 && f[0] == "wheel" && f[3].split(',').any(|m| m == user)
    })
}

/// Cambia el enlace de una vez: nunca queda a medias ni sin zona.
fn link(localtime: &Path, name: &str) -> std::io::Result<()> {
    let temporary = localtime.with_extension("new");
    match std::fs::remove_file(&temporary) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::os::unix::fs::symlink(Path::new(ZONEINFO).join(name), &temporary)?;
    std::fs::rename(&temporary, localtime)
}

fn current() -> String {
    std::fs::read_link(LOCALTIME)
        .ok()
        .and_then(|p| p.strip_prefix(ZONEINFO).ok().map(|z| z.display().to_string()))
        .unwrap_or_else(|| "UTC".into())
}

fn set(name: &str) -> Result<(), String> {
    if !valid_name(name) || !exists(Path::new(ZONEINFO), name) {
        return Err(format!("no existe la zona horaria «{}»", name.escape_default()));
    }
    let uid = unsafe { libc::getuid() };
    let read = |path| std::fs::read_to_string(path).unwrap_or_default();
    if uid != 0 && !is_admin(&read("/etc/passwd"), &read("/etc/group"), uid) {
        return Err("solo un administrador puede cambiar la zona horaria".into());
    }
    link(Path::new(LOCALTIME), name).map_err(|e| format!("no se pudo cambiar {LOCALTIME}: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] => {
            println!("{}", current());
            ExitCode::SUCCESS
        }
        ["set", name] => match set(name) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("cairn-timezone: {error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("Uso: cairn-timezone              muestra la zona horaria\n     cairn-timezone set ZONA     la cambia, p. ej. America/Bogota");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_que_no_salen_de_la_base() {
        for good in ["UTC", "America/Bogota", "America/Argentina/Buenos_Aires", "Etc/GMT+5", "America/Port-au-Prince"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in ["", "/etc/shadow", "../../etc/shadow", "America/../../x", "America//Bogota", "a/b/c/d", "America/Bogota/", ".", "UTC\n", "-x"] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn solo_administradores() {
        let passwd = "root:x:0:0::/root:/bin/sh\nana:x:1000:1000::/home/ana:/bin/zsh\neva:x:1001:1001::/home/eva:/bin/zsh\n";
        let group = "root:x:0:\nwheel:x:10:ana\nseat:x:30:ana,eva\n";
        assert!(is_admin(passwd, group, 1000));
        assert!(!is_admin(passwd, group, 1001));
        assert!(!is_admin(passwd, group, 4242));
        assert!(!is_admin(passwd, "wheel:x:10:\n", 1000));
    }

    #[test]
    fn solo_archivos_de_zona_y_cambio_atomico() {
        let dir = std::env::temp_dir().join(format!("cairn-timezone-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("America")).unwrap();
        std::fs::write(dir.join("America/Bogota"), b"TZif2resto").unwrap();
        std::fs::write(dir.join("zone.tab"), b"# tabla").unwrap();
        assert!(exists(&dir, "America/Bogota"));
        assert!(!exists(&dir, "America") && !exists(&dir, "zone") && !exists(&dir, "America/Lima"));
        let localtime = dir.join("localtime");
        for zone in ["UTC", "America/Bogota"] {
            link(&localtime, zone).unwrap();
            assert_eq!(std::fs::read_link(&localtime).unwrap(), Path::new(ZONEINFO).join(zone));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
