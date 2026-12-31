//! Gestor de servicios opcionales: los arranca cuando un administrador instala el
//! programa que los trae, los vigila y los relanza, y los para si se quita. Al
//! arrancar monta también los discos adicionales (`disks`).
//!
//! - `cairn-services`: el gestor (lo lanza `cairn-init` como root).
//! - `cairn-services --reload`: vuelve a mirar qué está instalado (lo pide `cairn`).
//! - `cairn-services --status`: estado de cada servicio.
mod catalog;
mod disks;

use catalog::{KINDS, Kind};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const SOCKET: &str = "/run/cairn-services.sock";
const CGROUPS: &str = "/sys/fs/cgroup";
const LOGS: &str = "/var/log/cairn";
/// Paquetes que instaló `cairn` desde contenido firmado.
const RECORDS: &str = "/nix/cairn";
const PROFILE: &str = ".local/state/cairn/programs/current/manifest";
/// Fallos seguidos, cada uno antes de un minuto en marcha, tras los que se deja de
/// relanzar hasta el próximo cambio de programas.
const ATTEMPTS: u32 = 6;

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

struct Service {
    kind: &'static Kind,
    /// Paquete del almacén con el que corre (o tiene que correr).
    target: Option<PathBuf>,
    child: Option<Child>,
    started: Instant,
    failures: u32,
    retry: Option<Instant>,
}

impl Service {
    fn state(&self) -> &'static str {
        match (&self.target, &self.child) {
            (None, _) => "apagado",
            (Some(_), Some(_)) => "en-marcha",
            (Some(_), None) if self.retry.is_some() => "reintentando",
            (Some(_), None) => "fallo",
        }
    }

    fn start(&mut self, wait: bool) {
        let Some(target) = self.target.clone() else { return };
        for path in self.kind.stale {
            let _ = fs::remove_file(path);
        }
        let log = match open_log(self.kind.name) {
            Ok(log) => log,
            Err(e) => {
                println!("cairn-services: {}: registro: {e}", self.kind.name);
                return;
            }
        };
        // Grupo de control propio: se ve su consumo, se le pueden poner límites
        // (Docker comprueba los de memoria e intercambio en el suyo) y al pararlo
        // no queda ningún proceso suyo suelto.
        let procs = cgroup(self.kind.name)
            .and_then(|dir| std::ffi::CString::new(dir.join("cgroup.procs").into_os_string().into_encoded_bytes()).ok());
        let mut command = Command::new(target.join(self.kind.binary));
        command
            .args(self.kind.args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", "/root")
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(log.try_clone().map(Stdio::from).unwrap_or(Stdio::null()))
            .stderr(log);
        unsafe {
            command.pre_exec(move || {
                libc::setsid();
                if let Some(procs) = &procs {
                    let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
                    if fd >= 0 {
                        libc::write(fd, b"0".as_ptr().cast(), 1);
                        libc::close(fd);
                    }
                }
                Ok(())
            });
        }
        match command.spawn() {
            Ok(child) => {
                println!("CAIRN_SERVICE_STARTED {} {}", self.kind.name, target.display());
                self.child = Some(child);
                self.started = Instant::now();
                self.retry = None;
            }
            Err(e) => {
                println!("cairn-services: {}: {e}", self.kind.name);
                self.failed();
                return;
            }
        }
        // Quien acaba de instalarlo quiere usarlo ya: se responde cuando atiende.
        if wait {
            let limit = Instant::now() + Duration::from_secs(30);
            while Instant::now() < limit && !Path::new(self.kind.ready).exists() && self.alive() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    /// Sigue vivo; si terminó, lo anota y programa el siguiente intento.
    fn alive(&mut self) -> bool {
        let Some(child) = &mut self.child else { return false };
        match child.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => {
                println!("CAIRN_SERVICE_EXIT {} {status}", self.kind.name);
                self.child = None;
                if self.started.elapsed() >= Duration::from_secs(60) {
                    self.failures = 0;
                }
                self.failed();
                false
            }
            Err(_) => true,
        }
    }

    fn failed(&mut self) {
        self.failures += 1;
        self.retry = (self.failures < ATTEMPTS)
            .then(|| Instant::now() + Duration::from_secs((1u64 << self.failures).min(60)));
        if self.retry.is_none() {
            println!("CAIRN_SERVICE_DISABLED {}", self.kind.name);
        }
    }

    fn stop(&mut self) {
        self.retry = None;
        let Some(mut child) = self.child.take() else { return };
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        // dockerd para sus contenedores antes de salir: se le da tiempo.
        let limit = Instant::now() + Duration::from_secs(20);
        while Instant::now() < limit && matches!(child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let clean = !matches!(child.try_wait(), Ok(None));
        // Lo que quede del servicio (containerd y los suyos) termina con él.
        kill_cgroup(self.kind.name);
        let _ = child.kill();
        let _ = child.wait();
        println!("CAIRN_SERVICE_{} {}", if clean { "STOPPED" } else { "KILLED" }, self.kind.name);
    }
}

/// `/sys/fs/cgroup/cairn-<nombre>`, con los controladores del sistema disponibles
/// para él. Sin cgroups el servicio arranca igual, sin grupo propio.
fn cgroup(name: &str) -> Option<PathBuf> {
    let root = Path::new(CGROUPS);
    let available = fs::read_to_string(root.join("cgroup.controllers")).ok()?;
    for controller in available.split_whitespace() {
        let _ = fs::write(root.join("cgroup.subtree_control"), format!("+{controller}"));
    }
    let dir = root.join(format!("cairn-{name}"));
    match fs::create_dir(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => None,
        _ => {
            // Restos de una ejecución anterior que no terminó bien.
            kill_cgroup(name);
            Some(dir)
        }
    }
}

fn kill_cgroup(name: &str) {
    let dir = Path::new(CGROUPS).join(format!("cairn-{name}"));
    if fs::read_to_string(dir.join("cgroup.procs")).is_ok_and(|p| !p.trim().is_empty()) {
        let _ = fs::write(dir.join("cgroup.kill"), "1");
        let limit = Instant::now() + Duration::from_secs(5);
        while Instant::now() < limit
            && fs::read_to_string(dir.join("cgroup.procs")).is_ok_and(|p| !p.trim().is_empty())
        {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Registro propio de cada servicio, solo para root, sin crecer sin fin.
fn open_log(name: &str) -> std::io::Result<File> {
    match fs::DirBuilder::new().mode(0o750).create(LOGS) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let path = Path::new(LOGS).join(format!("{name}.log"));
    let file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o640)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)?;
    if file.metadata()?.len() > 8 << 20 {
        file.set_len(0)?;
    }
    Ok(file)
}

/// Lee un archivo de una cuenta sin quedarse en una tubería ni leer de más.
fn read_small(path: &Path) -> Option<String> {
    let file = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(1 << 20).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Paquete con el que tiene que correr `kind`, si algún administrador lo instaló.
fn wanted(kind: &Kind) -> Option<PathBuf> {
    let group = fs::read_to_string("/etc/group").ok()?;
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    catalog::admins(&group, &passwd)
        .iter()
        .filter_map(|home| read_small(&Path::new(home).join(PROFILE)))
        .flat_map(|manifest| catalog::paths(&manifest, kind.name))
        .map(PathBuf::from)
        .find(|path| trusted(path) && path.join(kind.binary).is_file())
}

/// Del almacén, de root, sin escritura para otros y registrado por `cairn`.
fn trusted(path: &Path) -> bool {
    let recorded = path.file_name().is_some_and(|n| Path::new(RECORDS).join(n).is_file());
    recorded
        && fs::symlink_metadata(path)
            .is_ok_and(|m| m.is_dir() && m.uid() == 0 && m.mode() & 0o022 == 0)
}

/// Pone cada servicio de acuerdo con lo instalado.
fn reconcile(services: &mut [Service], wait: bool) {
    for service in services {
        let target = wanted(service.kind);
        if target != service.target {
            service.stop();
            service.target = target;
            service.failures = 0;
            service.start(wait);
        } else if service.target.is_some() && service.child.is_none() {
            // Un cambio de programas es también la ocasión de volver a intentarlo.
            service.failures = 0;
            service.start(wait);
        }
    }
}

fn report(services: &[Service]) -> String {
    services.iter().map(|s| format!("{} {}\n", s.kind.name, s.state())).collect()
}

fn answer(mut stream: UnixStream, services: &mut [Service]) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut line = String::new();
    if BufReader::new(&stream).take(64).read_line(&mut line).is_err() {
        return;
    }
    match line.trim() {
        "reload" => reconcile(services, true),
        "status" => {}
        _ => return,
    }
    let _ = stream.write_all(report(services).as_bytes());
}

fn serve() -> Result<(), String> {
    if unsafe { libc::geteuid() } != 0 {
        return Err("el gestor de servicios corre como root".into());
    }
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        libc::umask(0o022);
    }
    let _ = fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET).map_err(|e| format!("{SOCKET}: {e}"))?;
    // Cualquiera puede pedir que se vuelva a mirar: lo que arranca lo decide lo
    // instalado por los administradores, no quien lo pide.
    fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o666)).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let mut services: Vec<Service> = KINDS
        .iter()
        .map(|kind| Service { kind, target: None, child: None, started: Instant::now(), failures: 0, retry: None })
        .collect();
    // Aparte: esperar a un disco que no está no retrasa los servicios.
    std::thread::spawn(disks::mount_all);
    reconcile(&mut services, false);
    println!("CAIRN_SERVICES_READY");
    while !STOP.load(Ordering::Relaxed) {
        let mut poll = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut poll, 1, 1000) };
        while let Ok((stream, _)) = listener.accept() {
            let _ = stream.set_nonblocking(false);
            answer(stream, &mut services);
        }
        for service in &mut services {
            if service.child.is_some() {
                service.alive();
            } else if service.retry.is_some_and(|at| Instant::now() >= at) {
                service.start(false);
            }
        }
    }
    // Antes que los servicios: el init solo espera unos segundos a que terminen.
    disks::unmount_all();
    for service in &mut services {
        service.stop();
    }
    let _ = fs::remove_file(SOCKET);
    Ok(())
}

/// Orden al gestor; devuelve su respuesta.
fn ask(order: &str) -> Result<String, String> {
    let mut stream = UnixStream::connect(SOCKET).map_err(|e| format!("el gestor de servicios no responde: {e}"))?;
    stream.write_all(format!("{order}\n").as_bytes()).map_err(|e| e.to_string())?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut reply = String::new();
    stream.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    Ok(reply)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None => serve(),
        Some("--reload") => ask("reload").map(|r| print!("{r}")),
        Some("--status") => ask("status").map(|r| print!("{r}")),
        Some(_) => Err("uso: cairn-services [--reload | --status]".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cairn-services: {e}");
            ExitCode::FAILURE
        }
    }
}
