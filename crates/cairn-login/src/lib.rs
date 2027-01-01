//! Credenciales de CairnOS: SHA-512 crypt (`$6$`) y lectura de las bases de
//! cuentas (`/etc/passwd`, `/etc/shadow`, `/etc/group`) sin NSS.
//!
//! Lo usan el inicio de sesión de las consolas y el instalador, que genera la
//! credencial de la cuenta nueva con [`hash`].
use sha2::{Digest, Sha512};

const ALPHABET: &[u8; 64] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const DEFAULT_ROUNDS: u32 = 5000;
/// Rondas con las que el sistema genera credenciales nuevas.
pub const ROUNDS: u32 = 200_000;

fn repeated(source: &[u8], length: usize) -> Vec<u8> {
    source.iter().copied().cycle().take(length).collect()
}

/// SHA-512 crypt según la especificación de Ulrich Drepper.
fn sha512_crypt(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 64] {
    let b = Sha512::new().chain_update(password).chain_update(salt).chain_update(password).finalize();
    let mut a = Sha512::new().chain_update(password).chain_update(salt);
    a.update(repeated(&b, password.len()));
    let mut length = password.len();
    while length > 0 {
        if length & 1 == 1 {
            a.update(b);
        } else {
            a.update(password);
        }
        length >>= 1;
    }
    let a = a.finalize();
    let mut dp = Sha512::new();
    for _ in 0..password.len() {
        dp.update(password);
    }
    let p = repeated(&dp.finalize(), password.len());
    let mut ds = Sha512::new();
    for _ in 0..16 + usize::from(a[0]) {
        ds.update(salt);
    }
    let s = repeated(&ds.finalize(), salt.len());
    let mut c: [u8; 64] = a.into();
    for round in 0..rounds {
        let mut h = Sha512::new();
        if round & 1 == 1 { h.update(&p) } else { h.update(c) }
        if round % 3 != 0 { h.update(&s) }
        if round % 7 != 0 { h.update(&p) }
        if round & 1 == 1 { h.update(c) } else { h.update(&p) }
        c = h.finalize().into();
    }
    c
}

fn encode(c: &[u8; 64]) -> String {
    const ORDER: [(usize, usize, usize); 21] = [
        (0, 21, 42), (22, 43, 1), (44, 2, 23), (3, 24, 45), (25, 46, 4), (47, 5, 26), (6, 27, 48),
        (28, 49, 7), (50, 8, 29), (9, 30, 51), (31, 52, 10), (53, 11, 32), (12, 33, 54),
        (34, 55, 13), (56, 14, 35), (15, 36, 57), (37, 58, 16), (59, 17, 38), (18, 39, 60),
        (40, 61, 19), (62, 20, 41),
    ];
    let mut out = String::with_capacity(86);
    let mut push = |mut word: u32, count: usize| {
        for _ in 0..count {
            out.push(ALPHABET[(word & 0x3f) as usize] as char);
            word >>= 6;
        }
    };
    for (x, y, z) in ORDER {
        push(u32::from(c[x]) << 16 | u32::from(c[y]) << 8 | u32::from(c[z]), 4);
    }
    push(u32::from(c[63]), 2);
    out
}

/// Parámetros de una credencial `$6$[rounds=N$]sal$...`.
fn parse(setting: &str) -> Option<(Option<u32>, &str)> {
    let rest = setting.strip_prefix("$6$")?;
    let (rounds, rest) = match rest.strip_prefix("rounds=") {
        Some(tail) => {
            let (number, tail) = tail.split_once('$')?;
            (Some(number.parse::<u32>().ok()?.clamp(1000, 999_999_999)), tail)
        }
        None => (None, rest),
    };
    let salt = rest.split('$').next()?;
    let salt = &salt[..salt.len().min(16)];
    Some((rounds, salt))
}

/// Calcula la credencial completa con la sal y las rondas de `setting`.
pub fn crypt(password: &[u8], setting: &str) -> Option<String> {
    let (rounds, salt) = parse(setting)?;
    let digest = sha512_crypt(password, salt.as_bytes(), rounds.unwrap_or(DEFAULT_ROUNDS));
    Some(match rounds {
        Some(rounds) => format!("$6$rounds={rounds}${salt}${}", encode(&digest)),
        None => format!("$6${salt}${}", encode(&digest)),
    })
}

/// Credencial nueva con [`ROUNDS`] rondas. `salt` admite solo el alfabeto de crypt.
pub fn hash(password: &[u8], salt: &str) -> Option<String> {
    if salt.is_empty() || salt.len() > 16 || !salt.bytes().all(|b| ALPHABET.contains(&b)) {
        return None;
    }
    crypt(password, &format!("$6$rounds={ROUNDS}${salt}$"))
}

/// Comprueba la contraseña en tiempo constante respecto al contenido.
/// Las cuentas bloqueadas (`!`, `*`) o sin credencial SHA-512 nunca coinciden.
pub fn verify(password: &[u8], stored: &str) -> bool {
    let Some(computed) = crypt(password, stored) else { return false };
    let (a, b) = (computed.as_bytes(), stored.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Credencial de relleno para que un usuario inexistente tarde lo mismo.
pub const DUMMY: &str = "$6$rounds=200000$cairnloginfill$";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
}

/// Busca una cuenta en el contenido de `/etc/passwd`.
pub fn account(passwd: &str, name: &str) -> Option<Account> {
    passwd.lines().find_map(|line| {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() != 7 || f[0] != name {
            return None;
        }
        Some(Account {
            name: f[0].to_owned(),
            uid: f[2].parse().ok()?,
            gid: f[3].parse().ok()?,
            home: f[5].to_owned(),
            shell: f[6].to_owned(),
        })
    })
}

/// Credencial de `name` en el contenido de `/etc/shadow`.
pub fn shadow<'a>(shadow: &'a str, name: &str) -> Option<&'a str> {
    shadow.lines().find_map(|line| {
        let mut f = line.split(':');
        (f.next()? == name).then(|| f.next()).flatten()
    })
}

/// Grupos suplementarios de `name` en el contenido de `/etc/group`.
pub fn groups(group: &str, name: &str) -> Vec<u32> {
    group
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(':').collect();
            if f.len() == 4 && f[3].split(',').any(|m| m == name) { f[2].parse().ok() } else { None }
        })
        .collect()
}

/// Grupo que ve todos los procesos: `/proc` se los esconde a los demás.
const WATCHERS: &str = "procmon";
/// Primera cuenta de una persona; por debajo son de servicios.
const PERSON: u32 = 1000;

/// Los grupos de la sesión de una persona. Ve todos los procesos, como en cualquier escritorio:
/// los programas de Windows y los antitrampas miran quién más hay y, si `/proc` les esconde
/// algo, se niegan a abrir («Launch Error: 256» de Easy Anti-Cheat). Los servicios siguen sin
/// verse entre ellos.
pub fn session_groups(group: &str, account: &Account) -> Vec<u32> {
    let mut gids = groups(group, &account.name);
    gids.push(account.gid);
    let watchers = group.lines().find_map(|l| l.strip_prefix(WATCHERS)?.strip_prefix(':')?.split(':').nth(1)?.parse().ok());
    if let Some(gid) = watchers.filter(|gid| account.uid >= PERSON && !gids.contains(gid)) {
        gids.push(gid);
    }
    gids
}

/// Nombre de usuario aceptable: sin separadores ni caracteres de control.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && !name.starts_with('-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_reference_vectors() {
        // Vectores de la especificación SHA-crypt de Drepper.
        assert_eq!(crypt(b"Hello world!", "$6$saltstring").unwrap(),
            "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1");
        assert_eq!(crypt(b"Hello world!", "$6$rounds=10000$saltstringsaltstring").unwrap(),
            "$6$rounds=10000$saltstringsaltst$OW1/O6BYHV6BcXZu8QVeXbDWra3Oeqh0sbHbbMCVNSnCM/UrjmM0Dp8vOuZeHBy/YTBmSK6H9qs/y3RnOaw5v.");
        assert_eq!(crypt(b"we have a short salt string but not a short password", "$6$rounds=77777$short").unwrap(),
            "$6$rounds=77777$short$WuQyW2YR.hBNpjjRhpYD/ifIw05xdfeEyQoMxIXbkvr0gge1a1x3yRULJ5CCaUeOxFmtlcGZelFl5CxtgfiAc0");
        assert_eq!(crypt(b"a very much longer text to encrypt.  This one even stretches over morethan one line.", "$6$rounds=1400$anotherlongsaltstring").unwrap(),
            "$6$rounds=1400$anotherlongsalts$POfYwTEok97VWcjxIiSOjiykti.o/pQs.wPvMxQ6Fm7I6IoYN3CmLs66x9t0oSwbtEW7o7UmJEiDwGqd8p4ur1");
        assert_eq!(crypt(b"the minimum number is still observed", "$6$rounds=10$roundstoolow").unwrap(),
            "$6$rounds=1000$roundstoolow$kUMsbe306n21p9R.FRkW3IGn.S9NPN0x50YhH1xhLsPuWGsUSklZt58jaTfF4ZEQpyUNGc0dqbpBYYBaHHrsX.");
    }

    #[test]
    fn verifies_and_rejects() {
        let stored = hash(b"secreto", "abcdefgh12345678").unwrap();
        assert!(stored.starts_with("$6$rounds=200000$abcdefgh12345678$"));
        assert!(verify(b"secreto", &stored));
        assert!(!verify(b"secretO", &stored));
        assert!(!verify(b"", "!"));
        assert!(!verify(b"", "*"));
        assert!(!verify(b"x", "$1$md5$abc"));
        assert!(hash(b"x", "con:dos").is_none());
    }

    #[test]
    fn reads_account_databases() {
        let passwd = "root:x:0:0:Root:/root:/bin/sh\ncairn:x:1000:1000:Cairn:/home/cairn:/usr/bin/zsh\n";
        let a = account(passwd, "cairn").unwrap();
        assert_eq!((a.uid, a.gid, a.home.as_str(), a.shell.as_str()), (1000, 1000, "/home/cairn", "/usr/bin/zsh"));
        assert!(account(passwd, "nadie").is_none());
        assert_eq!(shadow("root:!:1::::::\ncairn:$6$x$y:1::::::\n", "cairn"), Some("$6$x$y"));
        assert_eq!(groups("video:x:44:cairn,otro\naudio:x:63:\ninput:x:97:cairn\n", "cairn"), vec![44, 97]);
        let file = "procmon:x:26:\nvideo:x:44:cairn,servicio\n";
        assert_eq!(session_groups(file, &a), vec![44, 1000, 26]);
        assert_eq!(session_groups("procmon:x:26:cairn\n", &a), vec![26, 1000]);
        assert_eq!(session_groups("procmonitor:x:9:\n", &a), vec![1000]);
        let service = account("servicio:x:960:960::/:/bin/sh\n", "servicio").unwrap();
        assert_eq!(session_groups(file, &service), vec![44, 960]);
        assert!(valid_name("cairnuser") && !valid_name("a:b") && !valid_name("-f") && !valid_name(""));
    }
}
