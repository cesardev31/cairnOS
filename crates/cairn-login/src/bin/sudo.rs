//! sudo local para CairnOS / Linux. Destino: crates/cairn-login/src/bin/sudo.rs.
//! El permiso de wheel equivale a administrar la máquina completa.
//! Una sola hebra. Sin NSS, sin PAM y sin intérprete implícito para las órdenes.
//! Requiere /proc, /run privado de cada arranque y Linux con close_range.
#![deny(unsafe_op_in_unsafe_fn)]

use cairn_login::Account;
use std::ffi::{CString, OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Res<T> = Result<T, &'static str>;
const PATH: &str = "/usr/sbin:/usr/bin:/sbin:/bin";
const CACHE: &str = "/run/cairn-sudo";
const TTL: u64 = 300;
const MAX_PASSWORD: usize = 512;
const HELP: &str = "\
Uso: sudo [-knN] [-u USUARIO] [--] ORDEN [ARGUMENTOS…]
     sudo [-knN] [-u USUARIO] (-i | -s)
     sudo [-knN] -v | sudo -l [-u USUARIO] [--] [ORDEN [ARGUMENTOS…]]
     sudo -k | -K | -h | -V
  -u  cuenta destino (root por defecto)
  -i  shell interactivo de inicio en el directorio personal del destino
  -s  shell interactivo del destino en el directorio actual
  -v  valida o renueva la autenticación sin ejecutar una orden
  -k  revoca la sesión actual. Con una acción ignora el sello y no lo renueva
  -K  revoca todas tus sesiones
  -N  no renueva el sello
  -n  no pregunta ni espera un diálogo de autenticación
  -l  consulta la política de wheel sin ejecutar
  -h  ayuda
  -V  versión";

#[derive(PartialEq, Eq, Debug, Copy, Clone)]
enum Action {
    Run,
    Login,
    Shell,
    Validate,
    List,
    Revoke,
    RevokeAll,
    Help,
    Version,
}
#[derive(Debug)]
struct Request {
    action: Action,
    user: Option<String>,
    command: Vec<OsString>,
    force: bool,
    non_interactive: bool,
    no_update: bool,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Res<Request> {
    use Action::*;
    let mut it = args.into_iter();
    let mut req = Request {
        action: Run,
        user: None,
        command: vec![],
        force: false,
        non_interactive: false,
        no_update: false,
    };
    let mut mode = None;
    while let Some(arg) = it.next() {
        let bytes = arg.as_bytes();
        if bytes == b"--" {
            req.command.extend(it);
            break;
        }
        if bytes.len() < 2 || bytes[0] != b'-' {
            req.command.push(arg);
            req.command.extend(it);
            break;
        }
        for (i, &flag) in bytes.iter().enumerate().skip(1) {
            let selected = match flag {
                b'u' => {
                    if req.user.is_some() {
                        return Err("opción -u repetida");
                    }
                    let raw = if i + 1 == bytes.len() {
                        it.next().ok_or("falta el usuario de -u")?.into_vec()
                    } else {
                        bytes[i + 1..].to_vec()
                    };
                    let name = String::from_utf8(raw).map_err(|_| "usuario no válido")?;
                    if !cairn_login::valid_name(&name) {
                        return Err("usuario no válido");
                    }
                    req.user = Some(name);
                    break;
                }
                b'k' => {
                    req.force = true;
                    continue;
                }
                b'n' => {
                    req.non_interactive = true;
                    continue;
                }
                b'N' => {
                    req.no_update = true;
                    continue;
                }
                b's' => Shell,
                b'i' => Login,
                b'v' => Validate,
                b'l' => List,
                b'K' => RevokeAll,
                b'h' => Help,
                b'V' => Version,
                _ => return Err("opción desconocida, consulta sudo -h"),
            };
            if mode.replace(selected).is_some() {
                return Err("modos incompatibles");
            }
        }
    }
    let cmd = !req.command.is_empty();
    req.action = mode.unwrap_or(if req.force && !cmd { Revoke } else { Run });
    if req.command.first().is_some_and(|s| s.is_empty()) {
        return Err("orden vacía");
    }
    match req.action {
        Run if !cmd => return Err("falta la orden, consulta sudo -h"),
        Login | Shell if cmd => {
            return Err("-s y -i son interactivos. Para una orden usa sudo -- ORDEN");
        }
        Validate if cmd || req.user.is_some() => return Err("-v no acepta orden ni destino"),
        List if req.force || req.no_update => return Err("-l no modifica sellos"),
        Help | Version | RevokeAll | Revoke
            if cmd
                || req.user.is_some()
                || req.non_interactive
                || req.no_update
                || (req.force && req.action != Revoke) =>
        {
            return Err("opción aislada incompatible");
        }
        _ => {}
    }
    req.no_update |= req.force;
    Ok(req)
}

fn audit(uid: u32, event: &str) {
    // Solo campos controlados por el programa. Nunca registrar argv, entorno ni contraseñas.
    let out = format!("<85>sudo: pid={} uid={} {}", std::process::id(), uid, event);
    let sent = UnixDatagram::unbound().and_then(|s| {
        s.set_nonblocking(true)?;
        s.send_to(out.as_bytes(), "/dev/log")
    });
    if sent.is_err() {
        let _ = writeln!(
            io::stderr(),
            "sudo: no se pudo enviar el evento a cairn-logd"
        );
    }
}

fn safe_path_label(s: &OsStr) -> String {
    s.as_bytes()
        .iter()
        .take(192)
        .map(|&b| {
            if b.is_ascii_alphanumeric() || b"/._+-".contains(&b) {
                b as char
            } else {
                '?'
            }
        })
        .collect()
}

// Buffers de tamaño fijo durante el uso. No se redimensionan con el secreto dentro.
struct Private(Vec<u8>);
impl Drop for Private {
    fn drop(&mut self) {
        for b in &mut self.0 {
            unsafe { std::ptr::write_volatile(b, 0) }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
impl Private {
    fn text(&self) -> Res<&str> {
        std::str::from_utf8(&self.0).map_err(|_| "base local inválida")
    }
}

fn database(path: &str, shadow: bool) -> Res<Private> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| "no se pudo abrir la base local")?;
    let m = file
        .metadata()
        .map_err(|_| "no se pudo verificar la base local")?;
    let mask = if shadow { 0o077 } else { 0o022 };
    if !m.is_file()
        || m.uid() != 0
        || m.mode() & mask != 0
        || m.len() == 0
        || m.len() > 8 * 1024 * 1024
    {
        return Err("permisos, tipo o tamaño incorrectos en la base local");
    }
    let mut bytes = Private(vec![0; m.len() as usize]);
    file.read_exact(&mut bytes.0)
        .map_err(|_| "lectura incompleta de cuentas")?;
    if file.read(&mut [0; 1]).ok() != Some(0) || bytes.0.contains(&0) {
        return Err("base local inconsistente");
    }
    Ok(bytes)
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}
fn id(s: &str) -> Res<u32> {
    s.parse::<u32>()
        .ok()
        .filter(|v| *v != u32::MAX)
        .ok_or("UID o GID inválido")
}
fn account(text: &str, by_uid: Option<u32>, name: &str) -> Res<Account> {
    let mut found = None;
    for row in lines(text) {
        let f: Vec<_> = row.split(':').collect();
        if f.len() != 7 {
            return Err("passwd mal formado");
        }
        let uid = id(f[2])?;
        if by_uid.map_or(f[0] == name, |n| uid == n) {
            if found.is_some() {
                return Err("cuenta ambigua");
            }
            let a = cairn_login::account(row, f[0]).ok_or("cuenta inválida")?;
            if !cairn_login::valid_name(&a.name)
                || a.gid == u32::MAX
                || (a.uid == 0) != (a.name == "root")
                || !a.home.starts_with('/')
                || (!a.shell.is_empty() && !a.shell.starts_with('/'))
            {
                return Err("cuenta o rutas inválidas");
            }
            found = Some(a);
        }
    }
    let a = found.ok_or("cuenta inexistente")?;
    // La búsqueda por nombre y por UID tiene que identificar la misma fila única.
    if lines(text)
        .filter(|row| {
            let mut f = row.split(':');
            f.next() == Some(a.name.as_str())
                || f.nth(1).and_then(|v| v.parse::<u32>().ok()) == Some(a.uid)
        })
        .count()
        != 1
    {
        return Err("nombre o UID duplicado");
    }
    Ok(a)
}

fn membership(group: &str, me: &Account, target: &Account) -> Res<Vec<u32>> {
    let mut admin = None;
    let mut gids = vec![target.gid];
    for row in lines(group) {
        let f: Vec<_> = row.split(':').collect();
        if f.len() != 4 {
            return Err("group mal formado");
        }
        let gid = id(f[2])?;
        if f[0] == "wheel" {
            if admin.is_some() {
                return Err("wheel ambiguo");
            }
            admin = Some(gid == me.gid || f[3].split(',').any(|s| s == me.name));
        }
        if f[3].split(',').any(|s| s == target.name) {
            gids.push(gid);
        }
    }
    if me.uid != 0 && admin != Some(true) {
        return Err("tu cuenta no pertenece a wheel");
    }
    gids.sort_unstable();
    gids.dedup();
    Ok(gids)
}

#[derive(PartialEq, Eq)]
struct Policy {
    me: Account,
    target: Account,
    groups: Vec<u32>,
}
fn policy(uid: u32, user: &str) -> Res<Policy> {
    let passwd = database("/etc/passwd", false)?;
    let me = account(passwd.text()?, Some(uid), "")?;
    let target = account(passwd.text()?, None, user)?;
    let groups = membership(database("/etc/group", false)?.text()?, &me, &target)?;
    Ok(Policy { me, target, groups })
}

fn valid_hash(value: &str) -> bool {
    let Some(mut tail) = value.strip_prefix("$6$") else {
        return false;
    };
    if let Some(rest) = tail.strip_prefix("rounds=") {
        let Some((n, t)) = rest.split_once('$') else {
            return false;
        };
        if !matches!(n.parse::<u32>(), Ok(1000..=1_000_000)) {
            return false;
        }
        tail = t;
    }
    let Some((salt, hash)) = tail.split_once('$') else {
        return false;
    };
    let valid = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.'))
    };
    (1..=16).contains(&salt.len()) && hash.len() == 86 && valid(salt) && valid(hash)
}
fn day_field(s: &str) -> Res<Option<u64>> {
    match s {
        "" | "-1" => Ok(None),
        _ => s.parse().map(Some).map_err(|_| "fecha de shadow inválida"),
    }
}
fn credential<'a>(text: &'a str, name: &str, today: u64) -> Res<&'a str> {
    let mut rows = lines(text).filter(|s| s.split(':').next() == Some(name));
    let row = rows.next().ok_or("credencial ausente")?;
    let f: Vec<_> = row.split(':').collect();
    if rows.next().is_some() || f.len() != 9 || !valid_hash(f[1]) {
        return Err("credencial inválida o bloqueada");
    }
    let changed = day_field(f[2])?;
    let max = day_field(f[4])?;
    let until = day_field(f[7])?;
    if until.is_some_and(|d| today >= d) {
        return Err("cuenta caducada");
    }
    if changed == Some(0)
        || changed
            .zip(max)
            .is_some_and(|(d, m)| today > d.saturating_add(m))
    {
        return Err("debes cambiar tu contraseña antes de continuar");
    }
    Ok(f[1])
}
fn today() -> Res<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "fecha inválida")?
        .as_secs()
        / 86400)
}
fn now() -> Res<u64> {
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) } != 0 || t.tv_sec < 0 {
        return Err("falló CLOCK_BOOTTIME");
    }
    Ok(t.tv_sec as u64)
}

// El nombre del proceso entre paréntesis admite espacios y paréntesis.
fn stat_fields(text: &str) -> Option<(i32, i32, u64)> {
    let s = text.rsplit_once(") ")?.1;
    let mut fields = s.split_ascii_whitespace();
    let sid = fields.nth(3)?.parse().ok()?; // campo 6
    let tty = fields.next()?.parse().ok()?; // campo 7
    let start = fields.nth(14)?.parse().ok()?; // campo 22
    Some((sid, tty, start))
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
struct Session {
    sid: i32,
    tty: i32,
    start: u64,
}
fn session() -> Option<Session> {
    let (sid, tty, _) = stat_fields(&fs::read_to_string("/proc/self/stat").ok()?)?;
    if sid <= 0 || tty == 0 || sid != unsafe { libc::getsid(0) } {
        return None;
    }
    let (leader, _, start) = stat_fields(&fs::read_to_string(format!("/proc/{sid}/stat")).ok()?)?;
    (leader == sid).then_some(Session { sid, tty, start })
}

// Detecta reemplazos y cambios en shadow sin guardar un derivado de la clave.
fn epoch() -> Res<String> {
    let m = fs::symlink_metadata("/etc/shadow").map_err(|_| "no se puede verificar shadow")?;
    Ok(format!(
        "{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.ctime(),
        m.ctime_nsec()
    ))
}
#[derive(Default, Debug, PartialEq)]
struct State {
    next: u64,
    failures: u32,
    tickets: Vec<(Session, u64, String)>,
}
impl State {
    fn fresh(&self, s: Session, t: u64, version: &str) -> bool {
        self.tickets.iter().any(|(k, at, v)| {
            *k == s && v == version && t.checked_sub(*at).is_some_and(|d| d < TTL)
        })
    }
    fn revoke(&mut self, s: Option<Session>) {
        self.tickets
            .retain(|(k, _, _)| s.is_some() && Some(*k) != s);
    }
    fn grant(&mut self, s: Session, t: u64, version: &str) {
        self.revoke(Some(s));
        self.tickets
            .retain(|(_, at, v)| v == version && t.checked_sub(*at).is_some_and(|d| d < TTL));
        if self.tickets.len() >= 64 {
            self.tickets.remove(0);
        }
        self.tickets.push((s, t, version.into()));
    }
    fn begin_attempt(&mut self, t: u64) {
        self.failures = (self.failures + 1).min(32);
        self.next = t.saturating_add(if self.failures < 3 { 2 } else { 15 });
    }
    fn encode(&self) -> String {
        let mut out = format!("v1 {} {}\n", self.failures, self.next);
        for (s, t, v) in &self.tickets {
            out.push_str(&format!("{} {} {} {} {}\n", s.sid, s.tty, s.start, t, v));
        }
        out
    }
    fn decode(text: &str) -> Option<Self> {
        let mut it = text.lines();
        let mut head = it.next()?.split_ascii_whitespace();
        if head.next()? != "v1" {
            return None;
        }
        let failures = head.next()?.parse().ok()?;
        let next = head.next()?.parse().ok()?;
        if failures > 32 || head.next().is_some() {
            return None;
        }
        let mut tickets = Vec::new();
        for row in it {
            let mut f = row.split_ascii_whitespace();
            let s = Session {
                sid: f.next()?.parse().ok()?,
                tty: f.next()?.parse().ok()?,
                start: f.next()?.parse().ok()?,
            };
            let t = f.next()?.parse().ok()?;
            let v = f.next()?;
            if s.sid <= 0
                || s.tty == 0
                || f.next().is_some()
                || tickets.len() >= 64
                || v.len() > 128
                || !v.bytes().all(|b| b.is_ascii_digit() || b == b':')
                || tickets.iter().any(|(k, _, _)| *k == s)
            {
                return None;
            }
            tickets.push((s, t, v.to_owned()));
        }
        Some(Self {
            next,
            failures,
            tickets,
        })
    }
}

// Solo nombres de un componente generados con UID/PID. Las operaciones se hacen
// respecto al descriptor ya comprobado. El bloqueo nunca se reemplaza al publicar.
struct Cache {
    dir: File,
    _lock: File,
    uid: u32,
    state: State,
}
fn at(dir: &File, name: &CString, flags: i32) -> io::Result<File> {
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK,
            0o600 as libc::mode_t,
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}
fn private_file(file: &File, owner: u32) -> Res<()> {
    let m = file
        .metadata()
        .map_err(|_| "no se pudo verificar el archivo privado")?;
    if !m.is_file() || m.uid() != owner || m.mode() & 0o7777 != 0o600 || m.nlink() != 1 {
        return Err("archivo de autenticación inseguro");
    }
    Ok(())
}
impl Cache {
    fn open(uid: u32, nonblock: bool) -> Res<Self> {
        let run = fs::symlink_metadata("/run").map_err(|_| "falta /run")?;
        if !run.is_dir() || run.uid() != 0 || run.mode() & 0o022 != 0 {
            return Err("/run inseguro");
        }
        Self::in_dir(Path::new(CACHE), uid, nonblock, 0)
    }
    fn in_dir(path: &Path, uid: u32, nonblock: bool, owner: u32) -> Res<Self> {
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(path)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err("no se pudo crear la caché");
        }
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
            .map_err(|_| "directorio de caché no válido")?;
        let m = dir
            .metadata()
            .map_err(|_| "no se pudo verificar el directorio")?;
        if m.uid() != owner || m.mode() & 0o7777 != 0o700 {
            return Err("permisos de caché inseguros");
        }
        let name = CString::new(format!("{uid}.lock")).unwrap();
        let lock = at(&dir, &name, libc::O_CREAT | libc::O_RDWR)
            .map_err(|_| "error de bloqueo de caché")?;
        private_file(&lock, owner)?;
        let how = libc::LOCK_EX | if nonblock { libc::LOCK_NB } else { 0 };
        if unsafe { libc::flock(lock.as_raw_fd(), how) } != 0 {
            return Err("otra autenticación en curso");
        }
        let name = CString::new(uid.to_string()).unwrap();
        let state = match at(&dir, &name, libc::O_RDONLY) {
            Ok(f) => {
                private_file(&f, owner)?;
                let mut raw = String::new();
                f.take(16385)
                    .read_to_string(&mut raw)
                    .map_err(|_| "error al leer sellos")?;
                if raw.len() > 16384 {
                    return Err("estado demasiado grande");
                }
                State::decode(&raw).ok_or("estado de autenticación inválido")?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => State::default(),
            Err(_) => return Err("no se pudo abrir el estado de autenticación"),
        };
        Ok(Self {
            dir,
            _lock: lock,
            uid,
            state,
        })
    }
    fn save(&self) -> Res<()> {
        let d = self.dir.as_raw_fd();
        let dest = CString::new(self.uid.to_string()).unwrap();
        // El lock por UID excluye a todos los escritores, incluida la revocación.
        let tmp = CString::new(format!(".{}.{}.new", self.uid, std::process::id())).unwrap();
        let mut f = at(
            &self.dir,
            &tmp,
            libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY,
        )
        .map_err(|_| "no se pudo crear el sello temporal")?;
        if f.write_all(self.state.encode().as_bytes()).is_err()
            || unsafe { libc::renameat(d, tmp.as_ptr(), d, dest.as_ptr()) } != 0
        {
            unsafe { libc::unlinkat(d, tmp.as_ptr(), 0) };
            return Err("no se pudo publicar el estado de autenticación");
        }
        Ok(())
    }
}

const WATCHED: [i32; 9] = [
    libc::SIGHUP,
    libc::SIGINT,
    libc::SIGQUIT,
    libc::SIGTERM,
    libc::SIGTSTP,
    libc::SIGTTIN,
    libc::SIGTTOU,
    libc::SIGALRM,
    libc::SIGPIPE,
];
struct SignalMask(libc::sigset_t);
impl SignalMask {
    fn block(signals: &[i32]) -> Res<(Self, libc::sigset_t)> {
        let mut set = unsafe { std::mem::zeroed() };
        let mut old = unsafe { std::mem::zeroed() };
        unsafe {
            libc::sigemptyset(&mut set);
            for &s in signals {
                libc::sigaddset(&mut set, s);
            }
            if libc::sigprocmask(libc::SIG_BLOCK, &set, &mut old) != 0 {
                return Err("falló la máscara de señales");
            }
        }
        Ok((Self(old), set))
    }
}
impl Drop for SignalMask {
    fn drop(&mut self) {
        unsafe {
            libc::sigprocmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut());
        }
    }
}
struct Echo {
    fd: RawFd,
    saved: libc::termios,
    active: bool,
}
impl Echo {
    fn disable(fd: RawFd) -> Res<Self> {
        let mut saved: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut saved) } != 0
            || unsafe { libc::tcgetpgrp(fd) != libc::getpgrp() }
        {
            return Err("se requiere terminal en primer plano");
        }
        let mut quiet = saved;
        quiet.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ECHOE | libc::ECHOK);
        quiet.c_lflag |= libc::ICANON | libc::ISIG;
        let guard = Self {
            fd,
            saved,
            active: true,
        };
        let mut actual = saved;
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &quiet) } != 0
            || unsafe { libc::tcgetattr(fd, &mut actual) } != 0
            || actual.c_lflag & (libc::ECHO | libc::ECHONL) != 0
            || actual.c_lflag & libc::ICANON == 0
        {
            return Err("no se pudo desactivar el eco");
        }
        Ok(guard)
    }
    fn restore(&mut self) -> Res<()> {
        if self.active {
            if unsafe { libc::tcsetattr(self.fd, libc::TCSAFLUSH, &self.saved) } != 0 {
                return Err("no se pudo restaurar la terminal");
            }
            self.active = false;
        }
        Ok(())
    }
}
impl Drop for Echo {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn password_bytes(line: &[u8]) -> Res<&[u8]> {
    let pw = line
        .strip_suffix(b"\n")
        .ok_or("contraseña demasiado larga o entrada interrumpida")?;
    if pw.is_empty() || pw.len() > MAX_PASSWORD || pw.contains(&0) {
        return Err("entrada de contraseña inválida");
    }
    Ok(pw)
}

fn ask(name: &str, stored: &str) -> Res<bool> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_CLOEXEC | libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open("/dev/tty")
        .map_err(|_| "se necesita una terminal de control")?;
    let fd = tty.as_raw_fd();
    let mut buf = Private(vec![0; MAX_PASSWORD + 2]);
    let n = {
        let (_mask, set) = SignalMask::block(&WATCHED)?;
        let sig = unsafe { libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK) };
        if sig < 0 {
            return Err("no se pudieron vigilar las señales");
        }
        let _signal_fd = unsafe { File::from_raw_fd(sig) };
        let mut guard = Echo::disable(fd)?;
        write!(tty, "[sudo] contraseña de {name}: ").map_err(|_| "falló el diálogo")?;
        let mut fds = [
            libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: sig,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, 90_000) };
        if rc == 0 {
            return Err("tiempo de autenticación agotado");
        }
        if fds[1].revents & libc::POLLIN != 0 {
            // Consumir la señal de cancelación antes de desbloquearla. Así Ctrl+Z
            // no deja suspendido al lector mientras aún conserva el flock.
            let mut info = [0u8; std::mem::size_of::<libc::signalfd_siginfo>()];
            unsafe {
                libc::read(sig, info.as_mut_ptr().cast(), info.len());
            }
            guard.restore()?;
            let _ = writeln!(tty);
            return Err("diálogo cancelado");
        }
        if rc < 0 || fds[1].revents != 0 || fds[0].revents != libc::POLLIN {
            return Err("diálogo cancelado");
        }
        let n = tty
            .read(&mut buf.0)
            .map_err(|_| "no se pudo leer la terminal")?;
        guard.restore()?;
        let _ = writeln!(tty);
        n
    };
    Ok(cairn_login::verify(password_bytes(&buf.0[..n])?, stored))
}

fn authenticate(cache: &mut Cache, name: &str, stored: &str) -> Res<()> {
    for attempt in 1..=3 {
        let t = now()?;
        if cache.state.next > t {
            let delay = cache.state.next - t;
            if delay > 15 {
                return Err("reloj o límite de intentos inconsistente");
            }
            std::thread::sleep(Duration::from_secs(delay));
        }
        // Persistir antes de la comprobación evita que interrumpirla borre el intento.
        cache.state.begin_attempt(now()?);
        cache.save()?;
        if ask(name, stored)? {
            cache.state.failures = 0;
            cache.state.next = 0;
            cache.save()?;
            return Ok(());
        }
        cache.state.next = now()?.saturating_add(if cache.state.failures < 3 { 2 } else { 15 });
        cache.save()?;
        audit(cache.uid, "event=auth_failure");
        if attempt < 3 {
            let _ = writeln!(io::stderr(), "Contraseña incorrecta. Inténtalo de nuevo.");
        }
    }
    Err("se agotaron los tres intentos")
}

struct Auth {
    cache: Option<Cache>,
    session: Option<Session>,
    epoch: String,
    source: &'static str,
    refresh: bool,
}
impl Auth {
    fn obtain(req: &Request, me: &Account) -> Res<Self> {
        if me.uid == 0 {
            return Ok(Self {
                cache: None,
                session: None,
                epoch: String::new(),
                source: "root",
                refresh: false,
            });
        }
        let mut cache = Cache::open(me.uid, req.non_interactive)?;
        let version = epoch()?;
        let db = database("/etc/shadow", true)?;
        let stored = credential(db.text()?, &me.name, today()?)?;
        let key = session();
        let t = now()?;
        let cached = !req.force && key.is_some_and(|s| cache.state.fresh(s, t, &version));
        if !cached {
            if req.non_interactive {
                return Err("se requiere autenticación");
            }
            authenticate(&mut cache, &me.name, stored)?;
        }
        credential(db.text()?, &me.name, today()?)?;
        if epoch()? != version || key != session() {
            return Err("cambió la sesión o la credencial. Reintenta");
        }
        Ok(Self {
            cache: Some(cache),
            session: key,
            epoch: version,
            source: if cached { "cache" } else { "password" },
            refresh: !req.no_update,
        })
    }
    fn renew(&mut self) -> Res<()> {
        if self.refresh
            && let (Some(c), Some(s)) = (&mut self.cache, self.session)
        {
            if epoch()? != self.epoch || Some(s) != session() {
                return Err("cambió el contexto de autenticación");
            }
            c.state.grant(s, now()?, &self.epoch);
            c.save()?;
        }
        Ok(())
    }
}

fn resolve(name: &OsStr) -> Res<PathBuf> {
    let usable = |p: &Path| fs::metadata(p).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0);
    if name.as_bytes().contains(&b'/') {
        let p = PathBuf::from(name);
        return usable(&p).then_some(p).ok_or("la ruta no es un ejecutable");
    }
    PATH.split(':')
        .map(|d| Path::new(d).join(name))
        .find(|p| usable(p))
        .ok_or("orden no encontrada")
}
fn allowed(k: &str, v: &OsStr) -> bool {
    const KEYS: &[&str] = &[
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "LC_MESSAGES",
        "LC_TIME",
        "LC_NUMERIC",
        "LC_COLLATE",
        "LC_MONETARY",
        "TERM",
        "COLORTERM",
        "NO_COLOR",
    ];
    KEYS.contains(&k)
        && v.len() <= 96
        && v.as_bytes()
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b".@_-+".contains(b))
}
fn cstring(value: &OsStr) -> Res<CString> {
    CString::new(value.as_bytes()).map_err(|_| "byte nulo en un argumento")
}
struct Plan {
    program: CString,
    args: Vec<CString>,
    env: Vec<CString>,
    home: Option<CString>,
}
impl Plan {
    fn prepare(req: &Request, p: &Policy, rgid: u32) -> Res<Self> {
        let dest = &p.target;
        let shell = if dest.shell.is_empty() {
            "/bin/sh"
        } else {
            &dest.shell
        };
        let login = req.action == Action::Login;
        let (path, args) = if login || req.action == Action::Shell {
            let path = resolve(OsStr::new(shell))?;
            let base = path.file_name().ok_or("shell inválido")?.as_bytes();
            let mut name = Vec::new();
            if login {
                name.push(b'-');
            }
            name.extend_from_slice(base);
            (
                path,
                vec![CString::new(name).map_err(|_| "shell inválido")?],
            )
        } else {
            let path = resolve(req.command.first().ok_or("falta una orden")?)?;
            let args = req
                .command
                .iter()
                .map(|s| cstring(s))
                .collect::<Res<Vec<_>>>()?;
            (path, args)
        };
        let mut env = Vec::new();
        for (k, v) in std::env::vars_os() {
            if let Some(name) = k.to_str()
                && allowed(name, &v)
            {
                let mut kv = k;
                kv.push("=");
                kv.push(v);
                env.push(cstring(&kv)?);
            }
        }
        for (k, v) in [
            ("PATH", PATH.to_owned()),
            ("HOME", dest.home.clone()),
            ("SHELL", shell.to_owned()),
            ("USER", dest.name.clone()),
            ("LOGNAME", dest.name.clone()),
            ("SUDO_USER", p.me.name.clone()),
            ("SUDO_UID", p.me.uid.to_string()),
            ("SUDO_GID", rgid.to_string()),
        ] {
            env.push(CString::new(format!("{k}={v}")).map_err(|_| "entorno inválido")?);
        }
        // Omitir argumentos que puedan contener tokens.
        let mut command = OsString::from("SUDO_COMMAND=");
        command.push(&path);
        env.push(cstring(&command)?);
        let home = if login {
            Some(cstring(OsStr::new(&dest.home))?)
        } else {
            None
        };
        Ok(Self {
            program: cstring(path.as_os_str())?,
            args,
            env,
            home,
        })
    }
}
fn ptrs(strings: &[CString]) -> Vec<*const libc::c_char> {
    strings
        .iter()
        .map(|s| s.as_ptr())
        .chain(std::iter::once(std::ptr::null()))
        .collect()
}

fn prepare_process() -> Res<u32> {
    // Este binario empieza y se mantiene monohilo.
    unsafe {
        if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
            return Err("falló la protección de memoria");
        }
        for fd in 0..3 {
            if libc::fcntl(fd, libc::F_GETFD) < 0
                && libc::open(c"/dev/null".as_ptr(), libc::O_RDWR | libc::O_NOCTTY) != fd
            {
                return Err("descriptores estándar inválidos");
            }
        }
        if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) != 0 {
            return Err("no se pudieron cerrar los descriptores heredados");
        }
        for s in WATCHED.into_iter().chain([libc::SIGCHLD, libc::SIGCONT]) {
            if libc::signal(s, libc::SIG_DFL) == libc::SIG_ERR {
                return Err("falló la preparación de señales");
            }
        }
        let mut empty = std::mem::zeroed();
        libc::sigemptyset(&mut empty);
        if libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut()) != 0 {
            return Err("falló la máscara de señales");
        }
        Ok(libc::umask(0o077))
    }
}

// Solo se ejecuta en el hijo. Los buffers y punteros ya se prepararon antes del fork.
fn assume(p: &Policy, actual: &mut [u32]) -> bool {
    let (uid, gid) = (p.target.uid, p.target.gid);
    let (mut a, mut b, mut c) = (0, 0, 0);
    unsafe {
        if libc::prctl(libc::PR_SET_KEEPCAPS, 0, 0, 0, 0) != 0
            || libc::prctl(
                libc::PR_CAP_AMBIENT,
                libc::PR_CAP_AMBIENT_CLEAR_ALL,
                0,
                0,
                0,
            ) != 0
            || libc::setgroups(p.groups.len(), p.groups.as_ptr()) != 0
            || libc::setresgid(gid, gid, gid) != 0
            || libc::setresuid(uid, uid, uid) != 0
            || libc::getresgid(&mut a, &mut b, &mut c) != 0
            || (a, b, c) != (gid, gid, gid)
            || libc::getresuid(&mut a, &mut b, &mut c) != 0
            || (a, b, c) != (uid, uid, uid)
            || libc::getgroups(actual.len() as i32, actual.as_mut_ptr()) != actual.len() as i32
            || actual != p.groups.as_slice()
        {
            return false;
        }
        if uid != 0 {
            // ABI Linux capabilities v3. Dos tripletas effective/permitted/inheritable.
            let header = [0x20080522u32, 0];
            let empty = [0u32; 6];
            let mut got = [0u32; 6];
            if libc::syscall(libc::SYS_capset, header.as_ptr(), empty.as_ptr()) != 0
                || libc::syscall(libc::SYS_capget, header.as_ptr(), got.as_mut_ptr()) != 0
                || got != empty
            {
                return false;
            }
        }
    }
    true
}

fn report_child(fd: RawFd, stage: u8) -> ! {
    unsafe {
        libc::write(fd, (&raw const stage).cast(), 1);
        libc::_exit(126)
    }
}
fn wait_for(pid: i32, set: &libc::sigset_t) -> Res<i32> {
    loop {
        let mut status = 0;
        let got = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG | libc::WUNTRACED) };
        if got < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err("falló la espera de la orden");
        }
        if got == pid {
            if libc::WIFSTOPPED(status) {
                unsafe {
                    libc::raise(libc::SIGSTOP);
                    libc::kill(pid, libc::SIGCONT);
                }
                continue;
            }
            return Ok(status);
        }
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let sig = unsafe { libc::sigwaitinfo(set, &mut info) };
        if sig < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err("falló la espera de señales");
        }
        // Las señales del terminal ya llegan a todo el grupo en primer plano.
        if sig != libc::SIGCHLD && info.si_code <= 0 && unsafe { info.si_pid() } != pid {
            unsafe {
                libc::kill(pid, sig);
            }
        }
    }
}

// Un EOF sin marca previa también puede significar que el hijo murió durante
// la preparación. Solo renovar si llegó la marca y execve no informó un error.
fn startup(reader: &mut impl Read) -> Res<()> {
    let mut byte = [0u8];
    let mut ready = false;
    loop {
        match reader.read(&mut byte) {
            Ok(0) if ready => return Ok(()),
            Ok(0) => return Err("el hijo terminó durante la preparación"),
            Ok(_) if !ready && byte[0] == 0 => ready = true,
            Ok(_) => {
                return Err(match byte[0] {
                    1 => "falló el cierre de descriptores",
                    2 => "falló el cambio de identidad",
                    3 => "directorio personal inaccesible",
                    4 => "falló la restauración de señales",
                    5 => "execve no pudo iniciar la orden",
                    _ => "estado de inicio inesperado",
                });
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("no se pudo confirmar el inicio"),
        }
    }
}
fn launch(plan: Plan, p: &Policy, mut auth: Auth, mask: u32) -> Res<u8> {
    let uid = p.me.uid;
    let mut actual = vec![0; p.groups.len()];
    let argv = ptrs(&plan.args);
    let envp = ptrs(&plan.env);
    let label = safe_path_label(OsStr::from_bytes(plan.program.as_bytes()));
    let tty = auth.session.map(|s| s.tty).unwrap_or(0);
    let event = format!(
        "target={} tty={} method={} program={}",
        p.target.uid, tty, auth.source, label
    );
    let (guard, set) = SignalMask::block(&[
        libc::SIGINT,
        libc::SIGQUIT,
        libc::SIGTERM,
        libc::SIGHUP,
        libc::SIGTSTP,
        libc::SIGCHLD,
    ])?;
    let mut pair = [0; 2];
    if unsafe { libc::pipe2(pair.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err("no se pudo crear el canal de inicio");
    }
    let mut reader = unsafe { File::from_raw_fd(pair[0]) };
    let writer = unsafe { File::from_raw_fd(pair[1]) };
    let start = Instant::now();
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err("no se pudo iniciar el proceso");
    }
    if pid == 0 {
        let err = pair[1];
        unsafe {
            libc::close(pair[0]);
            if libc::syscall(
                libc::SYS_close_range,
                3u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            ) != 0
            {
                report_child(err, 1);
            }
            if !assume(p, &mut actual) {
                report_child(err, 2);
            }
            if let Some(dir) = &plan.home
                && libc::chdir(dir.as_ptr()) != 0
            {
                report_child(err, 3);
            }
            libc::umask(mask | 0o022);
            if libc::sigprocmask(libc::SIG_SETMASK, &guard.0, std::ptr::null_mut()) != 0 {
                report_child(err, 4);
            }
            let mark = 0u8;
            if libc::write(err, (&raw const mark).cast(), 1) != 1 {
                libc::_exit(126);
            }
            libc::execve(plan.program.as_ptr(), argv.as_ptr(), envp.as_ptr());
            report_child(err, 5);
        }
    }
    drop(writer);
    let result = startup(&mut reader);
    drop(reader);
    if result.is_ok()
        && let Err(msg) = auth.renew()
    {
        audit(uid, "event=cache_update_failed");
        let _ = writeln!(io::stderr(), "sudo: {msg}");
    }
    drop(auth); // liberar el bloqueo antes de esperar al programa
    let prefix = if result.is_ok() {
        "started"
    } else {
        "setup_error"
    };
    audit(uid, &format!("event={prefix} child={pid} {event}"));
    let status = wait_for(pid, &set)?;
    let ms = start.elapsed().as_millis();
    result?;
    if libc::WIFSIGNALED(status) {
        let sig = libc::WTERMSIG(status);
        audit(
            uid,
            &format!("event=signal child={pid} signal={sig} ms={ms}"),
        );
        drop(guard);
        unsafe {
            libc::signal(sig, libc::SIG_DFL);
            libc::raise(sig);
        }
        return Ok((128 + sig) as u8);
    }
    let code = libc::WEXITSTATUS(status);
    audit(uid, &format!("event=exit child={pid} code={code} ms={ms}"));
    Ok(code as u8)
}

fn run(uid: u32) -> Res<u8> {
    let req = parse(std::env::args_os().skip(1))?;
    match req.action {
        Action::Help => {
            println!("{HELP}");
            return Ok(0);
        }
        Action::Version => {
            println!("CairnOS sudo {} (wheel, local)", env!("CARGO_PKG_VERSION"));
            return Ok(0);
        }
        _ => {}
    }
    if unsafe { libc::geteuid() } != 0 {
        return Err("la elevación local no está habilitada");
    }
    let mask = prepare_process()?;
    if matches!(req.action, Action::Revoke | Action::RevokeAll) {
        let all = req.action == Action::RevokeAll;
        let key = if all {
            None
        } else {
            Some(session().ok_or("no hay una sesión de terminal válida")?)
        };
        let mut c = Cache::open(uid, false)?;
        c.state.revoke(key);
        c.save()?;
        audit(
            uid,
            if all {
                "event=revoke_all"
            } else {
                "event=revoke"
            },
        );
        return Ok(0);
    }
    let name = req.user.as_deref().unwrap_or("root");
    let p = policy(uid, name)?;
    if req.action == Action::List {
        // La regla de wheel permite cualquier orden. No consultar rutas de terceros como root.
        if uid != 0 {
            let db = database("/etc/shadow", true)?;
            credential(db.text()?, &p.me.name, today()?)?;
        }
        if !req.command.is_empty() {
            println!(
                "La política permite la orden solicitada como {}.",
                p.target.name
            );
        } else if req.user.is_some() {
            println!(
                "{} puede ejecutar cualquier orden como {}.",
                p.me.name, p.target.name
            );
        } else {
            println!(
                "{} puede ejecutar cualquier orden como cualquier usuario.",
                p.me.name
            );
        }
        audit(uid, "event=list");
        return Ok(0);
    }
    let mut auth = Auth::obtain(&req, &p.me)?;
    if policy(uid, name)? != p {
        return Err("la política cambió durante la autenticación");
    }
    if req.action == Action::Validate {
        if uid != 0 && auth.refresh && auth.session.is_none() {
            return Err("no hay una sesión válida para renovar");
        }
        auth.renew()?;
        audit(uid, &format!("event=validate method={}", auth.source));
        return Ok(0);
    }
    let plan = Plan::prepare(&req, &p, unsafe { libc::getgid() })?;
    launch(plan, &p, auth, mask)
}
fn main() -> ExitCode {
    let uid = unsafe { libc::getuid() };
    match run(uid) {
        Ok(status) => ExitCode::from(status),
        Err(msg) => {
            if unsafe { libc::geteuid() } == 0 {
                audit(uid, &format!("event=denied_or_failed reason={msg}"));
            }
            let _ = writeln!(io::stderr(), "sudo: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    const USERS: &str = "root:x:0:0:Root:/root:/bin/sh\nana:x:1000:1000:Ana:/home/ana:/bin/sh\nbob:x:1001:1001:Bob:/home/bob:/bin/sh\n";
    const GROUP: &str = "root:x:0:\nwheel:x:10:ana\nvideo:x:27:bob\nrender:x:28:ana,bob\n";
    const A: Session = Session {
        sid: 40,
        tty: 101,
        start: 400,
    };
    const B: Session = Session {
        sid: 41,
        tty: 102,
        start: 401,
    };
    fn cli(a: &[&str]) -> Res<Request> {
        parse(a.iter().map(OsString::from))
    }
    fn sample() -> Policy {
        let me = account(USERS, Some(1000), "").unwrap();
        let target = account(USERS, None, "bob").unwrap();
        let groups = membership(GROUP, &me, &target).unwrap();
        Policy { me, target, groups }
    }
    #[test]
    fn invalid_modes() {
        for args in [
            &["-v", "ls"][..],
            &["-iv"],
            &["-is"],
            &["-lv"],
            &["-h", "ls"],
            &["-V", "ls"],
            &["-K", "true"],
            &["-s", "ls"],
            &["-i", "ls"],
            &["-k", "-l"],
            &["-u", "ana", "-ubob", "ls"],
            &["-u"],
            &["-x"],
            &["-n"],
            &[""],
            &[],
        ] {
            assert!(cli(args).is_err(), "{args:?}");
        }
    }
    #[test]
    fn login_and_reset() {
        let r = cli(&["-ik"]).unwrap();
        assert!(r.force && r.no_update);
        assert_eq!(r.action, Action::Login);
        assert_eq!(cli(&["-k"]).unwrap().action, Action::Revoke);
        assert_eq!(cli(&["-K"]).unwrap().action, Action::RevokeAll);
        let r = cli(&["-k", "id"]).unwrap();
        assert!(r.force && r.no_update && r.action == Action::Run);
    }
    #[test]
    fn validation_and_list() {
        let r = cli(&["-Nnv"]).unwrap();
        assert_eq!(r.action, Action::Validate);
        assert!(r.non_interactive && r.no_update && !r.force);
        assert_eq!(
            cli(&["-l", "-u", "bob", "id"]).unwrap().action,
            Action::List
        );
    }
    #[test]
    fn options_end_with_command() {
        let r = cli(&["-uana", "pacman", "-S", "htop"]).unwrap();
        assert_eq!(r.user.as_deref(), Some("ana"));
        assert_eq!(r.command, ["pacman", "-S", "htop"]);
        assert_eq!(
            cli(&["--", "-rara", "--"]).unwrap().command,
            ["-rara", "--"]
        );
    }
    #[test]
    fn accounts_must_be_unique() {
        assert!(account(USERS, Some(99), "").is_err());
        for extra in ["otra:x:1000:1::/:/bin/sh", "ana:x:11:1::/:/bin/sh"] {
            let text = format!("{USERS}{extra}");
            assert!(account(&text, Some(1000), "").is_err());
            assert!(account(&text, None, "ana").is_err());
        }
    }
    #[test]
    fn invalid_identity_is_rejected() {
        for u in [
            "other:x:0:0::/:/bin/sh",
            "other:x:4294967295:1::/:/bin/sh",
            "other:x:10:4294967295::/:/bin/sh",
            "other:x:10:10::/:sh",
        ] {
            assert!(account(u, None, "other").is_err());
        }
    }
    #[test]
    fn wheel_and_target_groups() {
        let mut p = sample();
        assert_eq!(p.groups, [27, 28, 1001]);
        assert!(membership(GROUP, &p.target, &p.me).is_err());
        p.target.gid = 10;
        assert!(membership(GROUP, &p.target, &p.me).is_ok());
        assert!(membership(&format!("{GROUP}wheel:x:11:ana"), &p.me, &p.target).is_err());
        assert!(membership("wheel:x:bad:ana", &p.me, &p.target).is_err());
        assert!(membership("root:x:0:\n", &p.me, &p.target).is_err());
    }
    #[test]
    fn missing_or_locked_hash() {
        for pw in ["", "!", "*", "!$6$foo", "$6$x$bad", cairn_login::DUMMY] {
            assert!(credential(&format!("ana:{pw}:1:0:99999:7:::"), "ana", 3).is_err());
        }
        assert!(credential("", "ana", 3).is_err());
        let huge = "$6$rounds=999999999$sal$".to_string() + &"a".repeat(86);
        assert!(!valid_hash(&huge));
    }
    #[test]
    fn credential_lifecycle() {
        let h = cairn_login::crypt(b"test only", "$6$rounds=1000$sal$").unwrap();
        let record = format!("ana:{h}:10:0:10:7::30:");
        assert_eq!(credential(&record, "ana", 12), Ok(h.as_str()));
        assert!(credential(&record, "ana", 21).is_err());
        assert!(credential(&format!("ana:{h}:10:0:99:7::30:"), "ana", 30).is_err());
        assert!(credential(&format!("ana:{h}:0:0:99:7:::"), "ana", 30).is_err());
        assert!(credential(&format!("{record}\n{record}"), "ana", 12).is_err());
    }
    #[test]
    fn password_length() {
        assert!(password_bytes(b"\n").is_err());
        assert!(password_bytes(b"a\0b\n").is_err());
        assert!(password_bytes(b"abc").is_err());
        let mut line = vec![b'x'; MAX_PASSWORD];
        line.push(b'\n');
        assert_eq!(password_bytes(&line).unwrap().len(), MAX_PASSWORD);
        line.insert(0, b'y');
        assert!(password_bytes(&line).is_err());
    }
    #[test]
    fn session_stat_handles_spaces_and_parentheses() {
        let text = "7 (x ) y) R 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28";
        assert_eq!(stat_fields(text), Some((12, 13, 28)));
        assert_eq!(stat_fields("broken"), None);
        assert_eq!(
            stat_fields(&fs::read_to_string("/proc/self/stat").unwrap())
                .unwrap()
                .0,
            unsafe { libc::getsid(0) }
        );
    }
    #[test]
    fn expiry_is_strict() {
        let mut state = State::default();
        state.grant(A, 100, "1");
        assert!(state.fresh(A, 100, "1"));
        assert!(state.fresh(A, 399, "1"));
        assert!(!state.fresh(A, 400, "1"));
        assert!(!state.fresh(A, 99, "1"));
        assert!(!state.fresh(A, 100, "2"));
        assert!(!state.fresh(Session { start: 401, ..A }, 101, "1"));
        assert!(!state.fresh(Session { tty: 102, ..A }, 101, "1"));
    }
    #[test]
    fn terminals_and_invalidation() {
        let mut state = State::default();
        state.grant(A, 1, "1");
        state.grant(B, 2, "1");
        assert!(state.fresh(A, 3, "1") && state.fresh(B, 3, "1"));
        state.revoke(Some(A));
        assert!(!state.fresh(A, 3, "1") && state.fresh(B, 3, "1"));
        state.revoke(None);
        assert!(state.tickets.is_empty());
    }
    #[test]
    fn revocation_does_not_reset_failures() {
        let mut state = State::default();
        state.begin_attempt(1);
        assert_eq!(state.next, 3);
        state.begin_attempt(3);
        state.begin_attempt(5);
        state.revoke(None);
        assert_eq!((state.next, state.failures), (20, 3));
        assert_eq!(State::decode(&state.encode()).unwrap(), state);
    }
    #[test]
    fn malformed_state_fails_closed() {
        for s in [
            "",
            "v2 0 0",
            "v1 0 0 extra",
            "v1 33 0",
            "v1 0 0\n1 0 2 3 4",
            "v1 0 0\n1 2 3 4 5\n1 2 3 4 5",
            "v1 0 0\n1 2 3 4 x!",
        ] {
            assert!(State::decode(s).is_none());
        }
    }

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let mut path = std::env::temp_dir()
                .join("cairn-sudo-test-XXXXXX")
                .into_os_string()
                .into_vec();
            path.push(0);
            assert!(!unsafe { libc::mkdtemp(path.as_mut_ptr().cast()) }.is_null());
            path.pop();
            Self(PathBuf::from(OsString::from_vec(path)))
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn locked_atomic_state() {
        let temp = Scratch::new();
        let uid = unsafe { libc::getuid() };
        let mut c = Cache::in_dir(&temp.0, 10, true, uid).unwrap();
        c.state.grant(A, 55, "1:2:3");
        c.save().unwrap();
        assert!(Cache::in_dir(&temp.0, 10, true, uid).is_err());
        c.state.grant(B, 57, "1:2:3");
        c.save().unwrap();
        drop(c);
        let c = Cache::in_dir(&temp.0, 10, true, uid).unwrap();
        assert!(c.state.fresh(A, 58, "1:2:3") && c.state.fresh(B, 58, "1:2:3"));
        assert!(
            Cache::in_dir(&temp.0, 11, true, uid)
                .unwrap()
                .state
                .tickets
                .is_empty()
        );
    }
    #[test]
    fn rejects_links_and_public_cache() {
        let temp = Scratch::new();
        let uid = unsafe { libc::getuid() };
        symlink("not-a-ticket", temp.0.join("42")).unwrap();
        assert!(Cache::in_dir(&temp.0, 42, true, uid).is_err());
        fs::set_permissions(&temp.0, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Cache::in_dir(&temp.0, 43, true, uid).is_err());
    }
    #[test]
    fn exact_arguments() {
        let mut r = cli(&["/bin/echo", "Cairn OS", "", "$USER"]).unwrap();
        r.command.push(OsString::from_vec(vec![0xff, 0xfe]));
        let plan = Plan::prepare(&r, &sample(), 1000).unwrap();
        assert_eq!(plan.args.len(), 5);
        for (c, raw) in plan.args.iter().zip(r.command.iter()) {
            assert_eq!(c.as_bytes(), raw.as_bytes());
        }
        assert!(
            plan.env
                .iter()
                .any(|v| v.as_bytes() == b"SUDO_COMMAND=/bin/echo")
        );
        assert!(plan.env.iter().any(|v| v.as_bytes() == b"HOME=/home/bob"));
        assert!(plan.env.iter().any(|v| v.as_bytes() == b"SUDO_GID=1000"));
        assert!(plan.env.iter().all(|v| !v.as_bytes().ends_with(b"$USER")));
    }
    #[test]
    fn login_uses_target_home() {
        let p = Plan::prepare(&cli(&["-i"]).unwrap(), &sample(), 1000).unwrap();
        assert_eq!(p.args[0].as_bytes(), b"-sh");
        assert_eq!(p.home.unwrap().as_bytes(), b"/home/bob");
    }
    #[test]
    fn environment_and_audit() {
        assert!(allowed("LANG", OsStr::new("es_CO.UTF-8")));
        for (k, v) in [
            ("LC_CUSTOM", "x"),
            ("TZ", "UTC"),
            ("LANG", "../x"),
            ("TERM", "x\n"),
            ("LD_PRELOAD", "x"),
        ] {
            assert!(!allowed(k, OsStr::new(v)));
        }
        assert_eq!(safe_path_label(OsStr::new("x\n y\u{1b}")), "x??y?");
    }
    #[test]
    fn startup_confirmation() {
        assert!(startup(&mut &[0u8][..]).is_ok());
        for stream in [&[][..], &[1u8], &[2], &[3], &[4], &[0, 5], &[0, 0], &[255]] {
            assert!(startup(&mut &stream[..]).is_err());
        }
    }
    // El supervisor recolecta directamente al hijo con waitpid.
    #[allow(clippy::zombie_processes)]
    fn status_of(mut command: Command, terminate: bool) -> i32 {
        let mut child = command.spawn().unwrap();
        let pid = child.id() as i32;
        if terminate {
            child.kill().unwrap();
        }
        let mut info = unsafe { std::mem::zeroed() };
        // Evitar depender del hilo que recibe SIGCHLD en el ejecutable de pruebas.
        assert_eq!(
            unsafe {
                libc::waitid(
                    libc::P_PID,
                    child.id(),
                    &mut info,
                    libc::WEXITED | libc::WNOWAIT,
                )
            },
            0
        );
        let (_mask, set) = SignalMask::block(&[libc::SIGCHLD]).unwrap();
        wait_for(pid, &set).unwrap()
    }
    #[test]
    fn monitor_collects_exit_code() {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", "exit 42"]);
        let status = status_of(c, false);
        assert!(libc::WIFEXITED(status));
        assert_eq!(libc::WEXITSTATUS(status), 42);
    }
    #[test]
    fn monitor_collects_signal() {
        let mut c = Command::new("/bin/sleep");
        c.arg("5");
        let status = status_of(c, true);
        assert!(libc::WIFSIGNALED(status));
        assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
    }
    #[test]
    fn real_terminal_dialog() {
        // Sesión aislada, con una credencial sintética. stdin no es la terminal.
        if let Ok(kind) = std::env::var("CAIRN_UNIT_PTY") {
            let h = cairn_login::crypt(b"test-local", "$6$rounds=1000$sal$").unwrap();
            assert!(session().is_some());
            match kind.as_str() {
                "ok" => assert_eq!(ask("ana", &h), Ok(true)),
                "long" | "cancel" => assert!(ask("ana", &h).is_err()),
                _ => unreachable!(),
            }
            return;
        }
        for kind in ["ok", "long", "cancel"] {
            let (mut m, mut s) = (-1, -1);
            assert_eq!(
                unsafe {
                    libc::openpty(
                        &mut m,
                        &mut s,
                        std::ptr::null_mut(),
                        std::ptr::null(),
                        std::ptr::null(),
                    )
                },
                0
            );
            let mut master = unsafe { File::from_raw_fd(m) };
            let slave = unsafe { File::from_raw_fd(s) };
            let mut cmd = Command::new(std::env::current_exe().unwrap());
            cmd.args(["--exact", "tests::real_terminal_dialog", "--test-threads=1"])
                .env("CAIRN_UNIT_PTY", kind)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(slave.try_clone().unwrap());
            unsafe {
                cmd.pre_exec(move || {
                    libc::close(m);
                    if libc::setsid() < 0 || libc::ioctl(2, libc::TIOCSCTTY, 0) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    // El hilo del banco de pruebas no debe consumir el SIGINT destinado al lector.
                    let mut blocked = std::mem::zeroed();
                    libc::sigemptyset(&mut blocked);
                    libc::sigaddset(&mut blocked, libc::SIGINT);
                    libc::sigprocmask(libc::SIG_BLOCK, &blocked, std::ptr::null_mut());
                    libc::alarm(8);
                    Ok(())
                });
            }
            let mut child = cmd.spawn().unwrap();
            let mut fd = libc::pollfd {
                fd: m,
                events: libc::POLLIN,
                revents: 0,
            };
            assert!(unsafe { libc::poll(&mut fd, 1, 5000) } > 0);
            let mut q = [0; 128];
            let n = master.read(&mut q).unwrap();
            assert!(q[..n].starts_with(b"[sudo]"));
            let mut term: libc::termios = unsafe { std::mem::zeroed() };
            assert_eq!(unsafe { libc::tcgetattr(s, &mut term) }, 0);
            assert_eq!(term.c_lflag & libc::ECHO, 0);
            if kind == "cancel" {
                master.write_all(&[3]).unwrap();
            } else if kind == "long" {
                master.write_all(&[b'x'; MAX_PASSWORD + 1]).unwrap();
                master.write_all(b"\n").unwrap();
            } else {
                master.write_all(b"test-local\n").unwrap();
            }
            let status = child.wait().unwrap();
            assert_eq!(unsafe { libc::tcgetattr(s, &mut term) }, 0);
            assert_ne!(term.c_lflag & libc::ECHO, 0, "modo {kind}");
            assert!(status.success(), "{kind} {status}");
        }
    }
}
