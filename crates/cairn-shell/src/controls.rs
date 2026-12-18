//! Estado y órdenes del centro de control, del menú de energía y del aviso de
//! privacidad. Todo sale del equipo: lo que no existe queda en `None` o vacío y
//! el panel no lo enseña.
//!
//! - Sonido: `pw-dump --monitor` avisa de cada cambio de PipeWire, con el volumen;
//!   se cambia con `wpctl`. Leer no puede lanzar ningún cliente de PipeWire: su
//!   entrada sería otro aviso y el escritorio se respondería a sí mismo sin parar.
//! - Brillo, perfiles, suspender, reiniciar y apagar: `cairn-power`.
//! - Batería, pantalla y red por cable: `/sys`. Wi-Fi: `cairn-wifi`.
//! - Cambiar de sesión: `cairn-login`.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Saver,
    Balanced,
    Performance,
}

impl Profile {
    pub const ALL: [Self; 3] = [Self::Saver, Self::Balanced, Self::Performance];
    pub fn id(self) -> &'static str {
        match self {
            Self::Saver => "saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Saver => "Ahorro",
            Self::Balanced => "Equilibrado",
            Self::Performance => "Rendimiento",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Saver => "Leaf",
            Self::Balanced => "Gauge",
            Self::Performance => "Zap",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub percent: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub id: u32,
    pub label: String,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    /// Conectada y llena: ni carga ni gasta.
    pub full: bool,
    /// Minutos hasta vaciarse o llenarse, si el equipo lo permite calcular.
    pub minutes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wifi {
    pub enabled: bool,
    pub link: cairn_wifi::Link,
    /// Red conectada o a la que se está conectando.
    pub name: String,
}

/// Qué se está usando ahora y quién lo usa.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Privacy {
    pub microphone: Vec<String>,
    pub camera: Vec<String>,
    /// Pantalla o ventana compartida.
    pub screen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sensor {
    Microphone,
    Camera,
    Screen,
}

impl Privacy {
    pub fn active(&self) -> Vec<Sensor> {
        let mut list = Vec::new();
        if !self.microphone.is_empty() {
            list.push(Sensor::Microphone);
        }
        if !self.camera.is_empty() {
            list.push(Sensor::Camera);
        }
        if self.screen {
            list.push(Sensor::Screen);
        }
        list
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub volume: Option<Level>,
    pub microphone: Option<Level>,
    pub outputs: Vec<Output>,
    pub brightness: Option<u8>,
    pub profiles: Vec<Profile>,
    pub profile: Option<Profile>,
    pub battery: Option<Battery>,
    /// Red por cable: `Some(true)` conectada. `None` si no hay tarjeta.
    pub wired: Option<bool>,
    /// `None` si no hay adaptador o lo apagó el interruptor del equipo.
    pub wifi: Option<Wifi>,
    /// Procesador (%) y memoria usada y total (bytes).
    pub load: Option<(u8, u64, u64)>,
    pub can_suspend: bool,
    pub can_power: bool,
    pub can_switch: bool,
    pub privacy: Privacy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Volume(u8),
    ToggleMute,
    ToggleMicrophone,
    Output(u32),
    Brightness(u8),
    Profile(Profile),
    StopSharing,
    Wifi(bool),
    /// El panel se abrió (`true`) o se cerró: se mira más a menudo.
    Watch(bool),
    Power(Power),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Suspend,
    SwitchUser,
    LogOut,
    Restart,
    PowerOff,
}

impl Power {
    pub const ALL: [Self; 5] = [Self::Suspend, Self::SwitchUser, Self::LogOut, Self::Restart, Self::PowerOff];
    pub fn label(self) -> &'static str {
        match self {
            Self::Suspend => "Suspender",
            Self::SwitchUser => "Cambiar sesión",
            Self::LogOut => "Cerrar sesión",
            Self::Restart => "Reiniciar",
            Self::PowerOff => "Apagar",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Suspend => "Moon",
            Self::SwitchUser => "Users",
            Self::LogOut => "LogOut",
            Self::Restart => "RefreshCw",
            Self::PowerOff => "Power",
        }
    }
    /// Cierra las aplicaciones: pide una segunda pulsación.
    pub fn closes_apps(self) -> bool {
        matches!(self, Self::LogOut | Self::Restart | Self::PowerOff)
    }
}

impl Status {
    /// Opciones del menú de energía que funcionan en este equipo.
    pub fn power_actions(&self) -> Vec<Power> {
        Power::ALL
            .into_iter()
            .filter(|a| match a {
                Power::Suspend => self.can_suspend,
                Power::SwitchUser => self.can_switch,
                Power::LogOut => true,
                Power::Restart | Power::PowerOff => self.can_power,
            })
            .collect()
    }
}

// ---- /sys ------------------------------------------------------------------

fn read(path: &Path) -> Option<String> {
    Some(std::fs::read_to_string(path).ok()?.trim().to_owned())
}

fn number(path: &Path) -> Option<u64> {
    read(path)?.parse().ok()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    list.sort();
    list
}

/// Batería del equipo; las de ratones y auriculares (`scope` Device) no cuentan.
pub fn battery(sys: &Path) -> Option<Battery> {
    let supplies = entries(&sys.join("class/power_supply"));
    let dir = supplies.iter().find(|p| {
        read(&p.join("type")).as_deref() == Some("Battery")
            && read(&p.join("scope")).as_deref() != Some("Device")
            && read(&p.join("present")).as_deref() != Some("0")
    })?;
    let value = |names: [&str; 2]| names.iter().find_map(|n| number(&dir.join(n)));
    let now = value(["energy_now", "charge_now"]);
    let full_at = value(["energy_full", "charge_full"]);
    let percent = number(&dir.join("capacity"))
        .or_else(|| Some(now? * 100 / full_at.filter(|f| *f > 0)?))?
        .min(100) as u8;
    let state = read(&dir.join("status")).unwrap_or_default();
    let charging = state == "Charging";
    let rate = value(["power_now", "current_now"]).filter(|r| *r > 0);
    let minutes = match (now, full_at, rate) {
        (Some(now), Some(full), Some(rate)) if charging => Some(full.saturating_sub(now) * 60 / rate),
        (Some(now), _, Some(rate)) if state == "Discharging" => Some(now * 60 / rate),
        _ => None,
    };
    Some(Battery {
        percent,
        charging,
        full: matches!(state.as_str(), "Full" | "Not charging"),
        // Recién conectada, la corriente aún no dice nada útil.
        minutes: minutes.filter(|m| (1..=48 * 60).contains(m)).map(|m| m as u32),
    })
}

/// Brillo de la pantalla integrada, con la misma elección que `cairn-power`.
pub fn brightness(sys: &Path) -> Option<u8> {
    let rank = |p: &PathBuf| match read(&p.join("type")).as_deref() {
        Some("firmware") => 0,
        Some("platform") => 1,
        _ => 2,
    };
    let dir = entries(&sys.join("class/backlight")).into_iter().min_by_key(rank)?;
    let top = number(&dir.join("max_brightness")).filter(|t| *t > 0)?;
    Some((number(&dir.join("brightness"))? * 100).div_ceil(top).clamp(1, 100) as u8)
}

/// Tarjetas de red con hardware detrás (ni `lo` ni puentes).
pub fn wired(sys: &Path) -> Option<bool> {
    let cards: Vec<PathBuf> = entries(&sys.join("class/net"))
        .into_iter()
        .filter(|p| p.join("device").exists() && !p.join("phy80211").exists())
        .collect();
    if cards.is_empty() {
        return None;
    }
    Some(cards.iter().any(|p| read(&p.join("carrier")).as_deref() == Some("1")))
}

/// «2 h 10 min».
pub fn duration(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

// ---- PipeWire ----------------------------------------------------------------

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod graph {
    //! Objetos de PipeWire que anuncia `pw-dump --monitor`.
    use super::{Level, Output, Privacy};
    use serde_json::Value;
    use std::collections::BTreeMap;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Node {
        class: String,
        name: String,
        label: String,
        running: bool,
        camera: bool,
        /// Graba lo que suena, no el micrófono, o solo mide el nivel.
        listens_output: bool,
        level: Option<Level>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct Graph {
        nodes: BTreeMap<u64, Node>,
        sink: String,
        source: String,
    }

    fn text(value: &Value) -> Option<&str> {
        value.as_str().filter(|s| !s.is_empty())
    }

    fn yes(value: &Value) -> bool {
        value == &Value::Bool(true) || value.as_str() == Some("true")
    }

    /// Volumen de un nodo. PipeWire guarda la amplitud; el porcentaje que se
    /// enseña, como en `wpctl`, es su raíz cúbica.
    fn level(info: &Value) -> Option<Level> {
        let props = info["params"]["Props"].as_array()?.iter().find(|p| p["channelVolumes"].is_array())?;
        let amplitude = props["channelVolumes"].as_array()?.iter().filter_map(Value::as_f64).reduce(f64::max)?;
        Some(Level { percent: (amplitude.cbrt() * 100.0).round().clamp(0.0, 100.0) as u8, muted: yes(&props["mute"]) })
    }

    impl Graph {
        /// Aplica un lote de cambios; `true` si alguno importa al escritorio.
        pub fn apply(&mut self, batch: &[Value]) -> bool {
            let before = self.clone();
            self.update(batch);
            *self != before
        }

        fn update(&mut self, batch: &[Value]) {
            for object in batch {
                let Some(id) = object["id"].as_u64() else { continue };
                if let Some(entries) = object["metadata"].as_array() {
                    for entry in entries {
                        let name = text(&entry["value"]["name"]).unwrap_or("").to_owned();
                        match entry["key"].as_str() {
                            Some("default.audio.sink") => self.sink = name,
                            Some("default.audio.source") => self.source = name,
                            _ => {}
                        }
                    }
                    continue;
                }
                if object["info"].is_null() {
                    // Sin información: el objeto desapareció.
                    self.nodes.remove(&id);
                    continue;
                }
                if object["type"].as_str() != Some("PipeWire:Interface:Node") {
                    continue;
                }
                let info = &object["info"];
                let props = &info["props"];
                let running = info["state"].as_str() == Some("running");
                if let Some(class) = text(&props["media.class"]) {
                    let name = text(&props["node.name"]).unwrap_or("");
                    let label = ["node.description", "node.nick"].iter().find_map(|k| text(&props[*k])).unwrap_or(name);
                    let app = ["application.name", "application.process.binary"].iter().find_map(|k| text(&props[*k])).unwrap_or(label);
                    let level = level(info).or_else(|| self.nodes.get(&id)?.level);
                    self.nodes.insert(id, Node {
                        level,
                        class: class.into(),
                        name: name.into(),
                        label: if class.starts_with("Stream/") { app } else { label }.into(),
                        running,
                        camera: text(&props["media.role"]) == Some("Camera")
                            || matches!(text(&props["device.api"]), Some("v4l2" | "libcamera")),
                        listens_output: yes(&props["stream.capture.sink"])
                            || yes(&props["stream.monitor"])
                            || yes(&props["resample.peaks"]),
                    });
                } else if let Some(node) = self.nodes.get_mut(&id) {
                    node.running = running;
                    node.level = level(info).or(node.level);
                }
            }
        }

        /// Volumen de la salida predeterminada.
        pub fn volume(&self) -> Option<Level> {
            self.default_level("Audio/Sink", &self.sink)
        }

        pub fn microphone(&self) -> Option<Level> {
            self.default_level("Audio/Source", &self.source)
        }

        fn default_level(&self, class: &str, name: &str) -> Option<Level> {
            let all = || self.nodes.values().filter(|n| n.class == class && n.name != "auto_null");
            all().find(|n| n.name == name).or_else(|| all().next())?.level
        }

        pub fn has_microphone(&self) -> bool {
            self.nodes.values().any(|n| n.class == "Audio/Source")
        }

        pub fn outputs(&self) -> Vec<Output> {
            self.nodes
                .iter()
                .filter(|(_, n)| n.class == "Audio/Sink" && n.name != "auto_null")
                .map(|(id, n)| Output { id: *id as u32, label: n.label.clone(), active: n.name == self.sink })
                .collect()
        }

        pub fn privacy(&self) -> Privacy {
            let names = |keep: &dyn Fn(&Node) -> bool| {
                let mut list: Vec<String> =
                    self.nodes.values().filter(|n| n.running && keep(n)).map(|n| n.label.clone()).collect();
                list.sort();
                list.dedup();
                list
            };
            let sink_monitor = format!("{}.monitor", self.sink);
            Privacy {
                // Con la salida como entrada predeterminada no hay micrófono de por medio.
                microphone: if self.has_microphone() && self.source != sink_monitor {
                    names(&|n| n.class == "Stream/Input/Audio" && !n.listens_output)
                } else {
                    Vec::new()
                },
                camera: names(&|n| n.class == "Video/Source" && n.camera),
                screen: self.nodes.values().any(|n| n.name == "cairn-screencast"),
            }
        }
    }
}

// ---- Hilo ----------------------------------------------------------------------

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod backend {
    use super::graph::Graph;
    use super::*;
    use std::io::{BufReader, Read, Write};
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::net::UnixStream;
    use std::process::{Command as Run, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    pub struct Monitor {
        pub updates: mpsc::Receiver<Status>,
        commands: mpsc::Sender<Message>,
        /// Se puede leer cuando hay un estado nuevo.
        pub wake: UnixStream,
    }

    impl Monitor {
        pub fn send(&self, command: Command) {
            let _ = self.commands.send(Message::Command(command));
        }
    }

    enum Message {
        Command(Command),
        Graph(Graph),
    }

    fn log(what: &str, error: impl std::fmt::Display) {
        eprintln!("{{\"shell\":\"controls\",\"request\":{what:?},\"error\":{:?}}}", error.to_string());
    }

    /// Petición de una línea a un servicio local; devuelve la respuesta.
    fn ask(path: &str, request: &str) -> Result<String, String> {
        let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
        let timeout = Some(Duration::from_secs(2));
        stream.set_read_timeout(timeout).map_err(|e| e.to_string())?;
        stream.set_write_timeout(timeout).map_err(|e| e.to_string())?;
        stream.write_all(format!("{request}\n").as_bytes()).map_err(|e| e.to_string())?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply).map_err(|e| e.to_string())?;
        match reply.trim_end().lines().last() {
            Some("ok") => Ok(reply),
            Some(line) => Err(line.trim_start_matches("error ").to_owned()),
            None => Err("sin respuesta".into()),
        }
    }

    fn power(request: &str) -> Option<String> {
        ask("/run/cairn-power.sock", request).map_err(|e| log(request, e)).ok()
    }

    fn login_socket() -> String {
        format!("/run/cairn-session-{}.sock", own_uid())
    }

    fn own_uid() -> u32 {
        std::fs::metadata("/proc/self").map_or(u32::MAX, |m| m.uid())
    }

    fn wpctl(args: &[&str]) {
        match Run::new("wpctl").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
            Ok(status) if status.success() => {}
            Ok(status) => log(args[0], status),
            Err(e) => log(args[0], e),
        }
    }

    /// Sigue a PipeWire mientras dure la sesión; si se reinicia, vuelve a empezar.
    fn follow(messages: mpsc::Sender<Message>) {
        loop {
            let child = Run::new("pw-dump").args(["--monitor", "--no-colors"])
                .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
            if let Ok(mut child) = child {
                let mut graph = Graph::default();
                let output = BufReader::new(child.stdout.take().unwrap());
                for batch in serde_json::Deserializer::from_reader(output).into_iter::<Vec<serde_json::Value>>() {
                    let Ok(batch) = batch else { break };
                    if graph.apply(&batch) && messages.send(Message::Graph(graph.clone())).is_err() {
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            if messages.send(Message::Graph(Graph::default())).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    }

    /// Procesos propios con `keep` verdadero: (PID, nombre).
    fn processes(keep: &dyn Fn(&Path) -> bool) -> Vec<(i32, String)> {
        let uid = own_uid();
        std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let pid = e.file_name().to_str()?.parse().ok()?;
                let path = e.path();
                (e.metadata().ok()?.uid() == uid && keep(&path))
                    .then(|| (pid, read(&path.join("comm")).unwrap_or_default()))
            })
            .collect()
    }

    /// Programas que tienen abierta una cámara sin pasar por PipeWire.
    fn camera_users() -> Vec<String> {
        let present = std::fs::read_dir("/dev").into_iter().flatten().flatten()
            .any(|e| e.file_name().as_encoded_bytes().starts_with(b"video"));
        if !present {
            return Vec::new();
        }
        let mut names: Vec<String> = processes(&|path| {
            std::fs::read_dir(path.join("fd")).into_iter().flatten().flatten()
                .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| t.as_os_str().as_encoded_bytes().starts_with(b"/dev/video")))
        })
        .into_iter()
        .map(|(_, name)| name)
        // Estos la reparten: lo que importa es quién la pide, y sale en el grafo.
        .filter(|n| !matches!(n.as_str(), "pipewire" | "wireplumber"))
        .collect();
        names.sort();
        names.dedup();
        names
    }

    fn stop_sharing() {
        let sharing = processes(&|path| {
            std::fs::read(path.join("cmdline")).is_ok_and(|c| {
                let mut args = c.split(|b| *b == 0);
                args.next().is_some_and(|p| p.ends_with(b"cairn-screencast")) && args.next() == Some(b"--source")
            })
        });
        for (pid, _) in sharing {
            terminate(pid);
        }
    }

    fn terminate(pid: i32) {
        if let Some(pid) = rustix::process::Pid::from_raw(pid)
            && let Err(e) = rustix::process::kill_process(pid, rustix::process::Signal::TERM)
        {
            log("terminate", e);
        }
    }

    /// Suspende, reinicia, apaga, cierra la sesión o cambia de usuario.
    pub fn act(action: Power) {
        if matches!(action, Power::LogOut | Power::Restart | Power::PowerOff) {
            if let Some(runtime)=std::env::var_os("XDG_RUNTIME_DIR")
                && let Ok(mut stream)=UnixStream::connect(Path::new(&runtime).join("cairn-workspaces.sock")) {
                use std::io::{Read, Write};
                let _=stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let _=stream.write_all(b"prepare-exit\n");
                let mut reply=[0;3];let _=stream.read_exact(&mut reply);
            }
        }
        eprintln!("{{\"shell\":\"power\",\"action\":\"{action:?}\"}}");
        match action {
            Power::Suspend => drop(power("suspend")),
            Power::Restart => drop(power("reboot")),
            Power::PowerOff => drop(power("poweroff")),
            Power::LogOut => log_out(),
            Power::SwitchUser => {
                if let Some(runtime)=std::env::var_os("XDG_RUNTIME_DIR")
                    && let Ok(mut stream)=UnixStream::connect(Path::new(&runtime).join("cairn-workspaces.sock")) {
                    use std::io::{Read,Write};let _=stream.set_read_timeout(Some(std::time::Duration::from_secs(1)));
                    let _=stream.write_all(b"lock\n");let mut response=[0;3];let _=stream.read_exact(&mut response);
                }
                if let Err(e) = ask(&login_socket(), "switch") {
                    log("switch", e);
                }
            }
        }
    }

    /// Cierra la sesión terminando su compositor, como si el usuario la cerrara.
    fn log_out() {
        let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
        let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
        match UnixStream::connect(Path::new(&runtime).join(display)) {
            Ok(stream) => match rustix::net::sockopt::socket_peercred(&stream) {
                Ok(peer) => terminate(peer.pid.as_raw_nonzero().get()),
                Err(e) => log("logout", e),
            },
            Err(e) => log("logout", e),
        }
    }

    fn load(previous: &mut (u64, u64)) -> Option<(u8, u64, u64)> {
        let memory = std::fs::read_to_string("/proc/meminfo").ok()?;
        let value = |key: &str| memory.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
        let total = value("MemTotal:")? * 1024;
        let used = total.saturating_sub(value("MemAvailable:")? * 1024);
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let fields: Vec<u64> = stat.lines().next()?.split_whitespace().skip(1).take(8).filter_map(|v| v.parse().ok()).collect();
        let (all, idle) = (fields.iter().sum::<u64>(), fields.get(3)? + fields.get(4)?);
        let (ticks, rest) = (all.saturating_sub(previous.0), idle.saturating_sub(previous.1));
        *previous = (all, idle);
        let cpu = if ticks == 0 { 0 } else { 100 - (rest.min(ticks) * 100 / ticks) as u8 };
        Some((cpu, used, total))
    }

    struct Backend {
        status: Status,
        graph: Graph,
        watching: bool,
        ticks: (u64, u64),
    }

    impl Backend {
        fn sound(&mut self) {
            let s = &mut self.status;
            s.outputs = self.graph.outputs();
            s.volume = self.graph.volume();
            s.microphone = self.graph.microphone();
        }

        fn privacy(&mut self) {
            let mut privacy = self.graph.privacy();
            for name in camera_users() {
                if !privacy.camera.contains(&name) {
                    privacy.camera.push(name);
                }
            }
            self.status.privacy = privacy;
        }

        fn machine(&mut self) {
            let sys = Path::new("/sys");
            let s = &mut self.status;
            s.battery = battery(sys);
            s.brightness = brightness(sys);
            s.wired = wired(sys);
            s.can_switch = Path::new(&login_socket()).exists();
            s.load = if self.watching { load(&mut self.ticks) } else { None };
        }

        fn services(&mut self) {
            let reply = ask("/run/cairn-power.sock", "state").unwrap_or_default();
            let value = |key: &str| reply.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
            let find = |id: &str| Profile::ALL.into_iter().find(|p| p.id() == id);
            let s = &mut self.status;
            s.can_power = !reply.is_empty();
            s.can_suspend = value("suspend") == Some("1");
            s.profiles = value("profiles").unwrap_or("").split(',').filter_map(find).collect();
            s.profile = value("profile").and_then(find).filter(|_| !s.profiles.is_empty());
        }

        fn wifi(&mut self) {
            let report = cairn_wifi::state().unwrap_or_default();
            self.status.wifi = (report.adapter && !report.blocked).then(|| Wifi {
                enabled: report.enabled,
                link: report.link,
                name: cairn_wifi::name(&report.ssid),
            });
        }

        fn run(&mut self, command: Command) {
            match command {
                Command::Volume(v) => {
                    // Subir el volumen también quita el silencio.
                    if v > 0 && self.status.volume.is_some_and(|l| l.muted) {
                        wpctl(&["set-mute", "@DEFAULT_AUDIO_SINK@", "0"]);
                    }
                    wpctl(&["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{:.2}", f32::from(v) / 100.0)]);
                }
                Command::ToggleMute => wpctl(&["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]),
                Command::ToggleMicrophone => wpctl(&["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]),
                Command::Output(id) => wpctl(&["set-default", &id.to_string()]),
                Command::Brightness(v) => drop(power(&format!("brightness {v}"))),
                Command::Profile(p) => drop(power(&format!("profile {}", p.id()))),
                Command::StopSharing => stop_sharing(),
                Command::Wifi(on) => {
                    if let Err(e) = cairn_wifi::set_enabled(on) {
                        log("wifi", e);
                    }
                }
                Command::Watch(on) => {
                    self.watching = on;
                    load(&mut self.ticks);
                }
                Command::Power(action) => act(action),
            }
        }
    }

    /// Deja solo la última de varias órdenes seguidas del mismo deslizador.
    fn coalesce(commands: Vec<Command>) -> Vec<Command> {
        let mut kept: Vec<Command> = Vec::new();
        for command in commands {
            if let Some(last) = kept.last_mut()
                && matches!(command, Command::Volume(_) | Command::Brightness(_))
                && std::mem::discriminant(last) == std::mem::discriminant(&command)
            {
                *last = command;
            } else {
                kept.push(command);
            }
        }
        kept
    }

    pub fn spawn() -> std::io::Result<Monitor> {
        let (updates_tx, updates) = mpsc::channel();
        let (commands, messages) = mpsc::channel();
        let (wake, mut notify) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        notify.set_nonblocking(true)?;
        let follower = commands.clone();
        std::thread::spawn(move || follow(follower));
        std::thread::spawn(move || {
            let mut b = Backend { status: Status::default(), graph: Graph::default(), watching: false, ticks: (0, 0) };
            let mut sent: Option<Status> = None;
            let mut checked: Option<Instant> = None;
            loop {
                let period = Duration::from_secs(if b.watching { 1 } else { 3 });
                if checked.is_none_or(|at| at.elapsed() >= period) {
                    b.machine();
                    if b.watching || !b.status.can_power {
                        b.services();
                    }
                    if b.watching {
                        b.wifi();
                    }
                    b.privacy();
                    checked = Some(Instant::now());
                }
                if sent.as_ref() != Some(&b.status) {
                    if sent.as_ref().map(|s| &s.privacy) != Some(&b.status.privacy) {
                        let p = &b.status.privacy;
                        eprintln!("{{\"shell\":\"privacy\",\"microphone\":{:?},\"camera\":{:?},\"screen\":{}}}", p.microphone, p.camera, p.screen);
                    }
                    sent = Some(b.status.clone());
                    if updates_tx.send(b.status.clone()).is_err() {
                        return;
                    }
                    let _ = notify.write_all(b"!");
                }
                let first = match messages.recv_timeout(period) {
                    Ok(m) => m,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                };
                let mut commands = Vec::new();
                let mut graph = None;
                for message in std::iter::once(first).chain(messages.try_iter()) {
                    match message {
                        Message::Command(c) => commands.push(c),
                        Message::Graph(g) => graph = Some(g),
                    }
                }
                // El sonido avisa solo; lo demás hay que volver a mirarlo.
                let look = commands.iter().any(|c| matches!(c, Command::Brightness(_) | Command::Profile(_) | Command::StopSharing | Command::Wifi(_) | Command::Watch(_)));
                let sliding = commands.iter().any(|c| matches!(c, Command::Volume(_) | Command::Brightness(_)));
                for command in coalesce(commands) {
                    b.run(command);
                }
                if let Some(g) = graph {
                    b.graph = g;
                    b.sound();
                    b.privacy();
                }
                if look {
                    checked = None;
                }
                if sliding {
                    // Al arrastrar bastan 20 cambios por segundo; los del medio se descartan.
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        Ok(Monitor { updates, commands, wake })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn dragging_a_slider_sends_only_the_last_value() {
            let sent = coalesce(vec![
                Command::Volume(10), Command::Volume(20), Command::ToggleMute, Command::Volume(30), Command::Brightness(5), Command::Brightness(6),
            ]);
            assert_eq!(sent, [Command::Volume(20), Command::ToggleMute, Command::Volume(30), Command::Brightness(6)]);
        }
    }
}
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub use backend::{Monitor, act, spawn};

#[cfg(test)]
mod tests {
    use super::*;

    fn sys(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("cairn-controls-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (path, value) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, value).unwrap();
        }
        root
    }

    #[test]
    fn laptop_battery_reports_time_left_and_ignores_the_mouse() {
        let root = sys("laptop", &[
            ("class/power_supply/hidpp/type", "Battery"),
            ("class/power_supply/hidpp/scope", "Device"),
            ("class/power_supply/hidpp/capacity", "5"),
            ("class/power_supply/BAT0/type", "Battery\n"),
            ("class/power_supply/BAT0/capacity", "80"),
            ("class/power_supply/BAT0/status", "Discharging"),
            ("class/power_supply/BAT0/energy_now", "40000000"),
            ("class/power_supply/BAT0/energy_full", "50000000"),
            ("class/power_supply/BAT0/power_now", "10000000"),
            ("class/backlight/intel_backlight/type", "raw"),
            ("class/backlight/intel_backlight/brightness", "480"),
            ("class/backlight/intel_backlight/max_brightness", "960"),
        ]);
        assert_eq!(battery(&root), Some(Battery { percent: 80, charging: false, full: false, minutes: Some(240) }));
        assert_eq!(brightness(&root), Some(50));
        std::fs::write(root.join("class/power_supply/BAT0/status"), "Charging").unwrap();
        assert_eq!(battery(&root).unwrap().minutes, Some(60));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_desktop_has_neither_battery_nor_brightness() {
        let root = sys("desktop", &[("class/net/eth0/carrier", "1"), ("class/net/eth0/device/vendor", "x"), ("class/net/lo/carrier", "1")]);
        assert_eq!((battery(&root), brightness(&root), wired(&root)), (None, None, Some(true)));
        std::fs::write(root.join("class/net/eth0/carrier"), "0").unwrap();
        assert_eq!(wired(&root), Some(false));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(wired(&root), None);
    }

    #[test]
    fn minutes_read_naturally() {
        assert_eq!(duration(130), "2 h 10 min");
        assert_eq!(duration(60), "1 h");
    }

    #[test]
    fn power_menu_hides_what_the_machine_cannot_do() {
        let mut s = Status::default();
        assert_eq!(s.power_actions(), [Power::LogOut]);
        s.can_power = true;
        s.can_suspend = true;
        s.can_switch = true;
        assert_eq!(s.power_actions(), Power::ALL);
    }

    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    #[test]
    fn graph_tells_who_listens_and_forgets_them() {
        use serde_json::json;
        let node = |id: u32, state: &str, props: serde_json::Value| json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"state": state, "props": props}});
        let mut g = graph::Graph::default();
        g.apply(&[
            node(30, "suspended", json!({"media.class": "Audio/Sink", "node.name": "speakers", "node.description": "Altavoces"})),
            node(31, "suspended", json!({"media.class": "Audio/Sink", "node.name": "hdmi", "node.description": "Monitor"})),
            node(32, "running", json!({"media.class": "Audio/Source", "node.name": "mic"})),
            json!({"id": 5, "type": "PipeWire:Interface:Metadata", "metadata": [{"key": "default.audio.sink", "value": {"name": "hdmi"}}]}),
            node(40, "running", json!({"media.class": "Stream/Input/Audio", "application.name": "Brave"})),
            node(41, "running", json!({"media.class": "Stream/Input/Audio", "application.name": "Grabador", "stream.capture.sink": true})),
            node(42, "running", json!({"media.class": "Video/Source", "node.name": "cairn-screencast", "media.role": "Screen"})),
        ]);
        let p = g.privacy();
        assert_eq!(p.microphone, ["Brave"]);
        assert_eq!(p.active(), [Sensor::Microphone, Sensor::Screen]);
        assert_eq!(g.outputs().iter().map(|o| (o.label.as_str(), o.active)).collect::<Vec<_>>(), [("Altavoces", false), ("Monitor", true)]);
        g.apply(&[
            json!({"id": 40, "info": null}),
            json!({"id": 42, "info": null}),
            node(50, "suspended", json!({"media.class": "Stream/Input/Audio", "application.name": "Discord"})),
        ]);
        assert_eq!(g.privacy(), Privacy::default(), "una app en pausa no graba");
    }

    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    #[test]
    fn volume_comes_from_the_graph_and_other_clients_do_not_wake_the_desktop() {
        use serde_json::json;
        let sink = |volume: f64, mute: bool| json!({"id": 49, "type": "PipeWire:Interface:Node", "info": {"state": "suspended",
            "props": {"media.class": "Audio/Sink", "node.name": "speakers"},
            "params": {"Props": [{"mute": mute, "channelVolumes": [volume, volume]}, {"params": []}]}}});
        let mut g = graph::Graph::default();
        assert!(g.apply(&[sink(0.125, false)]));
        assert_eq!(g.volume(), Some(Level { percent: 50, muted: false }));
        assert_eq!(g.microphone(), None);
        assert!(g.apply(&[sink(0.027, true)]));
        assert_eq!(g.volume(), Some(Level { percent: 30, muted: true }));
        // Un programa que entra y sale de PipeWire, o un aviso repetido.
        assert!(!g.apply(&[json!({"id": 54, "type": "PipeWire:Interface:Client", "info": {"props": {"application.name": "wpctl"}}})]));
        assert!(!g.apply(&[json!({"id": 54, "info": null}), sink(0.027, true)]));
    }
}
