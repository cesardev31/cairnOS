//! `cairn-power`: brillo, perfil de energía, suspensión, reinicio y apagado.
//!
//! Servicio de root sin capacidades: los archivos de `/sys` que cambia son de
//! root. Atiende en `/run/cairn-power.sock` una petición por conexión, de una
//! línea, y responde `ok` o `error MOTIVO`:
//!
//! - `state`: `profiles=`, `profile=`, `suspend=` (sí/no con 1/0).
//! - `brightness 1..100`, `profile saver|balanced|performance`, `suspend`.
//! - `poweroff`, `reboot`: el servicio termina con un código que el init conoce
//!   y es el init quien cierra los servicios y los discos.
//!
//! `cairn-power PETICIÓN` la envía al servicio y enseña la respuesta.
//!
//! Solo atiende a root, a la pantalla de inicio y a las cuentas de personas.
use std::fs;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SOCKET: &str = "/run/cairn-power.sock";
const SAVED: &str = "/var/lib/cairn/power-profile";
/// Los mismos valores están en `cairn-init/src/supervisor.rs`.
const EXIT_POWEROFF: i32 = 10;
const EXIT_REBOOT: i32 = 11;
/// Tarjetas cuyo controlador pierde la imagen al suspender: el equipo despierta
/// con la pantalla en negro, así que no se ofrece.
const LOSE_DISPLAY: [&str; 2] = ["virtio_gpu", "virtio-pci"];
const GREETER_UID: u32 = 960;
const FIRST_PERSON_UID: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Profile {
    Saver,
    Balanced,
    Performance,
}

impl Profile {
    const ALL: [Self; 3] = [Self::Saver, Self::Balanced, Self::Performance];
    fn id(self) -> &'static str {
        match self {
            Self::Saver => "saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }
    fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
    /// Nombres del firmware (`platform_profile_choices`), por preferencia.
    fn platform(self) -> &'static [&'static str] {
        match self {
            Self::Saver => &["low-power", "quiet", "cool"],
            Self::Balanced => &["balanced"],
            Self::Performance => &["performance", "balanced-performance"],
        }
    }
    /// Preferencia que reciben los procesadores que se regulan solos.
    fn energy(self) -> &'static [&'static str] {
        match self {
            Self::Saver => &["power", "balance_power"],
            Self::Balanced => &["balance_performance", "default"],
            Self::Performance => &["performance"],
        }
    }
    fn governor(self) -> &'static [&'static str] {
        match self {
            Self::Saver | Self::Balanced => &["schedutil", "ondemand", "powersave"],
            Self::Performance => &["performance"],
        }
    }
}

fn read(path: &Path) -> Option<String> {
    Some(fs::read_to_string(path).ok()?.trim().to_owned())
}

fn choose(wanted: &[&'static str], offered: &str) -> Option<&'static str> {
    wanted.iter().copied().find(|w| offered.split_whitespace().any(|o| o == *w))
}

/// Equipo visto desde `/sys`; en las pruebas, desde un directorio cualquiera.
struct Machine {
    sys: PathBuf,
}

impl Machine {
    fn policies(&self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(self.sys.join("devices/system/cpu/cpufreq"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("scaling_governor").exists())
            .collect();
        found.sort();
        found
    }

    fn platform(&self) -> Option<(PathBuf, String)> {
        let dir = self.sys.join("firmware/acpi");
        Some((dir.join("platform_profile"), read(&dir.join("platform_profile_choices"))?))
    }

    fn profiles(&self) -> Vec<Profile> {
        if !self.policies().is_empty() {
            return Profile::ALL.to_vec();
        }
        match self.platform() {
            Some((_, offered)) => {
                Profile::ALL.into_iter().filter(|p| choose(p.platform(), &offered).is_some()).collect()
            }
            None => Vec::new(),
        }
    }

    /// Aplica el perfil a todo lo que el equipo permita regular.
    fn apply(&self, profile: Profile) -> Result<(), String> {
        let mut applied = false;
        let mut failure = None;
        let mut set = |path: PathBuf, value: &str| match fs::write(&path, value) {
            Ok(()) => applied = true,
            Err(e) => failure = Some(format!("{}: {e}", path.display())),
        };
        if let Some((path, offered)) = self.platform()
            && let Some(value) = choose(profile.platform(), &offered)
        {
            set(path, value);
        }
        for policy in self.policies() {
            let energy = policy.join("energy_performance_preference");
            let offered = read(&policy.join("energy_performance_available_preferences"));
            if let Some(value) = offered.as_deref().and_then(|o| choose(profile.energy(), o)) {
                // Con el regulador «performance» el kernel no admite otra preferencia.
                if read(&policy.join("scaling_governor")).as_deref() == Some("performance") {
                    set(policy.join("scaling_governor"), "powersave");
                }
                set(energy, value);
                continue;
            }
            let governors = read(&policy.join("scaling_available_governors")).unwrap_or_default();
            if let Some(value) = choose(profile.governor(), &governors) {
                set(policy.join("scaling_governor"), value);
            }
            // Sin regulación propia, ahorrar es no pasar del 60 % de la frecuencia.
            if let Some(top) = read(&policy.join("cpuinfo_max_freq")).and_then(|v| v.parse::<u64>().ok()) {
                let limit = if profile == Profile::Saver { top * 6 / 10 } else { top };
                set(policy.join("scaling_max_freq"), &limit.to_string());
            }
        }
        match (applied, failure) {
            (true, _) => Ok(()),
            (false, Some(e)) => Err(e),
            (false, None) => Err("este equipo no permite elegir el perfil".into()),
        }
    }

    /// La pantalla integrada: se prefiere el control del propio equipo.
    fn backlight(&self) -> Option<PathBuf> {
        let rank = |path: &Path| match read(&path.join("type")).as_deref() {
            Some("firmware") => 0,
            Some("platform") => 1,
            _ => 2,
        };
        fs::read_dir(self.sys.join("class/backlight")).ok()?.flatten().map(|e| e.path()).min_by_key(|p| (rank(p), p.clone()))
    }

    fn brightness(&self, percent: u64) -> Result<(), String> {
        let panel = self.backlight().ok_or("esta pantalla no permite cambiar el brillo")?;
        let top: u64 = read(&panel.join("max_brightness")).and_then(|v| v.parse().ok()).ok_or("brillo máximo desconocido")?;
        // Nunca 0: en muchos paneles apaga la pantalla.
        let value = (top * percent.clamp(1, 100)).div_ceil(100).max(1);
        fs::write(panel.join("brightness"), value.to_string()).map_err(|e| e.to_string())
    }

    fn can_suspend(&self) -> bool {
        let offered = read(&self.sys.join("power/state")).is_some_and(|s| s.split_whitespace().any(|s| s == "mem"));
        offered && !self.loses_display()
    }

    fn loses_display(&self) -> bool {
        fs::read_dir(self.sys.join("class/drm")).into_iter().flatten().flatten().any(|card| {
            fs::read_link(card.path().join("device/driver"))
                .is_ok_and(|d| d.file_name().is_some_and(|n| LOSE_DISPLAY.iter().any(|l| n == *l)))
        })
    }

    fn suspend(&self) -> Result<(), String> {
        if !self.can_suspend() {
            return Err("este equipo no puede suspenderse".into());
        }
        unsafe { libc::sync() };
        // Vuelve cuando el equipo despierta.
        fs::write(self.sys.join("power/state"), "mem").map_err(|e| e.to_string())
    }
}

enum Action {
    Reply(String),
    /// Responde y termina con este código.
    Exit(i32),
    /// Responde antes de suspender: quien pide no espera a que despierte.
    Suspend,
}

fn handle(machine: &Machine, current: &mut Profile, saved: &Path, request: &str) -> Action {
    let result = match request.trim().split_once(' ').unwrap_or((request.trim(), "")) {
        ("state", "") => {
            let ids: Vec<&str> = machine.profiles().into_iter().map(Profile::id).collect();
            return Action::Reply(format!(
                "profiles={}\nprofile={}\nsuspend={}\nok\n",
                ids.join(","),
                current.id(),
                u8::from(machine.can_suspend())
            ));
        }
        ("brightness", value) => value
            .parse::<u64>()
            .ok()
            .filter(|v| (1..=100).contains(v))
            .ok_or_else(|| "brillo no válido".to_owned())
            .and_then(|v| machine.brightness(v)),
        ("profile", id) => Profile::parse(id).ok_or_else(|| "perfil desconocido".to_owned()).and_then(|p| {
            machine.apply(p)?;
            *current = p;
            let _ = saved.parent().map(fs::create_dir_all);
            let _ = fs::write(saved, p.id());
            Ok(())
        }),
        ("suspend", "") if machine.can_suspend() => return Action::Suspend,
        ("suspend", "") => Err("este equipo no puede suspenderse".into()),
        ("poweroff", "") => return Action::Exit(EXIT_POWEROFF),
        ("reboot", "") => return Action::Exit(EXIT_REBOOT),
        _ => Err("petición desconocida".into()),
    };
    Action::Reply(match result {
        Ok(()) => "ok\n".into(),
        Err(e) => format!("error {e}\n"),
    })
}

fn allowed(uid: u32) -> bool {
    // 65534 es `nobody`, la cuenta de los programas sin cuenta.
    uid == 0 || uid == GREETER_UID || (FIRST_PERSON_UID..65534).contains(&uid)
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
    let mut buffer = [0u8; 64];
    while data.len() < 128 {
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

/// Cliente para la terminal: `cairn-power state`, `cairn-power suspend`…
fn ask(request: &str) -> std::io::Result<bool> {
    let mut stream = UnixStream::connect(SOCKET)?;
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    print!("{reply}");
    Ok(reply.ends_with("ok\n"))
}

/// El servicio espera a que TODOS los compositores hayan presentado el bloqueo.
/// Un error o timeout en una sesión activa impide dormir el equipo.
fn active_users() -> std::collections::BTreeSet<u32> {
    use std::os::unix::fs::MetadataExt;
    fs::read_dir("/run/cairn/logins").into_iter().flatten().flatten().filter_map(|entry| {
        let meta=entry.metadata().ok()?;
        if meta.uid()!=0 || meta.mode()&0o022!=0 || meta.len()>128 {return None;}
        let text=fs::read_to_string(entry.path()).ok()?;let mut fields=text.split_whitespace();
        let _pid=fields.next()?.parse::<u32>().ok()?;let uid=fields.next()?.parse::<u32>().ok()?;
        if !(1000..60000).contains(&uid){return None;}
        // El registro lo escribe root. No omitir una sesión por falta de
        // permiso para inspeccionar /proc: este servicio tiene capacidades cero.
        Some(uid)
    }).collect()
}

fn query_session(mut stream:UnixStream,uid:u32,request:&[u8],timeout:Duration)->std::io::Result<()> {
    if peer(&stream)!=Some(uid){return Err(std::io::Error::other("propietario de sesión incorrecto"));}
    stream.set_read_timeout(Some(timeout))?;stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    stream.write_all(request)?;let mut response=[0;3];stream.read_exact(&mut response)?;
    if &response!=b"ok\n"{return Err(std::io::Error::other("sesión sin bloquear"));}
    Ok(())
}

fn request_sessions(runtime: &Path, request: &[u8]) -> std::io::Result<()> {
    use std::os::linux::net::SocketAddrExt;
    let required=active_users();
    let mut users=required.clone();
    for entry in fs::read_dir(runtime)?.flatten(){
        if let Some(uid)=entry.file_name().to_str().and_then(|name|name.parse::<u32>().ok())
            && (1000..60000).contains(&uid){users.insert(uid);}
    }
    for uid in users {
        let addr=std::os::unix::net::SocketAddr::from_abstract_name(format!("cairn-session-lock-{uid}"))?;
        let stream=match UnixStream::connect_addr(&addr){
            Ok(stream)=>stream,
            Err(error) if !required.contains(&uid) && matches!(error.kind(),std::io::ErrorKind::NotFound|std::io::ErrorKind::ConnectionRefused)=>continue,
            Err(error)=>return Err(error),
        };
        query_session(stream,uid,request,Duration::from_secs(4))?;
    }
    Ok(())
}

fn reload_service() -> std::io::Result<()> {
    if unsafe { libc::geteuid() } != 0 { return Err(std::io::Error::other("necesita root")); }
    let stream = match UnixStream::connect(SOCKET) {
        Ok(stream) => stream,
        Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    let valid = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED,
        (&raw mut cred).cast(), &mut size) } == 0 && cred.uid == 0 && cred.pid > 1;
    if !valid { return Err(std::io::Error::other("servicio de energía no válido")); }
    if let (Ok(old),Ok(new))=(fs::read(format!("/proc/{}/exe",cred.pid)),std::env::current_exe().and_then(fs::read)) {
        if old==new{return Ok(());}
    }
    if unsafe { libc::kill(cred.pid, libc::SIGTERM) } != 0 { return Err(std::io::Error::last_os_error()); }
    Ok(())
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--reload-service") {
        if let Err(error) = reload_service() { eprintln!("cairn-power: {error}"); std::process::exit(1); }
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        match ask(&args.join(" ")) {
            Ok(done) => std::process::exit(i32::from(!done)),
            Err(e) => {
                eprintln!("cairn-power: {e}");
                std::process::exit(1);
            }
        }
    }
    let machine = Machine { sys: "/sys".into() };
    let saved = Path::new(SAVED);
    let mut current = read(saved).and_then(|id| Profile::parse(&id)).unwrap_or(Profile::Balanced);
    if !machine.profiles().is_empty()
        && let Err(e) = machine.apply(current)
    {
        eprintln!("cairn-power: {e}");
    }
    let _ = fs::remove_file(SOCKET);
    let listener = match UnixListener::bind(SOCKET) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cairn-power: {SOCKET}: {e}");
            std::process::exit(1);
        }
    };
    // Cualquiera conecta; quién puede pedir lo decide `allowed`.
    let _ = fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o666));
    let sleep_pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        if !peer(&stream).is_some_and(allowed) {
            continue;
        }
        let Some(request) = line(&mut stream) else { continue };
        match handle(&machine, &mut current, saved, &request) {
            Action::Reply(text) => {
                let _ = stream.write_all(text.as_bytes());
            }
            Action::Exit(code) => {
                let _ = request_sessions(Path::new("/run/user"), b"prepare-exit\n");
                let _ = stream.write_all(b"ok\n");
                drop(stream);
                std::process::exit(code);
            }
            Action::Suspend => {
                use std::sync::atomic::Ordering;
                if sleep_pending.swap(true, Ordering::SeqCst) {
                    let _=stream.write_all(b"error suspension pendiente\n");continue;
                }
                let pending=sleep_pending.clone();let machine=Machine {sys:machine.sys.clone()};
                std::thread::spawn(move|| {
                    if let Err(error)=request_sessions(Path::new("/run/user"),b"lock-ready\n") {
                        let _=stream.write_all("error no se pudo bloquear la sesión\n".as_bytes());
                        eprintln!("cairn-power: suspensión cancelada: {error}");
                    } else {
                        let _=stream.write_all(b"ok\n");drop(stream);
                        if let Err(error)=machine.suspend(){eprintln!("cairn-power: {error}");}
                    }
                    pending.store(false,Ordering::SeqCst);
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Machine);
    impl Fake {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let sys = std::env::temp_dir().join(format!("cairn-power-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&sys);
            for (path, value) in files {
                let path = sys.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, value).unwrap();
            }
            Self(Machine { sys })
        }
        fn get(&self, path: &str) -> String {
            read(&self.0.sys.join(path)).unwrap()
        }
        fn ask(&self, request: &str) -> String {
            let mut current = Profile::Balanced;
            match handle(&self.0, &mut current, &self.0.sys.join("saved"), request) {
                Action::Reply(t) => t,
                Action::Exit(code) => format!("exit {code}"),
                Action::Suspend => "suspend".into(),
            }
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.sys);
        }
    }

    #[test]
    fn laptop_profiles_set_firmware_and_processor() {
        let cpu = "devices/system/cpu/cpufreq/policy0";
        let f = Fake::new("laptop", &[
            ("firmware/acpi/platform_profile_choices", "low-power balanced performance\n"),
            ("firmware/acpi/platform_profile", "balanced"),
            (&format!("{cpu}/scaling_governor"), "powersave"),
            (&format!("{cpu}/energy_performance_available_preferences"), "default performance balance_performance balance_power power"),
            (&format!("{cpu}/energy_performance_preference"), "balance_performance"),
        ]);
        assert_eq!(f.ask("profile saver"), "ok\n");
        assert_eq!(f.get("firmware/acpi/platform_profile"), "low-power");
        assert_eq!(f.get(&format!("{cpu}/energy_performance_preference")), "power");
        assert_eq!(f.get("saved"), "saver");
        assert_eq!(f.ask("profile performance"), "ok\n");
        assert_eq!(f.get(&format!("{cpu}/energy_performance_preference")), "performance");
        assert!(f.ask("state").contains("profiles=saver,balanced,performance"));
    }

    #[test]
    fn older_processors_limit_the_frequency_to_save() {
        let cpu = "devices/system/cpu/cpufreq/policy0";
        let f = Fake::new("older", &[
            (&format!("{cpu}/scaling_governor"), "schedutil"),
            (&format!("{cpu}/scaling_available_governors"), "performance schedutil"),
            (&format!("{cpu}/cpuinfo_max_freq"), "4000000"),
            (&format!("{cpu}/scaling_max_freq"), "4000000"),
        ]);
        f.ask("profile saver");
        assert_eq!(f.get(&format!("{cpu}/scaling_max_freq")), "2400000");
        f.ask("profile performance");
        assert_eq!(f.get(&format!("{cpu}/scaling_max_freq")), "4000000");
        assert_eq!(f.get(&format!("{cpu}/scaling_governor")), "performance");
    }

    #[test]
    fn brightness_never_turns_the_panel_off() {
        let f = Fake::new("panel", &[
            ("class/backlight/acpi_video0/type", "firmware"),
            ("class/backlight/acpi_video0/max_brightness", "15"),
            ("class/backlight/acpi_video0/brightness", "15"),
            ("class/backlight/intel_backlight/type", "raw"),
            ("class/backlight/intel_backlight/max_brightness", "1000"),
            ("class/backlight/intel_backlight/brightness", "1000"),
        ]);
        assert_eq!(f.ask("brightness 1"), "ok\n");
        assert_eq!(f.get("class/backlight/acpi_video0/brightness"), "1");
        assert_eq!(f.get("class/backlight/intel_backlight/brightness"), "1000");
        assert!(f.ask("brightness 0").starts_with("error"));
        assert!(f.ask("brightness 101").starts_with("error"));
        assert!(f.ask("brightness ../x").starts_with("error"));
    }

    #[test]
    fn desktop_without_controls_says_so() {
        let f = Fake::new("desktop", &[("power/state", "freeze mem disk")]);
        assert_eq!(f.ask("state"), "profiles=\nprofile=balanced\nsuspend=1\nok\n");
        assert!(f.ask("brightness 50").starts_with("error"));
        assert!(f.ask("profile saver").starts_with("error"));
        assert_eq!(f.ask("suspend"), "suspend");
        assert_eq!(f.ask("poweroff"), "exit 10");
        assert_eq!(f.ask("reboot"), "exit 11");
        assert!(f.ask("rm -rf /").starts_with("error"));
        let card = f.0.sys.join("class/drm/card0/device");
        fs::create_dir_all(&card).unwrap();
        std::os::unix::fs::symlink("../../../drivers/virtio_gpu", card.join("driver")).unwrap();
        assert!(f.ask("suspend").starts_with("error"), "despertaría con la pantalla en negro");
        assert!(f.ask("state").contains("suspend=0"));
    }

    #[test]
    fn only_people_root_and_the_greeter_may_ask() {
        assert!(allowed(0) && allowed(960) && allowed(1000));
        assert!(!allowed(33) && !allowed(65534));
    }
    #[test]
    fn dormir_necesita_confirmacion_y_propietario_correcto() {
        let uid=unsafe{libc::geteuid()};
        let (client,mut server)=UnixStream::pair().unwrap();
        let worker=std::thread::spawn(move||{let mut request=[0;11];server.read_exact(&mut request).unwrap();assert_eq!(&request,b"lock-ready\n");server.write_all(b"ok\n").unwrap();});
        query_session(client,uid,b"lock-ready\n",Duration::from_millis(100)).unwrap();worker.join().unwrap();
        let (client,_server)=UnixStream::pair().unwrap();
        assert!(query_session(client,uid+1,b"lock-ready\n",Duration::from_millis(20)).is_err());
        let (client,_server)=UnixStream::pair().unwrap();
        assert!(query_session(client,uid,b"lock-ready\n",Duration::from_millis(20)).is_err());
    }

}
