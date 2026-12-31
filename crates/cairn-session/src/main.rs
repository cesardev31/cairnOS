//! `cairn-session`: la sesión gráfica de CairnOS.
//!
//! - Sin argumentos (los que lleve pasan al compositor): prepara el entorno de la
//!   cuenta, abre el bus de sesión, PipeWire, el compositor y el shell, y vigila
//!   el shell para volver a abrirlo si se cierra. En el medio de instalación abre
//!   el asistente en lugar del escritorio.
//! - `--greeter`: la pantalla de inicio, con el compositor y `cairn-greeter` como
//!   único cliente.
//!
//! Atiende en `$XDG_RUNTIME_DIR/cairn-session.sock`, solo a su cuenta, la orden
//! `reload-shell` (también `cairn-session --reload-shell`): cierra el shell para
//! que se abra el programa nuevo tras una actualización, sin tocar el compositor
//! ni las ventanas.
mod leftovers;
mod prefs;

use prefs::Prefs;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const INSTALLER: &str = "/usr/share/cairnos/installer/manifest.json";

/// Orden para un proceso hijo. Este proceso bloquea las señales de fin para
/// atenderlas en un hilo (`on_termination`), y los hijos heredarían el bloqueo:
/// el shell no se cerraría al recargarlo. Cada hijo empieza sin señales bloqueadas.
fn command(program: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(program);
    unsafe {
        command.pre_exec(|| {
            let mut empty: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut empty);
            libc::pthread_sigmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut());
            Ok(())
        });
    }
    command
}

fn uid() -> u32 {
    unsafe { libc::getuid() }
}

fn signal(pid: i32, sig: i32) {
    if pid > 0 {
        unsafe { libc::kill(pid, sig) };
    }
}

fn alive(pid: i32) -> bool {
    pid > 0 && unsafe { libc::kill(pid, 0) } == 0
}

/// Archivo de registro de la cuenta, añadiendo al final.
fn log(path: &Path) -> Stdio {
    OpenOptions::new().create(true).append(true).mode(0o600).open(path).map_or(Stdio::null(), Stdio::from)
}

/// Espera a que el compositor abra su socket (hasta 10 s, mientras viva).
fn wait_socket(socket: &Path, compositor: i32) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while !socket.exists() && alive(compositor) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    socket.exists()
}

/// Código de salida como lo daría `sh`: el del proceso, o 128 + señal.
fn status_code(status: std::io::Result<std::process::ExitStatus>) -> u8 {
    use std::os::unix::process::ExitStatusExt;
    match status {
        Ok(s) => s.code().map(|c| c as u8).or(s.signal().map(|n| 128 + n as u8)).unwrap_or(1),
        Err(_) => 1,
    }
}

/// Las señales de fin (cierre de sesión, apagado) cierran el compositor y la
/// sesión termina en orden. Se atienden en un hilo propio.
fn on_termination(compositor: i32) {
    let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
    unsafe {
        libc::sigemptyset(&mut set);
        for s in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
            libc::sigaddset(&mut set, s);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }
    std::thread::spawn(move || {
        let mut received = 0;
        if unsafe { libc::sigwait(&set, &mut received) } == 0 {
            signal(compositor, libc::SIGTERM);
        }
    });
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if uid() == 0 {
        eprintln!("La sesión gráfica requiere un usuario sin root.");
        return ExitCode::from(1);
    }
    let result = match args.first().map(String::as_str) {
        Some("--greeter") => greeter(),
        Some("--reload-shell") => ask("reload-shell"),
        _ => session(&args),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("cairn-session: {e}");
            ExitCode::from(1)
        }
    }
}

fn runtime_dir() -> PathBuf {
    PathBuf::from(format!("/run/user/{}", uid()))
}

/// Envía una orden a la sesión abierta de esta cuenta.
/// Pide a `cairn-power` que reinicie el equipo; `true` si lo aceptó.
fn request_reboot() -> bool {
    let Ok(mut stream) = UnixStream::connect("/run/cairn-power.sock") else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reply = String::new();
    stream.write_all(b"reboot\n").is_ok() && stream.read_to_string(&mut reply).is_ok() && reply.trim() == "ok"
}

fn ask(order: &str) -> Result<u8, String> {
    use std::io::Read;
    let path = runtime_dir().join("cairn-session.sock");
    let mut stream = UnixStream::connect(&path).map_err(|e| format!("no hay una sesión abierta ({e})"))?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
    stream.write_all(format!("{order}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    match reply.trim() {
        "ok" => Ok(0),
        other => Err(other.trim_start_matches("error ").to_owned()),
    }
}

// ── Pantalla de inicio ───────────────────────────────────────────────────────

/// La lanza `cairn-login` como la cuenta `cairn-greeter`, con el canal de
/// autenticación en el descriptor 3; termina cuando `cairn-greeter` cierra.
fn greeter() -> Result<u8, String> {
    let runtime = runtime_dir();
    let chosen = std::env::var("CAIRN_GREETER_LANG").unwrap_or_default();
    let lang = format!("{}.UTF-8", Prefs::parse(&format!("language={chosen}")).locale());
    // SAFETY: aún no hay otros hilos.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &runtime);
        std::env::set_var("XDG_SESSION_TYPE", "wayland");
        std::env::set_var("LIBSEAT_BACKEND", "seatd");
        std::env::set_var("LANG", lang);
        std::env::set_var("XCURSOR_THEME", "Cairn");
        std::env::set_var("XCURSOR_SIZE", "24");
        libc::umask(0o077);
    }
    let log_path = runtime.join("greeter.log");
    let keyboard = prefs::greeter_keyboard(fs::read_to_string("/etc/cairn/keyboard").ok().as_deref());
    let name = "cairn-greeter";
    let socket = runtime.join(name);
    // El de la vez anterior haría creer que el compositor ya está listo.
    let _ = fs::remove_file(&socket);
    let _ = fs::remove_file(runtime.join(format!("{name}.lock")));
    let mut compositor = command("/usr/bin/cairn-compositor")
        .args(["--backend", "drm", "--socket", name, "--xkb-layout", keyboard])
        .stdout(log(&log_path))
        .stderr(log(&log_path))
        .spawn()
        .map_err(|e| format!("cairn-compositor: {e}"))?;
    let pid = compositor.id() as i32;
    on_termination(pid);
    let mut status = 1;
    if wait_socket(&socket, pid) {
        status = status_code(
            command("/usr/bin/cairn-greeter")
                .env("WAYLAND_DISPLAY", name)
                .stdout(log(&log_path))
                .stderr(log(&log_path))
                .status(),
        );
    }
    signal(pid, libc::SIGTERM);
    let _ = compositor.wait();
    Ok(status)
}

// ── Sesión de la cuenta ──────────────────────────────────────────────────────

/// Entorno de la sesión, que heredan el compositor, el shell y las apps.
/// Devuelve los teclados elegidos.
fn environment(home: &Path, runtime: &Path) -> String {
    let prefs = fs::read_to_string(home.join(".config/cairn/desktop.conf")).map(|t| Prefs::parse(&t)).unwrap_or_default();
    let lang = std::env::var("CAIRN_LANG").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| format!("{}.UTF-8", prefs.locale()));
    let data = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let home_text = home.display();
    // SAFETY: aún no hay otros hilos.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", runtime);
        std::env::set_var("XDG_SESSION_TYPE", "wayland");
        std::env::set_var("XDG_CURRENT_DESKTOP", "Cairn");
        std::env::set_var("LIBSEAT_BACKEND", "seatd");
        std::env::set_var("LANG", lang);
        for category in ["TIME", "NUMERIC", "MONETARY", "MEASUREMENT", "PAPER", "ADDRESS", "TELEPHONE"] {
            std::env::set_var(format!("LC_{category}"), format!("{}.UTF-8", prefs.region));
        }
        // La zona horaria es la de /etc/localtime: con TZ, cambiarla en Ajustes no tendría efecto.
        std::env::remove_var("TZ");
        std::env::remove_var("LC_ALL");
        // Las apps instaladas con `cairn` también cuentan para abrir archivos y buscar iconos.
        std::env::set_var(
            "XDG_DATA_DIRS",
            format!("{home_text}/.local/state/cairn/programs/current/share:{home_text}/.local/share/flatpak/exports/share:{data}"),
        );
        // Los accesos directos que cree Flatpak abren la app con `cairn run`.
        std::env::set_var("FLATPAK_BINARY", "/usr/bin/cairn");
        // Tema de cursores Cairn para las apps que lo cargan por su cuenta (GTK, Xcursor).
        if std::env::var_os("XCURSOR_THEME").is_none() {
            std::env::set_var("XCURSOR_THEME", "Cairn");
        }
        if std::env::var_os("XCURSOR_SIZE").is_none() {
            std::env::set_var("XCURSOR_SIZE", "24");
        }
    }
    prefs.keyboard
}

/// Carpetas personales en español (xdg-user-dirs) y sus accesos en el panel
/// lateral de Archivos. Solo la primera vez: después manda lo que elija la persona.
fn user_dirs(home: &Path) {
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    if config.join("user-dirs.dirs").exists() {
        return;
    }
    let _ = fs::create_dir_all(config.join("gtk-3.0"));
    for dir in ["Escritorio", "Descargas", "Plantillas", "Público", "Documentos", "Música", "Imágenes", "Vídeos"] {
        let _ = fs::create_dir_all(home.join(dir));
    }
    let _ = fs::write(
        config.join("user-dirs.dirs"),
        "XDG_DESKTOP_DIR=\"$HOME/Escritorio\"\nXDG_DOWNLOAD_DIR=\"$HOME/Descargas\"\nXDG_TEMPLATES_DIR=\"$HOME/Plantillas\"\n\
         XDG_PUBLICSHARE_DIR=\"$HOME/Público\"\nXDG_DOCUMENTS_DIR=\"$HOME/Documentos\"\nXDG_MUSIC_DIR=\"$HOME/Música\"\n\
         XDG_PICTURES_DIR=\"$HOME/Imágenes\"\nXDG_VIDEOS_DIR=\"$HOME/Vídeos\"\n",
    );
    let bookmarks = config.join("gtk-3.0/bookmarks");
    if !bookmarks.exists() {
        let home = home.display();
        let lines: String = [("Documentos", "Documentos"), ("Descargas", "Descargas"), ("Im%C3%A1genes", "Imágenes"), ("M%C3%BAsica", "Música"), ("V%C3%ADdeos", "Vídeos")]
            .iter()
            .map(|(path, name)| format!("file://{home}/{path} {name}\n"))
            .collect();
        let _ = fs::write(bookmarks, lines);
    }
}

/// Procesos de apoyo que terminan con la sesión.
#[derive(Default)]
struct Helpers(Vec<Child>);

impl Helpers {
    fn start(&mut self, program: &str, args: &[&str], state: &Path, display: Option<&str>) -> Option<u32> {
        let name = Path::new(program).file_name()?.to_str()?;
        let mut command = command(program);
        command.args(args).stdout(log(&state.join(format!("{name}.log")))).stderr(log(&state.join(format!("{name}.log"))));
        if let Some(display) = display {
            command.env("WAYLAND_DISPLAY", display);
        }
        let child = command.spawn().map_err(|e| eprintln!("cairn-session: {program}: {e}")).ok()?;
        let pid = child.id();
        self.0.push(child);
        Some(pid)
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        for child in &mut self.0 {
            signal(child.id() as i32, libc::SIGTERM);
        }
        for child in &mut self.0 {
            let _ = child.wait();
        }
    }
}

/// El shell (fondo, dock, isla, barra) es un cliente aparte: si falla o se
/// recarga, se vuelve a abrir mientras viva el compositor.
struct Shell {
    pid: AtomicI32,
    running: AtomicBool,
}

impl Shell {
    fn supervise(self: &Arc<Self>, compositor: i32, socket: String, state: PathBuf) -> std::thread::JoinHandle<()> {
        let shell = self.clone();
        std::thread::spawn(move || {
            while shell.running.load(Ordering::Relaxed) && alive(compositor) {
                let log_path = state.join("shell.log");
                match command("/usr/bin/cairn-shell").env("WAYLAND_DISPLAY", &socket).stderr(log(&log_path)).spawn() {
                    Ok(mut child) => {
                        shell.pid.store(child.id() as i32, Ordering::Relaxed);
                        let _ = child.wait();
                        shell.pid.store(0, Ordering::Relaxed);
                    }
                    Err(e) => eprintln!("cairn-session: cairn-shell: {e}"),
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        })
    }

    fn reload(&self) -> bool {
        let pid = self.pid.load(Ordering::Relaxed);
        signal(pid, libc::SIGTERM);
        pid > 0
    }

    fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
        self.reload();
    }
}

/// Canal de órdenes de la sesión. Solo responde a su propia cuenta.
fn control(path: PathBuf, shell: Arc<Shell>) {
    let _ = fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => return eprintln!("cairn-session: {}: {e}", path.display()),
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = answer(stream, &shell);
        }
    });
}

fn answer(mut stream: UnixStream, shell: &Shell) -> std::io::Result<()> {
    let mut cred = libc::ucred { pid: 0, uid: u32::MAX, gid: 0 };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let fd = std::os::fd::AsRawFd::as_raw_fd(&stream);
    let ok = unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast(), &mut length) } == 0;
    if !ok || cred.uid != uid() {
        return stream.write_all(b"error permiso\n");
    }
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new(stream.try_clone()?).take_line(&mut line)?;
    let reply = match line.trim() {
        "reload-shell" if shell.reload() => "ok\n",
        "reload-shell" => "error sin shell\n",
        "ping" => "ok\n",
        _ => "error orden desconocida\n",
    };
    stream.write_all(reply.as_bytes())
}

trait TakeLine {
    fn take_line(self, line: &mut String) -> std::io::Result<usize>;
}

impl<R: std::io::Read> TakeLine for BufReader<R> {
    fn take_line(self, line: &mut String) -> std::io::Result<usize> {
        use std::io::Read;
        self.take(256).read_line(line)
    }
}

fn session(args: &[String]) -> Result<u8, String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("falta HOME")?);
    let runtime = runtime_dir();
    match fs::metadata(&runtime) {
        Ok(m) if m.is_dir() && m.uid() == uid() => {}
        _ => return Err("falta el directorio privado de sesión".into()),
    }
    let keyboard = environment(&home, &runtime);
    unsafe { libc::umask(0o077) };
    let state = home.join(".local/state/cairn");
    let _ = fs::create_dir_all(&state);
    user_dirs(&home);
    // El socket se puede elegir con --socket; el último valor es el que usa el compositor.
    let socket = args.windows(2).filter(|w| w[0] == "--socket").map(|w| w[1].clone()).last().unwrap_or_else(|| "cairn-0".into());
    let mut helpers = Helpers::default();
    // Bus de sesión para las aplicaciones (portales, avisos…); los servicios que
    // arranca (portales) abren ventanas en esta sesión.
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() && Path::new("/usr/bin/dbus-daemon").exists() {
        let address = format!("unix:path={}/bus", runtime.display());
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &address) };
        helpers.start("/usr/bin/dbus-daemon", &["--session", "--nofork", "--nopidfile", &format!("--address={address}")], &state, Some(&socket));
    }
    // Sonido y vídeo compartido: PipeWire, quien decide las conexiones (WirePlumber)
    // y el servicio compatible con PulseAudio que usan muchas apps.
    let pipewire = runtime.join("pipewire-0");
    if Path::new("/usr/bin/pipewire").exists() && !pipewire.exists() {
        helpers.start("/usr/bin/pipewire", &[], &state, None);
        let end = Instant::now() + Duration::from_secs(5);
        while !pipewire.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
        }
        helpers.start("/usr/bin/wireplumber", &[], &state, None);
        helpers.start("/usr/bin/pipewire-pulse", &[], &state, None);
    }
    let mut compositor = command("/usr/bin/cairn-compositor")
        .args(["--backend", "drm", "--socket", &socket, "--xkb-layout", &keyboard, "--frame-log"])
        .arg(state.join("frames.jsonl"))
        .args(args)
        .spawn()
        .map_err(|e| format!("cairn-compositor: {e}"))?;
    let pid = compositor.id() as i32;
    on_termination(pid);
    // En el medio de instalación el asistente ocupa toda la pantalla, sin escritorio detrás.
    let installer = Path::new(INSTALLER).exists();
    let with_shell = match std::env::var("CAIRN_SHELL").ok().filter(|v| !v.is_empty()) {
        Some(v) => v != "0",
        None => !installer,
    };
    let shell = Arc::new(Shell { pid: AtomicI32::new(0), running: AtomicBool::new(true) });
    let mut supervisors = Vec::new();
    let marker = runtime.join("cairn-shell-supervisor");
    let socket_path = runtime.join(&socket);
    if with_shell && Path::new("/usr/bin/cairn-shell").exists() {
        wait_socket(&socket_path, pid);
        supervisors.push(shell.supervise(pid, socket.clone(), state.clone()));
        // Quien busque el vigilante del shell (el canal de desarrollo) lo encuentra aquí.
        let _ = fs::write(&marker, format!("{}\n", std::process::id()));
    }
    control(runtime.join("cairn-session.sock"), shell.clone());
    let installed = runtime.join("cairn-installed");
    if installer && std::env::var("CAIRN_ONBOARDING").map_or(true, |v| v != "0") {
        wait_socket(&socket_path, pid);
        let try_mark = runtime.join("cairn-try");
        let _ = fs::remove_file(&try_mark);
        let (shell, socket, state) = (shell.clone(), socket.clone(), state.clone());
        supervisors.push(std::thread::spawn(move || {
            // Al cerrar el asistente termina la sesión: sin escritorio detrás quedaría la
            // pantalla en negro. Si CairnOS quedó instalado, el equipo se reinicia para
            // arrancar desde el disco (si `cairn-power` no responde, la sesión sale con 0
            // y el equipo se apaga); si no, el inicio de sesión vuelve a abrir el asistente.
            // «Probar sin instalar» deja la marca cairn-try: se abre el escritorio y el
            // asistente vuelve desde el menú del fondo («Instalar CairnOS»).
            let finished = command("/usr/bin/cairn-onboarding")
                .env("WAYLAND_DISPLAY", &socket)
                .stderr(log(&state.join("onboarding.log")))
                .status()
                .is_ok_and(|s| s.success());
            if finished {
                let _ = File::create(&installed);
                if request_reboot() {
                    // El init cierra los servicios y reinicia; si tardara, se apaga.
                    std::thread::sleep(Duration::from_secs(30));
                }
            } else if try_mark.exists() && Path::new("/usr/bin/cairn-shell").exists() {
                let _ = fs::remove_file(&try_mark);
                let _ = shell.supervise(pid, socket, state).join();
                return;
            }
            signal(pid, libc::SIGTERM);
        }));
    }
    let mut status = status_code(compositor.wait());
    shell.stop();
    let _ = fs::remove_file(&marker);
    let _ = fs::remove_file(runtime.join("cairn-session.sock"));
    let installed = runtime.join("cairn-installed");
    if installer && installed.exists() {
        let _ = fs::remove_file(&installed);
        status = 0;
    }
    let services: Vec<i32> = helpers.0.iter().map(|c| c.id() as i32).collect();
    leftovers::close(&services);
    drop(helpers);
    Ok(status)
}
