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

pub const ACCENT_LABELS: [(&str, &str); 6] = [
    ("indigo", "Índigo"),
    ("violeta", "Violeta"),
    ("azul", "Azul lago"),
    ("turquesa", "Turquesa"),
    ("rosa", "Rosa alba"),
    ("cobre", "Cobre"),
];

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
        }
    }
}

impl Desktop {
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
        "name={}\navatar={}\nmode={}\ndark={}\naccent={}\nwallpaper={}\ntransparency={}\ndock={}\nreduced_motion={}\nkeyboard={}\nlanguage={}\nregion={}\nclock={}\n",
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
            "wallpaper" if WALLPAPERS.iter().any(|w| w.0 == v) => d.wallpaper = v.into(),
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
            _ => {}
        }
    }
    if let Some(m) = mode {
        d.mode = m;
    }
    d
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
    }
}
