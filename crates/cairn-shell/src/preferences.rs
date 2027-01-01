//! Preferencias del escritorio de la cuenta: `~/.config/cairn/desktop.conf`.
//!
//! Formato declarativo `clave=valor`, nunca código shell. Lo escriben el
//! instalador (primeras claves) y Ajustes; lo leen el shell, el compositor y
//! `cairn-session` (teclado). Las claves desconocidas o inválidas se ignoran.
use cairn_theme::colors::{Accent, ThemeMode, ThemeTokens, theme_vars};
use std::path::PathBuf;
use std::time::SystemTime;

/// Modo de color: fijo o según la hora local (claro de 7:00 a 19:00).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
    Auto,
}

impl Mode {
    pub const ALL: [(Self, &'static str, &'static str); 3] =
        [(Self::Light, "light", "Claro"), (Self::Dark, "dark", "Oscuro"), (Self::Auto, "auto", "Automático")];
    pub fn id(self) -> &'static str {
        Self::ALL.iter().find(|m| m.0 == self).unwrap().1
    }
    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|m| m.0 == self).unwrap().2
    }
}

/// Fondos de escritorio (`WALLPAPERS` del prototipo).
pub const WALLPAPERS: [(&str, &str); 4] =
    [("lago", "Lago alpino"), ("alba", "Alba"), ("noche", "Noche clara"), ("bruma", "Bruma")];

/// Estilos de panel y dock (`DOCKS` del prototipo).
pub const DOCKS: [(&str, &str, &str); 3] = [
    ("flotante", "Dock flotante", "Panel arriba, dock centrado"),
    ("barra", "Barra completa", "Todo en una barra inferior"),
    ("lateral", "Dock lateral", "Panel arriba, dock a la izquierda"),
];

/// Cómo se abre la caja de apps.
pub const LAUNCHERS: [(&str, &str, &str); 3] = [
    ("completa", "Pantalla completa", "Todas las apps en grande, sobre el escritorio desenfocado."),
    ("compacta", "Compacta", "Un panel pequeño junto al dock. Lo demás sigue a la vista."),
    ("buscador", "Solo buscador", "Una barra en el centro: escribes y pulsas Intro."),
];

/// Tamaño de los iconos de la caja de apps, en píxeles.
pub const LAUNCHER_ICONS: [(u8, &str); 3] = [(48, "Pequeños"), (64, "Medianos"), (80, "Grandes")];

/// Velocidad de las animaciones: multiplica el tiempo.
pub const SPEEDS: [(&str, &str, f32); 3] = [("calmada", "Calmada", 0.7), ("normal", "Normal", 1.0), ("rapida", "Rápida", 1.5)];

/// Medidor del modo juego ([`crate::game_meter`]).
pub const GAME_METERS: [(&str, &str); 3] = [("no", "No"), ("simple", "Solo FPS"), ("completo", "Completo")];

/// Segundos que una notificación queda en la isla.
pub const NOTICE_SECS: [u8; 4] = [3, 5, 8, 12];

/// Tamaño de los iconos del dock: mínimo, máximo y paso.
pub const DOCK_SIZE: (u8, u8, u8) = (36, 64, 4);

pub const ACCENT_LABELS: [(&str, &str); 6] = [
    ("indigo", "Índigo"),
    ("violeta", "Violeta"),
    ("azul", "Azul lago"),
    ("turquesa", "Turquesa"),
    ("rosa", "Rosa alba"),
    ("cobre", "Cobre"),
];

/// Minutos sin usar el equipo hasta apagar la pantalla o suspender; 0 es «nunca».
pub const SCREEN_OFF_MINUTES: [u16; 6] = [2, 5, 10, 15, 30, 0];
pub const SUSPEND_MINUTES: [u16; 5] = [15, 30, 60, 120, 0];
/// Qué hacer al cerrar la tapa del portátil.
pub const LID_ACTIONS: [(&str, &str); 3] =
    [("suspend", "Suspender"), ("screen", "Apagar la pantalla"), ("nothing", "No hacer nada")];
/// Forma del indicador de batería de la barra.
pub const BATTERY_SHAPES: [(&str, &str); 2] = [("horizontal", "Horizontal"), ("vertical", "Vertical")];
/// Dónde va el porcentaje del indicador de batería.
pub const BATTERY_PERCENT: [(&str, &str); 3] =
    [("beside", "Al lado"), ("inside", "Dentro de la pila"), ("none", "Sin porcentaje")];
/// Qué hace el botón de encendido.
pub const POWER_KEY_ACTIONS: [(&str, &str); 4] =
    [("ask", "Preguntar"), ("suspend", "Suspender"), ("poweroff", "Apagar"), ("nothing", "No hacer nada")];
/// Qué hacer con la batería casi vacía.
pub const CRITICAL_ACTIONS: [(&str, &str); 2] = [("suspend", "Suspender"), ("poweroff", "Apagar")];
/// Por debajo de este porcentaje la batería está casi vacía.
pub const CRITICAL_PERCENT: u8 = 5;
/// Por debajo de este porcentaje se pasa solo al perfil de ahorro.
pub const LOW_PERCENT: u8 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Desktop {
    /// Nombre visible de la persona.
    pub name: String,
    /// Color del avatar (un id de acento).
    pub avatar: String,
    pub mode: Mode,
    pub accent: String,
    pub wallpaper: String,
    /// Transparencia de ventanas y paneles, 0–100 en pasos de 5.
    pub transparency: u8,
    pub dock: String,
    pub reduced_motion: bool,
    /// Teclados (`us-intl,latam`), el principal primero. Ver [`crate::keyboards`].
    pub keyboard: String,
    /// Idioma del escritorio y de las aplicaciones (`es`, `en`…).
    pub language: String,
    /// Región de los formatos (`es_CO`).
    pub region: String,
    pub clock_24h: bool,
    /// Caja de apps (un id de [`LAUNCHERS`]) y tamaño de sus iconos.
    pub launcher: String,
    pub launcher_icons: u8,
    pub dock_size: u8,
    pub dock_magnify: bool,
    /// El dock se esconde siempre, no solo con ventanas maximizadas.
    pub dock_hide: bool,
    /// El icono salta mientras la app se abre.
    pub dock_bounce: bool,
    /// La isla se abre al pasar el puntero; si no, con un clic.
    pub island_hover: bool,
    pub island_date: bool,
    pub island_media: bool,
    /// Vistas de la isla abierta, separadas por comas (ids de `IslandTab`).
    pub island_tabs: String,
    pub notice_secs: u8,
    /// Un id de [`SPEEDS`].
    pub speed: String,
    /// Minutos hasta apagar la pantalla, enchufado y con batería ([`SCREEN_OFF_MINUTES`]).
    pub screen_off_ac: u16,
    pub screen_off_battery: u16,
    /// Minutos hasta suspender ([`SUSPEND_MINUTES`]).
    pub suspend_ac: u16,
    pub suspend_battery: u16,
    /// Ids de [`LID_ACTIONS`].
    pub lid_ac: String,
    pub lid_battery: String,
    /// Id de [`POWER_KEY_ACTIONS`].
    pub power_key: String,
    /// Id de [`CRITICAL_ACTIONS`].
    pub critical: String,
    /// Con poca batería, perfil de ahorro hasta volver a enchufar.
    pub auto_saver: bool,
    /// Reabrir aplicaciones y colocar sus ventanas al iniciar sesión.
    pub restore_session: bool,
    /// Minutos de inactividad hasta bloquear; cero desactiva solo el bloqueo por tiempo.
    pub lock_minutes: u16,
    /// Navegador predeterminado: id de Flathub (`org.mozilla.firefox`); vacío si no hay.
    pub browser: String,
    /// Varias pantallas: id de [`crate::displays::Arrangement`], lado de la
    /// segunda, principal (`internal`/`external`) y resoluciones elegidas.
    pub displays: String,
    pub display_side: String,
    pub display_primary: String,
    pub display_modes: String,
    /// Indicador de batería: id de [`BATTERY_SHAPES`] y de [`BATTERY_PERCENT`].
    pub battery_shape: String,
    pub battery_percent: String,
    /// Avisos de batería en la isla (cargador, nivel bajo, carga completa).
    pub battery_alerts: bool,
    /// Modo juego: qué enseña su medidor (id de [`GAME_METERS`]) y si los avisos esperan.
    pub game_meter: String,
    pub game_quiet: bool,
    /// Modo consola: su pantalla (el conector; vacío, la que se esté usando) y si las demás
    /// se quedan en negro.
    pub console_screen: String,
    pub console_dark: bool,
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            name: String::new(),
            avatar: "violeta".into(),
            mode: Mode::Dark,
            accent: "indigo".into(),
            wallpaper: "lago".into(),
            transparency: cairn_theme::DEFAULT_TRANSPARENCY_PCT,
            dock: "flotante".into(),
            reduced_motion: false,
            keyboard: "latam".into(),
            language: "es".into(),
            region: "es_CO".into(),
            clock_24h: true,
            launcher: "completa".into(),
            launcher_icons: 64,
            dock_size: 48,
            dock_magnify: true,
            dock_hide: false,
            dock_bounce: true,
            island_hover: true,
            island_date: true,
            island_media: true,
            island_tabs: "calendario,ahora,temporizador,avisos,bandeja".into(),
            notice_secs: 5,
            speed: "normal".into(),
            screen_off_ac: 10,
            screen_off_battery: 5,
            suspend_ac: 0,
            suspend_battery: 15,
            lid_ac: "suspend".into(),
            lid_battery: "suspend".into(),
            power_key: "ask".into(),
            critical: "suspend".into(),
            auto_saver: true,
            restore_session: false,
            lock_minutes: 5,
            browser: String::new(),
            displays: "extend".into(),
            display_side: "right".into(),
            display_primary: "internal".into(),
            display_modes: String::new(),
            battery_shape: "horizontal".into(),
            battery_percent: "beside".into(),
            battery_alerts: true,
            game_meter: "simple".into(),
            game_quiet: true,
            console_screen: String::new(),
            console_dark: false,
        }
    }
}

impl Desktop {
    /// Por cuánto se multiplica el tiempo de las animaciones.
    pub fn pace(&self) -> f32 {
        SPEEDS.iter().find(|s| s.0 == self.speed).map_or(1.0, |s| s.2)
    }

    /// ¿Oscuro ahora? En automático depende de la hora local.
    pub fn dark(&self) -> bool {
        match self.mode {
            Mode::Dark => true,
            Mode::Light => false,
            Mode::Auto => {
                let hour = crate::clock::local_time().hour;
                !(7..19).contains(&hour)
            }
        }
    }
}

pub fn label<'a>(table: &[(&'a str, &'a str)], id: &str) -> &'a str {
    table.iter().find(|(k, _)| *k == id).map(|(_, v)| *v).unwrap_or("")
}

/// `~/.config/cairn/desktop.conf`.
pub fn path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/cairn/desktop.conf"))
}

/// Fecha de la última escritura: cambia cada vez que Ajustes guarda.
pub fn stamp() -> Option<SystemTime> {
    std::fs::metadata(path()?).and_then(|m| m.modified()).ok()
}

/// Igual que [`load`], pero solo relee el archivo cuando cambia su fecha.
/// Pensado para llamarse a menudo (cada fotograma del compositor).
pub fn cached() -> (Option<SystemTime>, Option<Desktop>) {
    use std::cell::RefCell;
    thread_local! {
        static CACHE: RefCell<Option<(Option<SystemTime>, Option<Desktop>)>> = const { RefCell::new(None) };
    }
    let now = stamp();
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((s, a)) = c.as_ref()
            && *s == now
        {
            return (*s, a.clone());
        }
        let fresh = (now, load());
        *c = Some(fresh.clone());
        fresh
    })
}

pub fn load() -> Option<Desktop> {
    let text = std::fs::read_to_string(path()?).ok()?;
    let d = parse(&text);
    crate::i18n::set(&d.language);
    Some(d)
}

/// Texto del archivo. `dark` se mantiene por compatibilidad con lectores
/// anteriores; si hay `mode`, manda `mode`.
pub fn render(d: &Desktop) -> String {
    format!(
        "name={}\navatar={}\nmode={}\ndark={}\naccent={}\nwallpaper={}\ntransparency={}\ndock={}\nreduced_motion={}\nkeyboard={}\nlanguage={}\nregion={}\nclock={}\n\
         launcher={}\nlauncher_icons={}\ndock_size={}\ndock_magnify={}\ndock_hide={}\ndock_bounce={}\n\
         island_hover={}\nisland_date={}\nisland_media={}\nisland_tabs={}\nnotice_secs={}\nspeed={}\n\
         screen_off_ac={}\nscreen_off_battery={}\nsuspend_ac={}\nsuspend_battery={}\nlid_ac={}\nlid_battery={}\n\
         power_key={}\ncritical={}\nauto_saver={}\nrestore_session={}\nlock_minutes={}\nbrowser={}\n\
         displays={}\ndisplay_side={}\ndisplay_primary={}\ndisplay_modes={}\n\
         battery_shape={}\nbattery_percent={}\nbattery_alerts={}\n\
         game_meter={}\ngame_quiet={}\nconsole_screen={}\nconsole_dark={}\n",
        d.name.replace(['\n', '\r'], " "),
        d.avatar,
        d.mode.id(),
        d.mode != Mode::Light,
        d.accent,
        d.wallpaper,
        d.transparency,
        d.dock,
        d.reduced_motion,
        d.keyboard,
        d.language,
        d.region,
        if d.clock_24h { "24h" } else { "12h" },
        d.launcher,
        d.launcher_icons,
        d.dock_size,
        d.dock_magnify,
        d.dock_hide,
        d.dock_bounce,
        d.island_hover,
        d.island_date,
        d.island_media,
        d.island_tabs,
        d.notice_secs,
        d.speed,
        d.screen_off_ac,
        d.screen_off_battery,
        d.suspend_ac,
        d.suspend_battery,
        d.lid_ac,
        d.lid_battery,
        d.power_key,
        d.critical,
        d.auto_saver,
        d.restore_session,
        d.lock_minutes,
        d.browser,
        d.displays,
        d.display_side,
        d.display_primary,
        d.display_modes,
        d.battery_shape,
        d.battery_percent,
        d.battery_alerts,
        d.game_meter,
        d.game_quiet,
        d.console_screen,
        d.console_dark,
    )
}

/// Guarda de forma atómica (archivo temporal y `rename`): quien lea a la
/// vez ve el archivo anterior o el nuevo, nunca uno a medias.
pub fn save(d: &Desktop) -> std::io::Result<()> {
    let path = path().ok_or_else(|| std::io::Error::other("falta HOME"))?;
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(".desktop.conf.tmp");
    std::fs::write(&tmp, render(d))?;
    std::fs::rename(tmp, path)
}

/// Cambia `into` solo si `v` es uno de los valores permitidos.
fn choose<const N: usize>(v: &str, allowed: [u8; N], into: &mut u8) {
    if let Some(value) = v.parse().ok().filter(|n| allowed.contains(n)) {
        *into = value;
    }
}

fn minutes(v: &str, allowed: &[u16], into: &mut u16) {
    if let Some(value) = v.parse().ok().filter(|n| allowed.contains(n)) {
        *into = value;
    }
}

pub fn parse(text: &str) -> Desktop {
    let mut d = Desktop::default();
    let mut mode = None;
    let accent_ok = |v: &str| Accent::ALL.iter().any(|a| a.id() == v);
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "name" => d.name = v.chars().take(64).collect(),
            "avatar" if accent_ok(v) => d.avatar = v.into(),
            "mode" => mode = Mode::ALL.iter().find(|m| m.1 == v).map(|m| m.0),
            "dark" if mode.is_none() => d.mode = if v == "false" { Mode::Light } else { Mode::Dark },
            "accent" if accent_ok(v) => d.accent = v.into(),
            "wallpaper" if matches!(v, "custom-cover" | "custom-fit" | "custom-play") || WALLPAPERS.iter().any(|w| w.0 == v) => d.wallpaper = v.into(),
            "transparency" => {
                if let Ok(t) = v.parse::<u32>() {
                    d.transparency = (t.min(100) / 5 * 5) as u8;
                }
            }
            "dock" if DOCKS.iter().any(|x| x.0 == v) => d.dock = v.into(),
            "reduced_motion" => d.reduced_motion = v == "true",
            "keyboard" if crate::keyboards::valid(v) => d.keyboard = v.into(),
            "language" if crate::i18n::index(v).is_some() => d.language = v.into(),
            "region" if crate::formats::REGIONS.contains(&v) => d.region = v.into(),
            "clock" => d.clock_24h = v != "12h",
            "launcher" if LAUNCHERS.iter().any(|x| x.0 == v) => d.launcher = v.into(),
            "launcher_icons" => choose(v, LAUNCHER_ICONS.map(|i| i.0), &mut d.launcher_icons),
            "dock_size" => {
                if let Ok(size) = v.parse::<u8>() {
                    let (min, max, step) = DOCK_SIZE;
                    d.dock_size = size.clamp(min, max) / step * step;
                }
            }
            "dock_magnify" => d.dock_magnify = v != "false",
            "dock_hide" => d.dock_hide = v == "true",
            "dock_bounce" => d.dock_bounce = v != "false",
            "island_hover" => d.island_hover = v != "false",
            "island_date" => d.island_date = v != "false",
            "island_media" => d.island_media = v != "false",
            "island_tabs" => {
                let tabs = crate::island::IslandTab::parse_list(v);
                d.island_tabs = tabs.iter().map(|t| t.id()).collect::<Vec<_>>().join(",");
            }
            "notice_secs" => choose(v, NOTICE_SECS, &mut d.notice_secs),
            "speed" if SPEEDS.iter().any(|x| x.0 == v) => d.speed = v.into(),
            "screen_off_ac" => minutes(v, &SCREEN_OFF_MINUTES, &mut d.screen_off_ac),
            "screen_off_battery" => minutes(v, &SCREEN_OFF_MINUTES, &mut d.screen_off_battery),
            "suspend_ac" => minutes(v, &SUSPEND_MINUTES, &mut d.suspend_ac),
            "suspend_battery" => minutes(v, &SUSPEND_MINUTES, &mut d.suspend_battery),
            "lid_ac" if LID_ACTIONS.iter().any(|x| x.0 == v) => d.lid_ac = v.into(),
            "lid_battery" if LID_ACTIONS.iter().any(|x| x.0 == v) => d.lid_battery = v.into(),
            "power_key" if POWER_KEY_ACTIONS.iter().any(|x| x.0 == v) => d.power_key = v.into(),
            "critical" if CRITICAL_ACTIONS.iter().any(|x| x.0 == v) => d.critical = v.into(),
            "auto_saver" => d.auto_saver = v != "false",
            "restore_session" => d.restore_session = v == "true",
            "lock_minutes" => minutes(v, &[0, 1, 2, 5, 10, 15, 30, 60], &mut d.lock_minutes),
            "browser" if v.is_empty() || app_id(v) => d.browser = v.into(),
            "displays" if crate::displays::Arrangement::parse(v).is_some() => d.displays = v.into(),
            "display_side" if crate::displays::Side::parse(v).is_some() => d.display_side = v.into(),
            "display_primary" if v == "internal" || v == "external" => d.display_primary = v.into(),
            "battery_shape" if BATTERY_SHAPES.iter().any(|x| x.0 == v) => d.battery_shape = v.into(),
            "battery_percent" if BATTERY_PERCENT.iter().any(|x| x.0 == v) => d.battery_percent = v.into(),
            "battery_alerts" => d.battery_alerts = v != "false",
            "game_meter" if GAME_METERS.iter().any(|x| x.0 == v) => d.game_meter = v.into(),
            "game_quiet" => d.game_quiet = v != "false",
            "console_screen" if v.len() < 64 && v.bytes().all(|b| b.is_ascii_graphic()) => d.console_screen = v.into(),
            "console_dark" => d.console_dark = v == "true",
            "display_modes" => d.display_modes = crate::displays::format_modes(&crate::displays::parse_modes(v)),
            _ => {}
        }
    }
    if let Some(m) = mode {
        d.mode = m;
    }
    d
}

/// ¿Es un id de aplicación con forma de nombre inverso (`org.mozilla.firefox`)?
pub fn app_id(v: &str) -> bool {
    v.len() <= 255
        && v.split('.').count() >= 3
        && v.split('.').all(|p| !p.is_empty() && !p.starts_with('-') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)))
}

pub fn theme(d: &Desktop) -> ThemeTokens {
    let dark = d.dark();
    theme_vars(
        if dark { ThemeMode::Dark } else { ThemeMode::Light },
        Accent::ALL.into_iter().find(|c| c.id() == d.accent).unwrap_or(Accent::Indigo),
        d.transparency,
        dark,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn render_and_parse_round_trip() {
        let d = Desktop {
            name: "Ana".into(),
            avatar: "cobre".into(),
            mode: Mode::Auto,
            accent: "rosa".into(),
            wallpaper: "noche".into(),
            transparency: 70,
            dock: "lateral".into(),
            reduced_motion: true,
            keyboard: "us-intl,fr".into(),
            language: "en".into(),
            region: "pt_BR".into(),
            clock_24h: false,
            launcher: "buscador".into(),
            launcher_icons: 80,
            dock_size: 60,
            dock_magnify: false,
            dock_hide: true,
            dock_bounce: false,
            island_hover: false,
            island_date: false,
            island_media: false,
            island_tabs: "calendario,avisos".into(),
            notice_secs: 8,
            speed: "rapida".into(),
            screen_off_ac: 30,
            screen_off_battery: 2,
            suspend_ac: 120,
            suspend_battery: 0,
            lid_ac: "nothing".into(),
            lid_battery: "screen".into(),
            power_key: "poweroff".into(),
            critical: "poweroff".into(),
            auto_saver: false,
            restore_session: true,
            lock_minutes: 10,
            browser: "org.mozilla.firefox".into(),
            displays: "mirror".into(),
            display_side: "left".into(),
            display_primary: "external".into(),
            display_modes: "HDMI-A-1=1920x1080@60".into(),
            battery_shape: "vertical".into(),
            battery_percent: "inside".into(),
            battery_alerts: false,
            game_meter: "completo".into(),
            game_quiet: false,
            console_screen: "HDMI-A-1".into(),
            console_dark: true,
        };
        assert_eq!(parse(&render(&d)), d);
    }

    #[test]
    fn reads_installer_files_and_ignores_unknown_values() {
        // Archivo tal como lo escribe el instalador.
        let d = parse("dark=false\naccent=azul\nreduced_motion=false\nkeyboard=us\n");
        assert_eq!((d.mode, d.accent.as_str(), d.keyboard.as_str()), (Mode::Light, "azul", "us"));
        let d = parse("accent=verde\nkeyboard=$(fr)\nlanguage=xx\nregion=../etc\ntransparency=999\nmode=sepia\n");
        assert_eq!((d.accent.as_str(), d.keyboard.as_str(), d.transparency, d.mode), ("indigo", "latam", 100, Mode::Dark));
        assert_eq!((d.language.as_str(), d.region.as_str()), ("es", "es_CO"));
        let d = parse("launcher=otra\nlauncher_icons=500\ndock_size=250\nnotice_secs=0\nspeed=luz\n");
        assert_eq!((d.launcher.as_str(), d.launcher_icons, d.dock_size, d.notice_secs, d.speed.as_str()), ("completa", 64, 64, 5, "normal"));
        // Tiempos fuera de la lista y acciones desconocidas se quedan en lo de siempre.
        let d = parse("screen_off_ac=7\nsuspend_battery=abc\nlid_ac=hibernar\npower_key=\ncritical=nada\n");
        let base = Desktop::default();
        assert_eq!((d.screen_off_ac, d.suspend_battery, d.lid_ac, d.power_key, d.critical), (base.screen_off_ac, base.suspend_battery, base.lid_ac, base.power_key, base.critical));
        // El navegador solo se acepta como id de aplicación: nada que se pueda ejecutar.
        for bad in ["$(rm -rf ~)", "--version", "firefox", "org..x", "org.x./y"] {
            assert_eq!(parse(&format!("browser={bad}\n")).browser, "", "{bad}");
        }
        assert_eq!(parse("browser=com.brave.Browser\n").browser, "com.brave.Browser");
    }
}
