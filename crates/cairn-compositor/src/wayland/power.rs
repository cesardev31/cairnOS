//! Ahorro de energía: apaga la pantalla y suspende el equipo tras un rato sin
//! usarlo, atiende la tapa del portátil y el botón de encendido, y cuida la
//! batería (perfil de ahorro con poca carga, suspender o apagar casi vacía).
//!
//! Los tiempos y acciones salen de `desktop.conf` (Ajustes → Energía), con
//! valores distintos enchufado y con batería. Las apps que reproducen un vídeo o
//! un juego piden mantener la pantalla encendida con `zwp_idle_inhibit_manager_v1`:
//! mientras su superficie viva y esté en pantalla, no cuenta la inactividad.
//!
//! Las órdenes al equipo (suspender, apagar, perfil) van a `cairn-power`, el
//! servicio de root; aquí solo se decide cuándo.
use std::path::Path;
use std::time::{Duration, Instant};

use cairn_shell::preferences::{self, Desktop};
use smithay::reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface};

/// Cada cuánto se miran la batería y los tiempos.
const CHECK: Duration = Duration::from_secs(2);
/// La batería y el cargador cambian despacio.
const SUPPLY_CHECK: Duration = Duration::from_secs(20);
/// Tras pedir suspender, el botón de encendido y otra suspensión no cuentan.
const AFTER_WAKE: Duration = Duration::from_secs(5);

/// Qué hacer ahora, según lo que se decidió.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Suspend,
    PowerOff,
    /// Abrir el menú de energía del escritorio.
    AskPower,
}

/// Lo que se sabe de la alimentación del equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Supply {
    /// Con cargador o sin batería (un PC de sobremesa).
    pub plugged: bool,
    /// Porcentaje de la batería, si la hay.
    pub battery: Option<u8>,
}

pub struct Power {
    /// Última vez que la persona usó el teclado, el ratón o la pantalla táctil.
    last_input: Instant,
    /// Pantalla apagada a la espera de que alguien toque algo.
    pub blanked: bool,
    /// Superficies que piden mantener la pantalla encendida.
    inhibitors: Vec<WlSurface>,
    lid_closed: bool,
    /// Portátil con un monitor externo: cerrar la tapa sigue en el monitor.
    pub external: bool,
    next_check: Instant,
    supply: Supply,
    next_supply: Instant,
    /// Perfil que había antes de pasar solo al de ahorro.
    saved_profile: Option<String>,
    /// Ya se actuó con la batería casi vacía; se vuelve a vigilar al enchufar.
    critical_done: bool,
    /// Cuándo se pidió suspender. El reloj no avanza mientras el equipo duerme,
    /// así que cuenta el rato antes de dormirse más el de después de despertar.
    suspended_at: Option<Instant>,
    /// Órdenes pendientes para el bucle del compositor.
    pending: Vec<Act>,
    /// Sesión del USB live: mientras se instala nadie toca el equipo y no
    /// puede suspenderse a mitad de la copia.
    live: bool,
}

impl Default for Power {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            last_input: now,
            blanked: false,
            inhibitors: Vec::new(),
            lid_closed: false,
            external: false,
            next_check: now,
            // Se lee en la primera comprobación: crear `Power` no toca `/sys`.
            supply: Supply { plugged: true, battery: None },
            next_supply: now,
            saved_profile: None,
            critical_done: false,
            suspended_at: None,
            pending: Vec::new(),
            live: std::fs::read_to_string("/proc/cmdline").is_ok_and(|c| c.split_whitespace().any(|w| w == "cairn.live=1")),
        }
    }
}

impl Power {
    /// Alguien usó el equipo. `true` si la pantalla estaba apagada: ese toque solo
    /// la enciende y no llega a las apps (no se pulsa nada sin verlo).
    pub fn input(&mut self) -> bool {
        self.last_input = Instant::now();
        std::mem::replace(&mut self.blanked, false)
    }

    /// Una app pide la pantalla encendida: la inactividad empieza de cero,
    /// sin encender una pantalla ya apagada.
    pub fn keep_awake(&mut self) {
        self.last_input = Instant::now();
    }

    pub fn inhibit(&mut self, surface: WlSurface) {
        if !self.inhibitors.contains(&surface) {
            self.inhibitors.push(surface);
        }
    }

    pub fn uninhibit(&mut self, surface: &WlSurface) {
        self.inhibitors.retain(|s| s != surface);
    }

    pub fn lid_closed(&self) -> bool {
        self.lid_closed
    }

    /// Tapa cerrada (`true`) o abierta.
    pub fn lid(&mut self, closed: bool) {
        if closed == self.lid_closed {
            return;
        }
        self.lid_closed = closed;
        self.last_input = Instant::now();
        if !closed {
            self.blanked = false;
            return;
        }
        if self.external {
            // Con un monitor externo se sigue trabajando en él (las pantallas se
            // vuelven a colocar sin la del portátil).
            eprintln!("{{\"power\":\"lid\",\"closed\":true,\"action\":\"external\"}}");
            return;
        }
        let prefs = preferences::cached().1.unwrap_or_default();
        let action = if self.supply.plugged { &prefs.lid_ac } else { &prefs.lid_battery };
        eprintln!("{{\"power\":\"lid\",\"closed\":true,\"action\":{action:?}}}");
        match action.as_str() {
            "suspend" => self.pending.push(Act::Suspend),
            "screen" => self.blanked = true,
            _ => {}
        }
    }

    /// El botón de encendido del equipo.
    pub fn power_key(&mut self) {
        // La pulsación que despierta el equipo también llega: no vuelve a suspender.
        if self.suspended_at.is_some_and(|at| at.elapsed() < AFTER_WAKE) {
            return;
        }
        let prefs = preferences::cached().1.unwrap_or_default();
        eprintln!("{{\"power\":\"key\",\"action\":{:?}}}", prefs.power_key);
        match prefs.power_key.as_str() {
            "suspend" => self.pending.push(Act::Suspend),
            "poweroff" => self.pending.push(Act::PowerOff),
            "ask" => self.pending.push(Act::AskPower),
            _ => {}
        }
    }

    /// ¿Alguna app visible pide mantener la pantalla encendida?
    pub fn inhibited(&mut self, visible: impl Fn(&WlSurface) -> bool) -> bool {
        self.inhibitors.retain(|s| s.is_alive());
        self.inhibitors.iter().any(visible)
    }

    /// Mira los tiempos y la batería. Devuelve lo que hay que hacer ahora.
    pub fn tick(&mut self, visible: impl Fn(&WlSurface) -> bool) -> Vec<Act> {
        let now = Instant::now();
        let mut acts = std::mem::take(&mut self.pending);
        if now < self.next_check && acts.is_empty() {
            return acts;
        }
        self.next_check = now + CHECK;
        if now >= self.next_supply {
            self.next_supply = now + SUPPLY_CHECK;
            self.supply = read_supply(Path::new("/sys/class/power_supply"));
        }
        let prefs = preferences::cached().1.unwrap_or_default();
        self.battery(&prefs, &mut acts);
        let idle = now.duration_since(self.last_input);
        let inhibited = self.inhibited(visible);
        if let Some(action) = decide(&prefs, self.supply, idle, inhibited, self.lid_closed && !self.external) {
            match action {
                Decision::Blank if !self.blanked => {
                    eprintln!("{{\"power\":\"screen-off\",\"idle_secs\":{}}}", idle.as_secs());
                    self.blanked = true;
                }
                Decision::Suspend if !self.live => acts.push(Act::Suspend),
                Decision::Suspend if !self.blanked => self.blanked = true,
                _ => {}
            }
        }
        acts
    }

    /// Perfil de ahorro con poca batería y qué hacer casi vacía.
    fn battery(&mut self, prefs: &Desktop, acts: &mut Vec<Act>) {
        let Some(percent) = self.supply.battery else { return };
        if self.supply.plugged {
            self.critical_done = false;
            if let Some(profile) = self.saved_profile.take() {
                power_request(&format!("profile {profile}"));
                eprintln!("{{\"power\":\"profile-restored\",\"profile\":{profile:?}}}");
            }
            return;
        }
        if prefs.auto_saver && percent <= preferences::LOW_PERCENT && self.saved_profile.is_none() {
            let current = power_request("state").and_then(|s| field(&s, "profile").map(str::to_owned));
            if let Some(current) = current.filter(|p| p != "saver") {
                if power_request("profile saver").is_some() {
                    eprintln!("{{\"power\":\"profile-saver\",\"percent\":{percent}}}");
                    self.saved_profile = Some(current);
                }
            }
        }
        if percent <= preferences::CRITICAL_PERCENT && !self.critical_done {
            self.critical_done = true;
            eprintln!("{{\"power\":\"critical\",\"percent\":{percent},\"action\":{:?}}}", prefs.critical);
            acts.push(if prefs.critical == "poweroff" { Act::PowerOff } else { Act::Suspend });
        }
    }

    /// Pide suspender. `cairn-power` contesta antes de dormir el equipo; al
    /// despertar la inactividad empieza de cero y la batería se vuelve a mirar.
    pub fn suspend(&mut self) {
        if self.suspended_at.is_some_and(|at| at.elapsed() < AFTER_WAKE) {
            return;
        }
        eprintln!("{{\"power\":\"suspend\"}}");
        let now = Instant::now();
        self.suspended_at = Some(now);
        self.last_input = now;
        self.next_supply = now + AFTER_WAKE;
        std::thread::spawn(|| {
            if power_request("suspend").is_none() { eprintln!("{{\"power\":\"suspend\",\"error\":true}}"); }
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Blank,
    Suspend,
}

/// Qué toca hacer tras `idle` sin usar el equipo.
fn decide(prefs: &Desktop, supply: Supply, idle: Duration, inhibited: bool, lid_closed: bool) -> Option<Decision> {
    if inhibited {
        return None;
    }
    let (screen, suspend) = if supply.plugged {
        (prefs.screen_off_ac, prefs.suspend_ac)
    } else {
        (prefs.screen_off_battery, prefs.suspend_battery)
    };
    let after = |minutes: u16| minutes > 0 && idle >= Duration::from_secs(minutes as u64 * 60);
    if after(suspend) {
        return Some(Decision::Suspend);
    }
    // Con la tapa cerrada y «no hacer nada» la pantalla interna no se ve igual.
    (after(screen) || (lid_closed && after(1))).then_some(Decision::Blank)
}

/// Cargador y batería en `/sys/class/power_supply`. Las baterías de ratones y
/// auriculares (`scope=Device`) no cuentan.
pub fn read_supply(dir: &Path) -> Supply {
    let read = |p: &Path| std::fs::read_to_string(p).ok().map(|s| s.trim().to_owned());
    let mut mains = None;
    let mut battery = None;
    let mut discharging = false;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        if read(&p.join("scope")).as_deref() == Some("Device") {
            continue;
        }
        match read(&p.join("type")).as_deref() {
            Some("Mains") | Some("USB") => {
                if read(&p.join("online")).as_deref() == Some("1") {
                    mains = Some(true);
                } else if mains.is_none() {
                    mains = Some(false);
                }
            }
            Some("Battery") => {
                battery = read(&p.join("capacity")).and_then(|c| c.parse::<u8>().ok()).or(battery);
                discharging |= read(&p.join("status")).as_deref() == Some("Discharging");
            }
            _ => {}
        }
    }
    // Sin batería es un sobremesa; sin cargador conocido manda el estado de la batería.
    let plugged = battery.is_none() || mains.unwrap_or(!discharging);
    Supply { plugged, battery }
}

fn field<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    state.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
}

/// Una petición a `cairn-power`; `None` si falló.
fn power_request(request: &str) -> Option<String> {
    let output = std::process::Command::new("/usr/bin/cairn-power")
        .args(request.split(' '))
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Archivo que el escritorio vigila para abrir su menú de energía.
pub fn ask_power() {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
    let asked = std::fs::write(Path::new(&dir).join("cairn-power-menu"), "").is_ok();
    eprintln!("{{\"power\":\"ask\",\"sent\":{asked}}}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_video_reinicia_la_inactividad_sin_encender_la_pantalla() {
        let mut power = Power::default();
        power.last_input = Instant::now() - Duration::from_secs(3600);
        power.blanked = true;
        power.keep_awake();
        assert!(power.last_input.elapsed() < Duration::from_secs(1));
        assert!(power.blanked, "no enciende una pantalla que ya estaba apagada");
        assert!(!power.inhibited(|_| true), "sin apps que lo pidan no hay inhibición");
    }

    fn minutes(m: u64) -> Duration {
        Duration::from_secs(m * 60)
    }

    #[test]
    fn screen_and_suspend_follow_the_supply() {
        let prefs = Desktop::default();
        let ac = Supply { plugged: true, battery: Some(80) };
        let battery = Supply { plugged: false, battery: Some(80) };
        // Por defecto: pantalla a los 10 min enchufado y a los 5 con batería;
        // suspender solo con batería, a los 15.
        assert_eq!(decide(&prefs, ac, minutes(9), false, false), None);
        assert_eq!(decide(&prefs, ac, minutes(10), false, false), Some(Decision::Blank));
        assert_eq!(decide(&prefs, ac, minutes(600), false, false), Some(Decision::Blank));
        assert_eq!(decide(&prefs, battery, minutes(5), false, false), Some(Decision::Blank));
        assert_eq!(decide(&prefs, battery, minutes(15), false, false), Some(Decision::Suspend));
    }

    #[test]
    fn a_playing_video_keeps_the_screen_on_and_never_means_never() {
        let mut prefs = Desktop::default();
        let battery = Supply { plugged: false, battery: Some(50) };
        assert_eq!(decide(&prefs, battery, minutes(60), true, false), None);
        prefs.screen_off_battery = 0;
        prefs.suspend_battery = 0;
        assert_eq!(decide(&prefs, battery, minutes(600), false, false), None);
        // La tapa cerrada sin suspender apaga la pantalla enseguida.
        assert_eq!(decide(&prefs, battery, minutes(1), false, true), Some(Decision::Blank));
    }

    #[test]
    fn reads_laptops_and_desktops_from_sys() {
        let dir = std::env::temp_dir().join(format!("cairn-power-supply-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |name: &str, files: &[(&str, &str)]| {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            for (file, value) in files {
                std::fs::write(dir.join(name).join(file), format!("{value}\n")).unwrap();
            }
        };
        // Sobremesa: nada en /sys.
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_supply(&dir), Supply { plugged: true, battery: None });
        write("BAT0", &[("type", "Battery"), ("capacity", "42"), ("status", "Discharging")]);
        write("AC", &[("type", "Mains"), ("online", "0")]);
        write("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "3")]);
        assert_eq!(read_supply(&dir), Supply { plugged: false, battery: Some(42) });
        write("AC", &[("type", "Mains"), ("online", "1")]);
        assert_eq!(read_supply(&dir), Supply { plugged: true, battery: Some(42) });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_fields_of_the_power_service() {
        assert_eq!(field("profiles=saver,balanced profile=balanced suspend=1", "profile"), Some("balanced"));
        assert_eq!(field("profiles=saver profile=saver suspend=0", "suspend"), Some("0"));
    }
}
