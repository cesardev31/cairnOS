//! `cairn-wifi`: busca redes, se conecta y las recuerda.
//!
//! Servicio de root con permisos de red. Arranca `wpa_supplicant` solo si hay
//! adaptador y el Wi-Fi está encendido, y es el único que habla con él: su socket
//! de control permite mucho más que elegir una red, así que no sale de una carpeta
//! de root. Las contraseñas se guardan en `/var/lib/cairn/wifi`, también de root;
//! ninguna respuesta ni registro las enseña. De las direcciones se ocupa `dhcpcd`.
//!
//! `cairn-wifi PETICIÓN` la envía al servicio y enseña la respuesta:
//! `cairn-wifi list`, `cairn-wifi connect "Mi red"`, `cairn-wifi off`…
mod supplicant;

use cairn_wifi::{Failure, Link, Report, SOCKET, Security, hex, name, unhex};
use std::fs;
use std::io::{BufRead, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use supplicant::Supplicant;

const RUN: &str = "/run/cairn-wifi";
const STATE: &str = "/var/lib/cairn/wifi";
/// Cabecera de la configuración; `wpa_supplicant` la conserva al guardar redes.
const CONFIG: &str = "ctrl_interface=/run/cairn-wifi/control\nupdate_config=1\nsae_pwe=2\n";
/// Cuánto se espera a que una red recién elegida conteste.
const ATTEMPT: Duration = Duration::from_secs(25);
const FIRST_PERSON_UID: u32 = 1000;

/// Primer adaptador Wi-Fi: con radio detrás y de tipo Ethernet (los de escucha no lo son).
fn adapter(sys: &Path) -> Option<String> {
    let mut found: Vec<String> = fs::read_dir(sys.join("class/net")).ok()?.flatten()
        .filter(|e| e.path().join("phy80211").exists())
        .filter(|e| fs::read_to_string(e.path().join("type")).is_ok_and(|t| t.trim() == "1"))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    found.sort();
    found.into_iter().next()
}

/// `true` si el interruptor del propio equipo tiene apagada la radio.
fn blocked(sys: &Path) -> bool {
    let read = |p: PathBuf| fs::read_to_string(p).unwrap_or_default().trim().to_owned();
    fs::read_dir(sys.join("class/rfkill")).into_iter().flatten().flatten()
        .any(|e| read(e.path().join("type")) == "wlan" && read(e.path().join("hard")) == "1")
}

/// Enciende o apaga todas las radios Wi-Fi (`struct rfkill_event`: cambiar todas las de tipo 1).
fn radio(on: bool) -> std::io::Result<()> {
    fs::OpenOptions::new().write(true).open("/dev/rfkill")?.write_all(&[0, 0, 0, 0, 1, 3, u8::from(!on), 0])
}

/// Socket que avisa cuando aparece, cambia o se va una interfaz de red.
fn link_watch() -> std::io::Result<OwnedFd> {
    let flags = libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
    let fd = unsafe { libc::socket(libc::AF_NETLINK, flags, libc::NETLINK_ROUTE) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut address: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    address.nl_family = libc::AF_NETLINK as u16;
    address.nl_groups = libc::RTMGRP_LINK as u32;
    let size = size_of::<libc::sockaddr_nl>() as libc::socklen_t;
    if unsafe { libc::bind(fd.as_raw_fd(), (&raw const address).cast(), size) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(fd)
}

fn drain(fd: RawFd) {
    let mut buffer = [0u8; 4096];
    while unsafe { libc::recv(fd, buffer.as_mut_ptr().cast(), buffer.len(), libc::MSG_DONTWAIT) } > 0 {}
}

/// Conexión pedida por una persona y aún sin resolver.
struct Attempt {
    id: u32,
    ssid: Vec<u8>,
    /// Red recién creada: si falla se borra; si funciona sustituye a la guardada.
    new: bool,
    since: Instant,
}

struct Running {
    child: Child,
    interface: String,
    talk: Option<Supplicant>,
    since: Instant,
}

impl Drop for Running {
    fn drop(&mut self) {
        // Con SIGTERM se despide de la red y suelta la interfaz.
        unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
        for _ in 0..20 {
            if matches!(self.child.try_wait(), Ok(Some(_)) | Err(_)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct Service {
    enabled: bool,
    adapter: Option<String>,
    running: Option<Running>,
    attempt: Option<Attempt>,
    failure: Option<(Failure, Vec<u8>)>,
    scanning: bool,
    /// No volver a arrancar `wpa_supplicant` antes de este momento.
    retry: Option<Instant>,
}

impl Service {
    fn config() -> PathBuf {
        Path::new(STATE).join("networks.conf")
    }

    /// Ajusta lo que corre a lo que hay: adaptador y encendido.
    fn settle(&mut self) {
        self.adapter = adapter(Path::new("/sys"));
        if let Some(r) = &mut self.running {
            let gone = self.adapter.as_deref() != Some(&r.interface);
            let exited = !matches!(r.child.try_wait(), Ok(None));
            if gone || exited || !self.enabled {
                if exited && !gone {
                    eprintln!("cairn-wifi: wpa_supplicant terminó");
                    self.retry = Some(Instant::now() + Duration::from_secs(5));
                }
                self.running = None;
                self.attempt = None;
                self.scanning = false;
            }
        }
        if self.running.is_none() && self.enabled && self.retry.is_none_or(|t| t <= Instant::now())
            && let Some(interface) = self.adapter.clone()
        {
            self.retry = None;
            match Self::start(&interface) {
                Ok(child) => {
                    eprintln!("cairn-wifi: en marcha en {interface}");
                    self.running = Some(Running { child, interface, talk: None, since: Instant::now() });
                }
                Err(e) => {
                    eprintln!("cairn-wifi: wpa_supplicant: {e}");
                    self.retry = Some(Instant::now() + Duration::from_secs(30));
                }
            }
        }
        if let Some(r) = self.running.as_mut().filter(|r| r.talk.is_none()) {
            let server = Path::new(RUN).join("control").join(&r.interface);
            match Supplicant::connect(Path::new(RUN), &server) {
                Ok(talk) => r.talk = Some(talk),
                // Tarda un instante en abrir su socket; más de eso es un fallo.
                Err(e) if r.since.elapsed() > Duration::from_secs(10) => {
                    eprintln!("cairn-wifi: {}: {e}", server.display());
                    self.running = None;
                    self.retry = Some(Instant::now() + Duration::from_secs(5));
                }
                Err(_) => {}
            }
        }
    }

    fn start(interface: &str) -> std::io::Result<Child> {
        let config = Self::config();
        if !config.exists() {
            fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&config)?.write_all(CONFIG.as_bytes())?;
        }
        let _ = fs::remove_dir_all(Path::new(RUN).join("control"));
        let mut command = Command::new("/usr/bin/wpa_supplicant");
        command.args(["-q", "-D", "nl80211", "-i", interface, "-c"]).arg(config).stdin(Stdio::null());
        // Si este servicio cae, no queda uno suelto ocupando la interfaz.
        unsafe { command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        }) };
        command.spawn()
    }

    fn talk(&self) -> Result<&Supplicant, String> {
        self.running.as_ref().and_then(|r| r.talk.as_ref()).ok_or_else(|| match (&self.adapter, self.enabled) {
            (None, _) => "este equipo no tiene adaptador Wi-Fi".into(),
            (_, false) => "el Wi-Fi está apagado".into(),
            _ => "el Wi-Fi se está iniciando".into(),
        })
    }

    /// Avisos de `wpa_supplicant`: deciden cómo acaba una conexión.
    fn event(&mut self, text: &str) {
        let field = |key: &str| text.split(' ').find_map(|w| w.strip_prefix(key)).map(str::to_owned);
        if text.starts_with("CTRL-EVENT-SCAN-STARTED") {
            self.scanning = true;
        } else if text.starts_with("CTRL-EVENT-SCAN-RESULTS") || text.starts_with("CTRL-EVENT-SCAN-FAILED") {
            self.scanning = false;
        } else if text.starts_with("CTRL-EVENT-CONNECTED") {
            self.failure = None;
            self.finish(None);
        } else if text.starts_with("CTRL-EVENT-SSID-TEMP-DISABLED") {
            let Some(id) = field("id=").and_then(|v| v.parse::<u32>().ok()) else { return };
            let wrong_key = field("reason=").is_some_and(|r| r == "WRONG_KEY");
            let Ok(talk) = self.talk() else { return };
            let ssid = talk.saved().into_iter().find(|n| n.0 == id).map(|n| n.1).unwrap_or_default();
            let secure = talk.visible().iter().any(|v| v.0 == ssid && supplicant::security(&v.2) == Security::Password);
            match &self.attempt {
                // Con WPA3 una contraseña equivocada no se distingue de otro rechazo.
                Some(a) if a.id == id => self.finish(Some(if wrong_key || secure { Failure::Password } else { Failure::Unreachable })),
                // La clave de una red guardada dejó de servir.
                None if wrong_key => self.failure = Some((Failure::Password, ssid)),
                _ => {}
            }
        }
    }

    /// Cierra el intento en curso: guarda la red si funcionó y la olvida si no.
    fn finish(&mut self, failure: Option<Failure>) {
        let Some(attempt) = self.attempt.take() else { return };
        let Ok(talk) = self.talk() else { return };
        let mut remove: Vec<u32> = Vec::new();
        if failure.is_none() {
            if attempt.new {
                remove.extend(talk.saved().into_iter().filter(|n| n.1 == attempt.ssid && n.0 != attempt.id).map(|n| n.0));
            }
        } else if attempt.new {
            remove.push(attempt.id);
        }
        for id in remove {
            let _ = talk.order(&format!("REMOVE_NETWORK {id}"));
        }
        // Elegir una red aparta las demás; vuelven a contar para cuando esta falte.
        let _ = talk.order("ENABLE_NETWORK all");
        if let Err(e) = talk.order("SAVE_CONFIG") {
            eprintln!("cairn-wifi: guardar las redes: {e}");
        }
        eprintln!("cairn-wifi: «{}»: {}", name(&attempt.ssid), match failure {
            None => "conectada",
            Some(Failure::Password) => "contraseña rechazada",
            Some(Failure::Unreachable) => "sin respuesta",
        });
        self.failure = failure.map(|f| (f, attempt.ssid));
    }

    fn connect(&mut self, ssid: &[u8], password: Option<&str>) -> Result<(), String> {
        if ssid.is_empty() || ssid.len() > 32 {
            return Err("nombre de red no válido".into());
        }
        // Un intento a medias deja su sitio al nuevo.
        if let Some(old) = self.attempt.take().filter(|a| a.new) {
            let _ = self.talk()?.order(&format!("REMOVE_NETWORK {}", old.id));
        }
        self.failure = None;
        let talk = self.talk()?;
        let saved = talk.saved().into_iter().find(|n| n.1 == ssid).map(|n| n.0);
        let (id, new) = match (saved, password) {
            (Some(id), None) => (id, false),
            _ => {
                let best = talk.visible().into_iter().filter(|v| v.0 == ssid).max_by_key(|v| v.1);
                let settings = supplicant::settings(ssid, password, best.as_ref().map_or("", |v| &v.2))?;
                let id: u32 = talk.ask("ADD_NETWORK")?.parse().map_err(|_| "no se pudo añadir la red".to_owned())?;
                for setting in settings {
                    if let Err(e) = talk.order(&format!("SET_NETWORK {id} {setting}")) {
                        let _ = talk.order(&format!("REMOVE_NETWORK {id}"));
                        return Err(e);
                    }
                }
                (id, true)
            }
        };
        talk.order(&format!("SELECT_NETWORK {id}"))?;
        self.attempt = Some(Attempt { id, ssid: ssid.to_vec(), new, since: Instant::now() });
        Ok(())
    }

    fn forget(&mut self, ssid: &[u8]) -> Result<(), String> {
        if self.attempt.as_ref().is_some_and(|a| a.ssid == ssid) {
            self.attempt = None;
        }
        if self.failure.as_ref().is_some_and(|f| f.1 == ssid) {
            self.failure = None;
        }
        let talk = self.talk()?;
        let known: Vec<u32> = talk.saved().into_iter().filter(|n| n.1 == ssid).map(|n| n.0).collect();
        if known.is_empty() {
            return Err("esa red no está guardada".into());
        }
        for id in known {
            talk.order(&format!("REMOVE_NETWORK {id}"))?;
        }
        let _ = talk.order("ENABLE_NETWORK all");
        talk.order("SAVE_CONFIG")
    }

    fn set_enabled(&mut self, on: bool) -> Result<(), String> {
        let mark = Path::new(STATE).join("off");
        if on {
            let _ = fs::remove_file(&mark);
        } else {
            fs::write(&mark, "").map_err(|e| e.to_string())?;
        }
        self.enabled = on;
        self.failure = None;
        self.retry = None;
        self.settle();
        // Sin adaptador no hay radio que cambiar.
        if let Err(e) = radio(on)
            && self.adapter.is_some()
        {
            eprintln!("cairn-wifi: /dev/rfkill: {e}");
        }
        Ok(())
    }

    fn report(&self, networks: bool) -> Report {
        let mut r = Report {
            adapter: self.adapter.is_some(),
            enabled: self.enabled,
            blocked: blocked(Path::new("/sys")),
            scanning: self.scanning,
            failure: self.failure.clone(),
            ..Report::default()
        };
        let Ok(talk) = self.talk() else { return r };
        let status = talk.ask("STATUS").unwrap_or_default();
        let value = |key: &str| status.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).unwrap_or("");
        r.ssid = supplicant::unescape(value("ssid"));
        r.link = match value("wpa_state") {
            "COMPLETED" => Link::Connected,
            "AUTHENTICATING" | "ASSOCIATING" | "ASSOCIATED" | "4WAY_HANDSHAKE" | "GROUP_HANDSHAKE" => Link::Connecting,
            _ => Link::Idle,
        };
        if let Some(a) = &self.attempt {
            r.link = Link::Connecting;
            r.ssid = a.ssid.clone();
        } else if r.link == Link::Connected {
            let signal = talk.ask("SIGNAL_POLL").unwrap_or_default();
            r.signal = signal.lines().find_map(|l| l.strip_prefix("RSSI=")?.parse().ok()).map_or(0, supplicant::percent);
        }
        if networks {
            let active: &[u8] = if r.link == Link::Connected { &r.ssid } else { &[] };
            r.networks = supplicant::networks(&talk.visible(), &talk.saved(), active);
        }
        r
    }

    fn handle(&mut self, request: &str) -> String {
        let words: Vec<&str> = request.split(' ').collect();
        let result = match words[..] {
            ["state"] => return self.report(false).render() + "ok\n",
            ["list"] => return self.report(true).render() + "ok\n",
            ["on"] => self.set_enabled(true),
            ["off"] => self.set_enabled(false),
            // Ocupado buscando también vale: habrá resultados.
            ["scan"] => self.talk().and_then(|t| t.ask("SCAN")).map(drop),
            ["disconnect"] => {
                self.attempt = None;
                self.talk().and_then(|t| t.order("DISCONNECT"))
            }
            ["connect", ssid] => unhex(ssid).ok_or_else(|| "nombre de red no válido".into()).and_then(|s| self.connect(&s, None)),
            ["connect", ssid, password] => match (unhex(ssid), unhex(password).and_then(|p| String::from_utf8(p).ok())) {
                (Some(s), Some(p)) => self.connect(&s, Some(&p)),
                _ => Err("petición no válida".into()),
            },
            ["forget", ssid] => unhex(ssid).ok_or_else(|| "nombre de red no válido".into()).and_then(|s| self.forget(&s)),
            _ => Err("petición desconocida".into()),
        };
        match result {
            Ok(()) => "ok\n".into(),
            Err(e) => format!("error {e}\n"),
        }
    }

    /// Milisegundos hasta que haga falta mirar algo sin que nadie avise.
    fn wait(&self) -> i32 {
        let until = |at: Instant| at.saturating_duration_since(Instant::now()).as_millis().min(60_000) as i32 + 10;
        let starting = self.running.as_ref().is_some_and(|r| r.talk.is_none());
        [
            starting.then_some(100),
            self.retry.filter(|_| self.enabled && self.adapter.is_some()).map(until),
            self.attempt.as_ref().map(|a| until(a.since + ATTEMPT)),
        ].into_iter().flatten().min().unwrap_or(-1)
    }
}

fn allowed(uid: u32) -> bool {
    uid == 0 || (FIRST_PERSON_UID..65534).contains(&uid)
}

fn peer(stream: &UnixStream) -> Option<u32> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    let ok = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast(), &mut size)
    };
    (ok == 0).then_some(cred.uid)
}

/// Una línea corta; quien tarda o envía de más se queda sin respuesta.
fn line(stream: &mut UnixStream) -> Option<String> {
    let limit = Some(Duration::from_millis(500));
    stream.set_read_timeout(limit).ok()?;
    stream.set_write_timeout(limit).ok()?;
    let mut data = Vec::new();
    let mut buffer = [0u8; 256];
    while data.len() < 1024 {
        let n = stream.read(&mut buffer).ok()?;
        data.extend_from_slice(&buffer[..n]);
        if let Some(end) = data.iter().position(|b| *b == b'\n') {
            return String::from_utf8(data[..end].to_vec()).ok();
        }
        if n == 0 {
            break;
        }
    }
    None
}

extern "C" fn child_ended(_: libc::c_int) {}

fn serve() -> std::io::Result<()> {
    unsafe {
        libc::umask(0o077);
        // Solo para que la espera se interrumpa si `wpa_supplicant` termina.
        libc::signal(libc::SIGCHLD, child_ended as *const () as libc::sighandler_t);
    }
    fs::DirBuilder::new().recursive(true).mode(0o700).create(STATE)?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(RUN)?;
    let links = link_watch()?;
    let _ = fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET)?;
    // Cualquiera conecta; quién puede pedir lo decide `allowed`.
    fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o666))?;
    let mut service = Service { enabled: !Path::new(STATE).join("off").exists(), ..Service::default() };
    let _ = radio(service.enabled);
    loop {
        service.settle();
        if service.attempt.as_ref().is_some_and(|a| a.since.elapsed() >= ATTEMPT) {
            service.finish(Some(Failure::Unreachable));
        }
        let events = service.running.as_ref().and_then(|r| r.talk.as_ref()).map_or(-1, |t| t.events.as_raw_fd());
        let mut fds = [listener.as_raw_fd(), links.as_raw_fd(), events]
            .map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, service.wait()) } < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if fds[1].revents != 0 {
            drain(links.as_raw_fd());
        }
        if fds[2].revents != 0 {
            while let Some(text) = service.talk().ok().and_then(Supplicant::event) {
                service.event(&text);
            }
            // El socket del otro lado se cerró: `settle` verá que terminó.
            if fds[2].revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if fds[0].revents != 0
            && let Ok((mut stream, _)) = listener.accept()
            && peer(&stream).is_some_and(allowed)
            && let Some(request) = line(&mut stream)
        {
            let _ = stream.write_all(service.handle(&request).as_bytes());
        }
    }
}

// ── Órdenes desde la terminal ────────────────────────────────────────────────

fn show(report: &Report) {
    let state = match (report.adapter, report.enabled, report.link) {
        (false, ..) => "Este equipo no tiene adaptador Wi-Fi".into(),
        _ if report.blocked => "Apagado con el interruptor del equipo".into(),
        (_, false, _) => "Wi-Fi apagado".into(),
        (.., Link::Connected) => format!("Conectado a «{}» ({} %)", name(&report.ssid), report.signal),
        (.., Link::Connecting) => format!("Conectando con «{}»…", name(&report.ssid)),
        (.., Link::Idle) => "Sin conexión".into(),
    };
    println!("{state}");
    if let Some((failure, ssid)) = &report.failure {
        println!("«{}»: {}", name(ssid), match failure {
            Failure::Password => "la contraseña no es correcta",
            Failure::Unreachable => "no respondió",
        });
    }
    for n in &report.networks {
        let security = match n.security {
            Security::Open => "abierta",
            Security::Password => "con contraseña",
            Security::Unsupported => "no admitida",
        };
        println!("{} {:>3} %  {}  ({security}{})", if n.active { '*' } else { ' ' }, n.signal, n.name(), if n.saved { ", guardada" } else { "" });
    }
}

/// Pide la contraseña sin enseñarla; si llega por una tubería, la lee de ahí.
fn password(ssid: &str) -> Option<String> {
    let mut old: libc::termios = unsafe { std::mem::zeroed() };
    let terminal = unsafe { libc::tcgetattr(0, &mut old) } == 0;
    if terminal {
        eprint!("Contraseña de «{ssid}»: ");
        let mut quiet = old;
        quiet.c_lflag &= !libc::ECHO;
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &quiet) };
    }
    let mut text = String::new();
    let read = std::io::stdin().lock().read_line(&mut text);
    if terminal {
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &old) };
        eprintln!();
    }
    read.ok().map(|_| text.trim_end_matches(['\n', '\r']).to_owned()).filter(|t| !t.is_empty())
}

fn client(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["state"] => cairn_wifi::state().map(|r| show(&r)),
        ["list"] => {
            cairn_wifi::ask("scan")?;
            std::thread::sleep(Duration::from_secs(4));
            cairn_wifi::list().map(|r| show(&r))
        }
        ["on" | "off" | "scan" | "disconnect"] => cairn_wifi::ask(args[0]).map(drop),
        ["forget", ssid] => cairn_wifi::forget(ssid.as_bytes()),
        ["connect", ssid] => {
            let known = cairn_wifi::list()?.networks.into_iter().find(|n| n.ssid == ssid.as_bytes());
            let ask = known.is_none_or(|n| n.security == Security::Password && !n.saved);
            let password = if ask { password(ssid) } else { None };
            cairn_wifi::connect(ssid.as_bytes(), password.as_deref())?;
            loop {
                std::thread::sleep(Duration::from_millis(300));
                let report = cairn_wifi::state()?;
                if report.link != Link::Connecting {
                    show(&report);
                    return if report.link == Link::Connected && report.failure.is_none() { Ok(()) } else { Err("no se pudo conectar".into()) };
                }
            }
        }
        _ => Err("uso: cairn-wifi state | list | on | off | scan | disconnect | connect NOMBRE | forget NOMBRE".into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = if args.is_empty() { serve().map_err(|e| e.to_string()) } else { client(&args) };
    if let Err(e) = result {
        eprintln!("cairn-wifi: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sys(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("cairn-wifi-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (path, value) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, value).unwrap();
        }
        root
    }

    #[test]
    fn finds_the_radio_and_not_the_cable_or_the_monitor() {
        let root = sys("radio", &[
            ("class/net/enp2s0/type", "1\n"),
            ("class/net/hwsim0/type", "803\n"), ("class/net/hwsim0/phy80211/name", "phy0"),
            ("class/net/wlp0s20f3/type", "1\n"), ("class/net/wlp0s20f3/phy80211/name", "phy0"),
            ("class/rfkill/rfkill0/type", "bluetooth"), ("class/rfkill/rfkill0/hard", "1"),
            ("class/rfkill/rfkill1/type", "wlan"), ("class/rfkill/rfkill1/hard", "0"),
        ]);
        assert_eq!(adapter(&root).as_deref(), Some("wlp0s20f3"));
        assert!(!blocked(&root));
        fs::write(root.join("class/rfkill/rfkill1/hard"), "1").unwrap();
        assert!(blocked(&root));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn without_a_radio_every_request_gets_an_answer() {
        let mut s = Service { enabled: true, ..Service::default() };
        assert!(s.handle("state").starts_with("adapter=0\nenabled=1\n") && s.handle("state").ends_with("\nok\n"));
        for request in ["scan", "disconnect", "connect 43617361", "connect 43617361 636c617665", "forget 43617361"] {
            assert!(s.handle(request).starts_with("error este equipo no tiene"), "{request}");
        }
        for request in ["", "connect", "connect zz", "connect 43 zz", "connect 43 ff", "SET ctrl x", "forget 4"] {
            assert!(s.handle(request).starts_with("error"), "{request}");
        }
        assert_eq!(s.wait(), -1, "en reposo no despierta al procesador");
    }

    #[test]
    fn only_people_and_root_may_ask() {
        assert!(allowed(0) && allowed(1000));
        assert!(!allowed(33) && !allowed(960) && !allowed(65534));
        assert_eq!(hex(b"a"), "61");
    }
}
