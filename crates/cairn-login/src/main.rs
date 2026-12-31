//! `cairn-login`: inicio de sesión en una consola (pantalla o serie).
//!
//! El init lo lanza como root con la consola ya abierta como terminal de
//! control. Pide usuario y contraseña sin límite de tiempo, verifica la
//! credencial SHA-512 crypt de `/etc/shadow` y abre la sesión en un proceso
//! hijo con los privilegios de la cuenta. Códigos de salida que entiende el
//! init:
//! - 0: una sesión autenticada terminó.
//! - 2: la consola se cerró o falló antes de autenticar (el init lo relanza).
//!
//! En la consola gráfica de un sistema instalado (`/dev/ttyN` con
//! `/etc/cairn/installed`) muestra la pantalla de inicio `cairn-greeter`, que
//! corre con la cuenta sin privilegios `cairn-greeter` y le pide verificar las
//! credenciales por un socket. Si no está disponible, usa la petición de texto.
//!
//! Varias cuentas pueden tener su sesión abierta a la vez, cada una en una
//! consola virtual (ver `seats`).
//!
//! `cairn-login -f USUARIO` abre la sesión sin contraseña; solo lo usa el medio
//! de instalación para su cuenta sin privilegios.
use std::ffi::CString;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;

mod seats;
mod portrait;

const BEFORE_LOGIN: i32 = 2;

fn out(text: &str) {
    let mut stdout = std::io::stdout();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
}

/// Lee una línea de la consola. `None` si la consola se cerró.
fn line(prompt: &str, echo: bool) -> Option<Vec<u8>> {
    let mut saved: libc::termios = unsafe { std::mem::zeroed() };
    let terminal = unsafe { libc::tcgetattr(0, &mut saved) } == 0;
    if !echo && terminal {
        let mut quiet = saved;
        quiet.c_lflag &= !(libc::ECHO | libc::ECHOE | libc::ECHOK);
        quiet.c_lflag |= libc::ECHONL;
        // Sin vaciar la entrada: lo que ya se tecleó se conserva, pero el eco se
        // corta antes de mostrar la petición.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &quiet) };
    }
    out(prompt);
    let mut value = Vec::with_capacity(64);
    let mut closed = false;
    loop {
        let mut byte = 0u8;
        let n = unsafe { libc::read(0, (&raw mut byte).cast(), 1) };
        if n == 1 {
            if byte == b'\n' || byte == b'\r' {
                break;
            }
            if value.len() < 512 {
                value.push(byte);
            }
        } else if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        } else {
            closed = true;
            break;
        }
    }
    if !echo && terminal {
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &saved) };
    }
    if closed {
        value.fill(0);
        None
    } else {
        Some(value)
    }
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "cairnos".into())
}

fn tty_path() -> Option<std::path::PathBuf> {
    std::fs::read_link("/proc/self/fd/0").ok().filter(|p| p.starts_with("/dev/"))
}

/// Cuenta de `name` si `password` coincide con su credencial de `/etc/shadow`.
fn check(name: &str, password: &[u8]) -> Option<cairn_login::Account> {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
    let account = cairn_login::valid_name(name).then(|| cairn_login::account(&passwd, name)).flatten();
    let stored = account.as_ref().and_then(|a| cairn_login::shadow(&shadow, &a.name)).map(str::to_owned);
    // Mismo coste para una cuenta inexistente que para una existente.
    let ok = cairn_login::verify(password, stored.as_deref().unwrap_or(cairn_login::DUMMY)) && stored.is_some();
    if ok { account } else { None }
}

fn authenticate() -> Option<cairn_login::Account> {
    let host = hostname();
    loop {
        let name = String::from_utf8(line(&format!("\n{host} login: "), true)?).unwrap_or_default();
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let mut password = line("Password: ", false)?;
        let account = check(name, &password);
        password.fill(0);
        if account.is_some() {
            return account;
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
        out("Login incorrect\n");
    }
}

fn fail(message: &str) -> ! {
    out(&format!("cairn-login: {message}\n"));
    std::process::exit(BEFORE_LOGIN)
}

/// Lo que una cuenta puede pedir por encima de lo normal:
/// - Prioridad de tiempo real, para que el sonido no se entrecorte (como `@audio` en
///   otros sistemas); el kernel reserva siempre una parte del procesador para lo demás.
/// - Muchos archivos abiertos a la vez: los juegos de Windows y algunas herramientas de
///   desarrollo pasan de mil. Se empieza en 1024, porque los programas que aún usan
///   `select` fallan por encima, y quien necesite más lo sube solo.
fn allow_more() {
    let limits = [(libc::RLIMIT_RTPRIO, 95, 95), (libc::RLIMIT_NICE, 31, 31), (libc::RLIMIT_NOFILE, 1024, 524_288)];
    for (resource, soft, hard) in limits {
        let limit = libc::rlimit { rlim_cur: soft, rlim_max: hard };
        unsafe { libc::setrlimit(resource, &limit) };
    }
}

/// Proceso hijo: deja root, prepara el entorno y ejecuta el shell de la cuenta.
fn session(account: &cairn_login::Account, tty: Option<&std::path::Path>) -> ! {
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let mut gids = cairn_login::groups(&group, &account.name);
    gids.push(account.gid);
    let shell = if std::path::Path::new(&account.shell).is_file() { account.shell.as_str() } else { "/bin/sh" };
    let base = shell.rsplit('/').next().unwrap_or("sh");
    let program = CString::new(shell).unwrap();
    let argv0 = CString::new(format!("-{base}")).unwrap();
    let console = tty.map(|t| t.as_os_str().as_bytes().starts_with(b"/dev/tty") && t.as_os_str().as_bytes().get(8).is_some_and(u8::is_ascii_digit)).unwrap_or(false);
    let env = [
        format!("HOME={}", account.home),
        format!("USER={}", account.name),
        format!("LOGNAME={}", account.name),
        format!("SHELL={shell}"),
        "PATH=/usr/bin:/bin".to_owned(),
        format!("TERM={}", if console { "linux" } else { "vt100" }),
    ];
    let env: Vec<CString> = env.into_iter().map(|e| CString::new(e).unwrap()).collect();
    allow_more();
    unsafe {
        if libc::setgroups(gids.len(), gids.as_ptr()) != 0
            || libc::setresgid(account.gid, account.gid, account.gid) != 0
            || libc::setresuid(account.uid, account.uid, account.uid) != 0
            || libc::getuid() != account.uid
            || (account.uid != 0 && libc::setuid(0) == 0)
        {
            fail("no se pudieron ceder los privilegios");
        }
    }
    if std::env::set_current_dir(&account.home).is_err() {
        let _ = std::env::set_current_dir("/");
    }
    let argv = [argv0.as_ptr(), std::ptr::null()];
    let mut envp: Vec<*const libc::c_char> = env.iter().map(|e| e.as_ptr()).collect();
    envp.push(std::ptr::null());
    unsafe { libc::execve(program.as_ptr(), argv.as_ptr(), envp.as_ptr()) };
    fail("no se pudo ejecutar el shell")
}

/// Marcador en la consola del sistema, como los del init.
fn mark(text: &str) {
    if let Ok(mut console) = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NOCTTY).open("/dev/console") {
        let _ = console.write_all(format!("{text}\n").as_bytes());
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || text.len() > 1024 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

enum Greeting {
    Login(cairn_login::Account),
    PowerOff,
    /// No hay pantalla de inicio o terminó sin autenticar: se usa el texto.
    Unavailable,
}

const GREETER: &str = "cairn-greeter";
/// La sesión gráfica, que en modo `--greeter` abre la pantalla de inicio.
const SESSION: &str = "/usr/bin/cairn-session";

/// Consola gráfica de un sistema instalado con la pantalla de inicio disponible.
fn graphical_console(tty: Option<&std::path::Path>) -> Option<cairn_login::Account> {
    let tty = tty?.as_os_str().as_bytes();
    let virtual_console = tty.starts_with(b"/dev/tty") && tty.len() > 8 && tty[8..].iter().all(u8::is_ascii_digit);
    if !virtual_console
        || !std::path::Path::new("/etc/cairn/installed").exists()
        || !std::path::Path::new(SESSION).is_file()
    {
        return None;
    }
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    cairn_login::account(&passwd, GREETER).filter(|a| a.uid != 0)
}

/// Lanza la pantalla de inicio con la cuenta sin privilegios y atiende sus
/// peticiones de autenticación por un socket heredado.
fn greet(greeter: &cairn_login::Account) -> Greeting {
    use std::io::{BufRead, BufReader};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::net::UnixStream;
    let mut fds = [0; 2];
    if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0, fds.as_mut_ptr()) } != 0 {
        return Greeting::Unavailable;
    }
    let (ours, theirs) = unsafe { (UnixStream::from_raw_fd(fds[0]), UnixStream::from_raw_fd(fds[1])) };
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let mut gids = cairn_login::groups(&group, &greeter.name);
    gids.push(greeter.gid);
    let env: Vec<CString> = [
        format!("HOME={}", greeter.home),
        format!("USER={}", greeter.name),
        format!("LOGNAME={}", greeter.name),
        "PATH=/usr/bin:/bin".to_owned(),
        "TERM=linux".to_owned(),
        "CAIRN_GREETER_FD=3".to_owned(),
        "CAIRN_GREETER_PORTRAITS=1".to_owned(),
        format!("CAIRN_GREETER_LANG={}", portrait::language().unwrap_or_default()),
    ]
    .into_iter()
    .map(|e| CString::new(e).unwrap())
    .collect();
    let program = CString::new(SESSION).unwrap();
    let mode = CString::new("--greeter").unwrap();
    let child = unsafe { libc::fork() };
    if child == 0 {
        unsafe {
            // Grupo de procesos propio: se puede terminar entero si no cierra solo.
            libc::setpgid(0, 0);
            if libc::dup2(theirs.as_raw_fd(), 3) != 3
                || libc::setgroups(gids.len(), gids.as_ptr()) != 0
                || libc::setresgid(greeter.gid, greeter.gid, greeter.gid) != 0
                || libc::setresuid(greeter.uid, greeter.uid, greeter.uid) != 0
                || libc::setuid(0) == 0
            {
                libc::_exit(127);
            }
            let _ = std::env::set_current_dir("/");
            let argv = [program.as_ptr(), mode.as_ptr(), std::ptr::null()];
            let mut envp: Vec<*const libc::c_char> = env.iter().map(|e| e.as_ptr()).collect();
            envp.push(std::ptr::null());
            libc::execve(program.as_ptr(), argv.as_ptr(), envp.as_ptr());
            libc::_exit(127);
        }
    }
    drop(theirs);
    if child < 0 {
        return Greeting::Unavailable;
    }
    let mut result = Greeting::Unavailable;
    let mut writer = ours.try_clone().ok();
    let mut reader = BufReader::new(&ours);
    let mut request = String::new();
    loop {
        request.clear();
        match reader.read_line(&mut request) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                // Autenticado pero la pantalla no cerró: se termina.
                unsafe { libc::kill(-child, libc::SIGTERM) };
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        let mut fields = request.trim_end_matches('\n').split('\t');
        match (fields.next(), fields.next(), fields.next()) {
            (Some("portrait"), Some(name), None) => {
                let data = portrait::for_user(name).unwrap_or_default();
                let size = (data.len() as u32).to_be_bytes();
                if let Some(w) = writer.as_mut() {
                    let _ = w.write_all(&size).and_then(|_| w.write_all(&data));
                }
            }
            (Some("ready"), None, None) => mark("CAIRN_GREETER_READY"),
            (Some("poweroff"), None, None) => {
                mark("CAIRN_GREETER_POWEROFF");
                result = Greeting::PowerOff;
                unsafe { libc::kill(-child, libc::SIGTERM) };
                break;
            }
            (Some("auth"), Some(name), Some(secret)) if matches!(result, Greeting::Unavailable) => {
                let mut password = unhex(secret).unwrap_or_default();
                let account = check(name, &password);
                password.fill(0);
                let reply: &[u8] = if account.is_some() { b"ok\n" } else { b"fail\n" };
                match account {
                    Some(account) => {
                        mark(&format!("CAIRN_GREETER_LOGIN user={}", account.name));
                        result = Greeting::Login(account);
                        let _ = ours.set_read_timeout(Some(std::time::Duration::from_secs(10)));
                    }
                    None => {
                        mark("CAIRN_GREETER_LOGIN_FAILED");
                        std::thread::sleep(std::time::Duration::from_secs(2));
                    }
                }
                if let Some(w) = writer.as_mut() {
                    let _ = w.write_all(reply);
                }
            }
            _ => {}
        }
    }
    unsafe {
        let mut status = 0;
        while libc::waitpid(child, &mut status, 0) < 0
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
        {}
    }
    result
}

/// Abre la sesión de `account` en un proceso hijo y espera a que termine.
fn run_session(account: &cairn_login::Account, tty: Option<&std::path::Path>) {
    own_tty(tty, account.uid, account.gid);
    runtime_directory(account);
    let child = unsafe { libc::fork() };
    if child == 0 {
        session(account, tty);
    }
    if child < 0 {
        own_tty(tty, 0, 0);
        fail("no se pudo abrir la sesión");
    }
    // El shell controla el terminal; este proceso solo espera y devuelve la consola.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGQUIT, libc::SIG_IGN);
        libc::signal(libc::SIGTSTP, libc::SIG_IGN);
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        let mut status = 0;
        while libc::waitpid(child, &mut status, 0) < 0
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
        {}
    }
    own_tty(tty, 0, 0);
}

/// `/run/user/UID`, privado de la cuenta, donde la sesión deja sus sockets.
fn runtime_directory(account: &cairn_login::Account) {
    use std::os::unix::fs::DirBuilderExt;
    let path = format!("/run/user/{}", account.uid);
    if account.uid != 0 && std::fs::DirBuilder::new().mode(0o700).create(&path).is_ok() {
        let _ = std::os::unix::fs::lchown(&path, Some(account.uid), Some(account.gid));
    }
}

fn own_tty(tty: Option<&std::path::Path>, uid: u32, gid: u32) {
    if let Some(tty) = tty {
        let path = CString::new(tty.as_os_str().as_bytes()).unwrap();
        unsafe {
            libc::chown(path.as_ptr(), uid, gid);
            libc::chmod(path.as_ptr(), 0o600);
        }
    }
}

fn automatic_login() -> Option<cairn_login::Account> {
    use std::os::unix::fs::MetadataExt;
    // Consume el intento incluso si la opción está apagada. Un reinicio del
    // proceso de login durante este arranque debe mostrar el selector.
    std::fs::File::create_new("/run/cairn-login-started").ok()?;
    let path = "/etc/cairn-autologin";
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
        return None;
    }
    let config = std::fs::read_to_string(path).ok()?;
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    let shadow = std::fs::read_to_string("/etc/shadow").ok()?;
    automatic_account(&config, &passwd, &shadow)
}

fn automatic_account(config: &str, passwd: &str, shadow: &str) -> Option<cairn_login::Account> {
    let (uid, name) = config.trim_end().split_once(':')?;
    let account = cairn_login::account(passwd, name)?;
    let stored = cairn_login::shadow(shadow, name)?;
    (account.uid >= 1000 && account.uid.to_string() == uid && stored.starts_with("$6$") && cairn_login::valid_name(name)).then_some(account)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if unsafe { libc::geteuid() } != 0 {
        fail("necesita ejecutarse como root");
    }
    let tty = tty_path();
    let added = args.get(1).is_some_and(|a| a == seats::ADDED);
    let console = seats::console(tty.as_deref());
    if args.len() == 1 || added {
        // En la consola gráfica de un sistema instalado: pantalla de inicio.
        // Al cerrar la sesión se vuelve a ella; el apagado se pide desde ella.
        if let Some(greeter) = graphical_console(tty.as_deref()) {
            let mut automatic = if !added && console == Some(1) { automatic_login() } else { None };
            loop {
                if let Some(number) = console {
                    seats::occupy(number, None);
                    seats::wait_visible(number);
                }
                match automatic.take().map(Greeting::Login).unwrap_or_else(|| greet(&greeter)) {
                    Greeting::Login(account) => {
                        if let Some(open) = seats::find(Some(account.uid)) {
                            mark(&format!("CAIRN_SESSION_RESUMED console={open}"));
                            if added && let Some(number) = console {
                                seats::leave(number);
                            }
                            seats::show(open);
                            if added {
                                std::process::exit(0);
                            }
                            continue;
                        }
                        if let Some(number) = console {
                            seats::occupy(number, Some(account.uid));
                            seats::serve(account.uid, number);
                        }
                        run_session(&account, tty.as_deref());
                        seats::stop_serving(account.uid);
                        mark("CAIRN_SESSION_ENDED");
                    }
                    Greeting::PowerOff => {
                        if seats::power_off() {
                            // El init ya está cerrando todo y termina este proceso.
                            std::thread::sleep(std::time::Duration::from_secs(60));
                        }
                        std::process::exit(0)
                    }
                    Greeting::Unavailable => {
                        mark("CAIRN_GREETER_UNAVAILABLE");
                        if added {
                            std::process::exit(BEFORE_LOGIN);
                        }
                        break;
                    }
                }
            }
        }
    }
    let account = match args.get(1).map(String::as_str) {
        Some("-f") => {
            let name = args.get(2).filter(|n| cairn_login::valid_name(n)).unwrap_or_else(|| fail("usuario no válido"));
            let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
            cairn_login::account(&passwd, name).unwrap_or_else(|| fail("la cuenta no existe"))
        }
        None => match authenticate() {
            Some(account) => account,
            None => std::process::exit(BEFORE_LOGIN),
        },
        Some(_) => fail("uso: cairn-login [-f USUARIO]"),
    };
    run_session(&account, tty.as_deref());
    std::process::exit(0);
}

#[test]
fn automatic_login_requires_the_same_unlocked_personal_account() {
    let passwd = "root:x:0:0:Root:/root:/bin/sh\nana:x:1000:1000:Ana:/home/ana:/bin/sh\n";
    let shadow = "ana:$6$salt$hash:1::::::\nroot:$6$salt$hash:1::::::\n";
    assert!(automatic_account("1000:ana\n", passwd, shadow).is_some());
    for config in ["0:root", "1001:ana", "1000:otro", "1000:ana\n0:root", ""] {
        assert!(automatic_account(config, passwd, shadow).is_none());
    }
    assert!(automatic_account("1000:ana", passwd, "ana:!$6$salt$hash:1::::::").is_none());
}
