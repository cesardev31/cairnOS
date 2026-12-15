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
//! `cairn-login -f USUARIO` abre la sesión sin contraseña; solo lo usa el medio
//! de instalación para su cuenta sin privilegios.
use std::ffi::CString;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;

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

fn authenticate() -> Option<cairn_login::Account> {
    let host = hostname();
    loop {
        let name = String::from_utf8(line(&format!("\n{host} login: "), true)?).unwrap_or_default();
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let mut password = line("Password: ", false)?;
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
        let account = cairn_login::valid_name(name).then(|| cairn_login::account(&passwd, name)).flatten();
        let stored = account
            .as_ref()
            .and_then(|a| cairn_login::shadow(&shadow, &a.name))
            .map(str::to_owned);
        // Mismo coste para una cuenta inexistente que para una existente.
        let ok = cairn_login::verify(&password, stored.as_deref().unwrap_or(cairn_login::DUMMY))
            && stored.is_some();
        password.fill(0);
        if ok {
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

fn own_tty(tty: Option<&std::path::Path>, uid: u32, gid: u32) {
    if let Some(tty) = tty {
        let path = CString::new(tty.as_os_str().as_bytes()).unwrap();
        unsafe {
            libc::chown(path.as_ptr(), uid, gid);
            libc::chmod(path.as_ptr(), 0o600);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if unsafe { libc::geteuid() } != 0 {
        fail("necesita ejecutarse como root");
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
    let tty = tty_path();
    own_tty(tty.as_deref(), account.uid, account.gid);
    let child = unsafe { libc::fork() };
    if child == 0 {
        session(&account, tty.as_deref());
    }
    if child < 0 {
        own_tty(tty.as_deref(), 0, 0);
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
    own_tty(tty.as_deref(), 0, 0);
    std::process::exit(0);
}
