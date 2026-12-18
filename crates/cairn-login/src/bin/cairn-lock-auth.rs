//! Verificador para el bloqueo de sesión. Se instala setuid root, como el
//! `unix_chkpwd` de otros sistemas: solo comprueba la contraseña de quien lo
//! ejecuta (su uid real), no lee el entorno ni argumentos y responde un byte por
//! intento. Los intentos de todo el equipo pasan de uno en uno y cada fallo
//! espera dos segundos, así que no sirve para probar contraseñas en masa.
use std::io::{Read, Write};

const LOCK: &str = "/run/cairn-lock-auth.lock";

fn account_uid(passwd: &str, uid: u32) -> Option<cairn_login::Account> {
    if !(1000..60000).contains(&uid) {
        return None;
    }
    let name = passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        fields.next()?;
        (fields.next()?.parse::<u32>().ok()? == uid).then_some(name)
    })?;
    cairn_login::account(passwd, name)
}

/// Cerrojo común a todos los intentos; se suelta al salir del proceso.
fn serialize() -> Option<std::fs::File> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(LOCK)
        .ok()?;
    (unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0).then_some(file)
}

fn main() {
    if unsafe { libc::geteuid() } != 0 || std::env::args_os().count() != 1 {
        std::process::exit(2);
    }
    let uid = unsafe { libc::getuid() };
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let Some(account) = account_uid(&passwd, uid) else {
        std::process::exit(2)
    };
    serve(
        uid,
        &account.name,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        || {
            let held = serialize();
            (std::fs::read("/etc/shadow").unwrap_or_default(), held)
        },
        || std::thread::sleep(std::time::Duration::from_secs(2)),
    );
}

fn serve(
    uid: u32,
    name: &str,
    mut input: impl Read,
    mut output: impl Write,
    mut shadow_source: impl FnMut() -> (Vec<u8>, Option<std::fs::File>),
    mut failed_delay: impl FnMut(),
) {
    if output
        .write_all(b"CAIRN-AUTH")
        .and_then(|_| output.write_all(&uid.to_be_bytes()))
        .and_then(|_| output.flush())
        .is_err()
    {
        return;
    }
    loop {
        let mut length = [0; 2];
        if input.read_exact(&mut length).is_err() {
            return;
        }
        let length = u16::from_be_bytes(length) as usize;
        if length > 512 {
            return;
        }
        let mut password = vec![0; length];
        if input.read_exact(&mut password).is_err() {
            password.fill(0);
            return;
        }
        // El cerrojo se mantiene durante la comprobación y la espera del fallo.
        let (mut shadow, held) = shadow_source();
        let stored = std::str::from_utf8(&shadow)
            .ok()
            .and_then(|s| cairn_login::shadow(s, name));
        let valid = stored.is_some_and(|stored| cairn_login::verify(&password, stored));
        password.fill(0);
        shadow.fill(0);
        if !valid {
            failed_delay();
        }
        drop(held);
        if output
            .write_all(&[u8::from(valid)])
            .and_then(|_| output.flush())
            .is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solo_selecciona_la_cuenta_personal_que_lo_ejecuta() {
        let passwd = "root:x:0:0:root:/root:/bin/sh\nana:x:1000:1000:Ana:/home/ana:/bin/sh\nbeto:x:1001:1001:Beto:/home/beto:/bin/sh\n";
        assert_eq!(account_uid(passwd, 1000).unwrap().name, "ana");
        assert_eq!(account_uid(passwd, 1001).unwrap().name, "beto");
        assert!(account_uid(passwd, 0).is_none());
        assert!(account_uid(passwd, 2000).is_none());
    }
    #[test]
    fn protocolo_comprueba_la_cuenta_e_invalida_contrasenas_erroneas() {
        let hash = cairn_login::crypt(b"correcta", "$6$rounds=1000$test$").unwrap();
        let shadow = format!("ana:{hash}:1::::::\nbeto:!:1::::::\n");
        let mut input = Vec::new();
        for secret in [b"incorrecta".as_slice(), b"correcta"] {
            input.extend_from_slice(&(secret.len() as u16).to_be_bytes());
            input.extend_from_slice(secret);
        }
        let mut output = Vec::new();
        let mut delays = 0;
        serve(
            1000,
            "ana",
            input.as_slice(),
            &mut output,
            || (shadow.as_bytes().to_vec(), None),
            || delays += 1,
        );
        assert_eq!(&output[..10], b"CAIRN-AUTH");
        assert_eq!(&output[10..14], &1000u32.to_be_bytes());
        assert_eq!(&output[14..], &[0, 1]);
        assert_eq!(delays, 1);
        let mut output = Vec::new();
        serve(
            1001,
            "beto",
            input.as_slice(),
            &mut output,
            || (shadow.as_bytes().to_vec(), None),
            || {},
        );
        assert_eq!(&output[14..], &[0, 0]);
        let mut output = Vec::new();
        serve(
            1000,
            "ana",
            &[0xff, 0xff][..],
            &mut output,
            || panic!("petición enorme"),
            || {},
        );
        assert_eq!(output.len(), 14);
    }
}
