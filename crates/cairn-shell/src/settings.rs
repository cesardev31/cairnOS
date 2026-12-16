//! Ajustes de CairnOS, con la estructura de `SettingsApp` del prototipo
//! (`App.jsx`): barra lateral con buscador, tarjeta de la cuenta y secciones
//! agrupadas; cabecera con icono, título y descripción; cuerpo de 660 px.
//!
//! Cada control actúa de verdad: las preferencias se guardan al momento en
//! `~/.config/cairn/desktop.conf` (ver [`crate::preferences`]) y el shell y el
//! compositor las aplican solos. Lo que el sistema aún no sabe cambiar
//! (contraseña, idioma, Wi-Fi) se muestra como estado real, sin
//! interruptores de adorno.
use crate::desktop_render::{TextPainter, TextStyle};
use crate::paint::{Canvas, Color, Rect};
use crate::preferences::{self as prefs, Desktop, Mode};
use cairn_theme::colors::{Accent, ThemeTokens};
use std::path::{Path, PathBuf};

// ── Secciones ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Account,
    Network,
    Appearance,
    Language,
    Apps,
    Storage,
    Privacy,
    Shortcuts,
    About,
}

pub struct SectionInfo {
    pub id: Section,
    pub label: &'static str,
    pub icon: &'static str,
    pub color: u32,
    pub desc: &'static str,
    pub keywords: &'static str,
}

const fn info(
    id: Section,
    label: &'static str,
    icon: &'static str,
    color: u32,
    desc: &'static str,
    keywords: &'static str,
) -> SectionInfo {
    SectionInfo { id, label, icon, color, desc, keywords }
}

/// `SET_GROUPS` del prototipo.
pub const GROUPS: [(&str, &[SectionInfo]); 2] = [
    (
        "Personal",
        &[
            info(Section::Account, "Tu cuenta", "User", 0x5b5fe0, "Nombre, usuario y avatar", "usuario nombre contraseña avatar perfil"),
            info(Section::Network, "Red y Wi-Fi", "Wifi", 0x3a8ae8, "Conexiones de este equipo", "internet conexion wifi cable ip"),
            info(Section::Appearance, "Apariencia", "Palette", 0xd65ab0, "Tema, acento, fondo y dock", "tema oscuro claro color fondo pantalla transparencia dock movimiento"),
            info(Section::Language, "Idioma y región", "Languages", 0x1fa971, "Idioma, teclado y hora", "idioma region teclado hora formato zona horaria pais ciudad fecha"),
        ],
    ),
    (
        "Sistema",
        &[
            info(Section::Apps, "Aplicaciones", "LayoutGrid", 0xe8763a, "Paquetes instalados", "programas paquetes pacman software"),
            info(Section::Storage, "Almacenamiento", "HardDrive", 0x7d83a8, "Uso del disco", "disco espacio papelera archivos"),
            info(Section::Privacy, "Privacidad y seguridad", "ShieldCheck", 0x2fa59f, "Actualizaciones, cifrado y datos", "actualizaciones cifrado telemetria firmas seguridad"),
            info(Section::Shortcuts, "Atajos de teclado", "Keyboard", 0xc9803a, "Combinaciones útiles", "teclas combinaciones ctrl super"),
            info(Section::About, "Acerca de Cairn", "Info", 0x6a6fe0, "Versión y equipo", "version nucleo equipo memoria procesador"),
        ],
    ),
];

pub fn section_info(s: Section) -> &'static SectionInfo {
    GROUPS.iter().flat_map(|g| g.1.iter()).find(|i| i.id == s).unwrap()
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            c => c,
        })
        .collect()
}

// ── Datos del sistema ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct Interface {
    pub name: String,
    pub wireless: bool,
    pub up: bool,
    pub ipv4: Vec<String>,
    pub mac: String,
}

#[derive(Debug, Clone, Default)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub desc: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Disk {
    pub total: u64,
    pub free: u64,
    pub system: u64,
    pub home: u64,
    pub trash: u64,
    pub trash_items: usize,
    /// `false` mientras se mide la carpeta personal en segundo plano.
    pub measured: bool,
}

/// Lo que Ajustes lee del sistema. Se recarga al abrir la app y al volver a
/// una sección que depende de ello.
#[derive(Debug, Clone, Default)]
pub struct System {
    pub user: String,
    pub admin: bool,
    pub host: String,
    pub kernel: String,
    pub cpu: String,
    pub memory: u64,
    pub version: String,
    pub timezone: String,
    pub interfaces: Vec<Interface>,
    pub packages: Vec<Package>,
    pub disk: Disk,
    pub signed_repo: bool,
    pub encrypted: bool,
}

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).unwrap_or_default().trim().to_string()
}

impl System {
    pub fn read(home: &Path) -> Self {
        let user = std::env::var("USER").unwrap_or_default();
        let admin = read("/etc/group").lines().any(|l| {
            let mut f = l.split(':');
            f.next() == Some("wheel") && f.nth(2).is_some_and(|m| m.split(',').any(|u| u == user))
        });
        let mem_kib: u64 = read("/proc/meminfo")
            .lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
            .unwrap_or(0);
        let cpu = read("/proc/cpuinfo")
            .lines()
            .find_map(|l| l.strip_prefix("model name"))
            .map(|v| v.trim_start_matches([' ', '\t', ':']).split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let cores = read("/proc/cpuinfo").lines().filter(|l| l.starts_with("processor")).count();
        let os = read("/etc/os-release");
        let version = os
            .lines()
            .find_map(|l| l.strip_prefix("VERSION=").or_else(|| l.strip_prefix("VERSION_ID=")))
            .map(|v| v.trim_matches('"').to_string())
            .unwrap_or_else(|| "en desarrollo".into());
        let timezone = std::fs::read_link("/etc/localtime")
            .ok()
            .and_then(|p| {
                let s = p.to_string_lossy().to_string();
                s.split_once("zoneinfo/").map(|(_, z)| z.to_string())
            })
            .unwrap_or_else(|| "UTC".into());
        let packages = packages(Path::new("/var/lib/pacman/local"));
        // La carpeta personal se mide aparte (`measure_disk`), sin frenar la apertura.
        let (total, free) = rustix::fs::statvfs("/")
            .map(|s| (s.f_blocks * s.f_frsize, s.f_bavail * s.f_frsize))
            .unwrap_or((0, 0));
        let _ = home;
        let disk = Disk { total, free, system: packages.iter().map(|p| p.bytes).sum(), ..Disk::default() };
        let pacman = read("/etc/pacman.conf");
        let signed_repo = pacman
            .lines()
            .map(str::trim)
            .any(|l| l.starts_with("SigLevel") && l.contains("Required"));
        let encrypted = std::fs::read_dir("/sys/block")
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| read(e.path().join("dm/uuid")).starts_with("CRYPT-"));
        Self {
            user,
            admin,
            host: read("/proc/sys/kernel/hostname"),
            kernel: read("/proc/sys/kernel/osrelease"),
            cpu: if cpu.is_empty() { format!("{cores} núcleos") } else { format!("{cpu} · {cores} hilos") },
            memory: mem_kib * 1024,
            version,
            timezone,
            interfaces: interfaces(),
            packages,
            disk,
            signed_repo,
            encrypted,
        }
    }
}

/// Interfaces de `/sys/class/net` con sus IPv4 (de `ip -4 -o addr`).
fn interfaces() -> Vec<Interface> {
    let addrs = std::process::Command::new("ip")
        .args(["-4", "-o", "addr", "show"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut out: Vec<Interface> = std::fs::read_dir("/sys/class/net")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "lo" {
                return None;
            }
            let p = e.path();
            Some(Interface {
                wireless: p.join("wireless").exists() || p.join("phy80211").exists(),
                up: read(p.join("operstate")) == "up",
                ipv4: addrs
                    .lines()
                    .filter_map(|l| {
                        let f: Vec<&str> = l.split_whitespace().collect();
                        (f.get(1) == Some(&name.as_str()) && f.get(2) == Some(&"inet")).then(|| f[3].to_string())
                    })
                    .collect(),
                mac: read(p.join("address")),
                name,
            })
        })
        .collect();
    out.sort_by(|a, b| b.up.cmp(&a.up).then(a.name.cmp(&b.name)));
    out
}

/// Paquetes de la base local de pacman (`%NAME%`, `%VERSION%`, `%DESC%`, `%SIZE%`).
pub fn packages(db: &Path) -> Vec<Package> {
    let mut out: Vec<Package> = std::fs::read_dir(db)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let text = std::fs::read_to_string(e.path().join("desc")).ok()?;
            let mut p = Package::default();
            let mut key = "";
            for line in text.lines() {
                if line.starts_with('%') {
                    key = line;
                    continue;
                }
                if line.is_empty() {
                    continue;
                }
                match key {
                    "%NAME%" => p.name = line.into(),
                    "%VERSION%" => p.version = line.into(),
                    "%DESC%" => p.desc = line.into(),
                    "%SIZE%" => p.bytes = line.parse().unwrap_or(0),
                    _ => {}
                }
            }
            (!p.name.is_empty()).then_some(p)
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Espacio que ocupa de verdad `p` (bloques asignados: los archivos dispersos,
/// como una imagen de disco, cuentan lo escrito), sin salir de su sistema de
/// archivos. Devuelve bytes y número de entradas.
fn tree_size(p: &Path, depth: u32) -> (u64, usize) {
    use std::os::unix::fs::MetadataExt;
    let Ok(root) = std::fs::symlink_metadata(p) else {
        return (0, 0);
    };
    fn walk(p: &Path, meta: &std::fs::Metadata, dev: u64, depth: u32) -> (u64, usize) {
        let own = meta.blocks() * 512;
        if !meta.is_dir() || depth == 0 {
            return (own, 1);
        }
        let mut total = (own, 0);
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.dev() != dev {
                continue;
            }
            let (b, n) = walk(&e.path(), &m, dev, depth - 1);
            total.0 += b;
            total.1 += n;
        }
        total
    }
    walk(p, &root, root.dev(), depth)
}

fn trash_dir(home: &Path) -> PathBuf {
    home.join(".local/share/Trash")
}

/// Mide el disco y la carpeta personal (puede tardar: llamar fuera del hilo de dibujo).
pub fn measure_disk(home: &Path, system: u64) -> Disk {
    Disk { system, ..disk(home) }
}

fn disk(home: &Path) -> Disk {
    let (total, free) = rustix::fs::statvfs("/")
        .map(|s| (s.f_blocks * s.f_frsize, s.f_bavail * s.f_frsize))
        .unwrap_or((0, 0));
    let trash = trash_dir(home).join("files");
    let (trash_bytes, _) = tree_size(&trash, 32);
    let trash_items = std::fs::read_dir(&trash).map(|d| d.count()).unwrap_or(0);
    Disk {
        total,
        free,
        system: 0,
        home: tree_size(home, 32).0.saturating_sub(trash_bytes),
        trash: trash_bytes,
        trash_items,
        measured: true,
    }
}

/// Vacía la papelera (estándar freedesktop: `files/` e `info/`).
pub fn empty_trash(home: &Path) -> std::io::Result<()> {
    for sub in ["files", "info"] {
        let dir = trash_dir(home).join(sub);
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) {
                std::fs::remove_dir_all(&p)?;
            } else {
                std::fs::remove_file(&p)?;
            }
        }
    }
    Ok(())
}

pub fn fmt_bytes(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else if b >= 1_000_000 {
        format!("{:.0} MB", b as f64 / 1e6)
    } else {
        format!("{:.0} kB", b as f64 / 1e3)
    }
}

// ── Estado de la interfaz ────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Section(Section),
    Focus(Field),
    Mode(Mode),
    Accent(&'static str),
    Avatar(&'static str),
    Wallpaper(&'static str),
    /// Pulsación en la barra de transparencia: su rectángulo útil.
    Transparency(Rect),
    Dock(&'static str),
    ReducedMotion,
    KeyboardMenu,
    Keyboard(&'static str),
    Clock(bool),
    ZoneMenu,
    /// Nombre IANA de la zona elegida.
    Zone(String),
    EmptyTrash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Search,
    Name,
    Packages,
    Zone,
}

/// Efecto de una acción para quien aloja la ventana.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Save,
}

pub struct Settings {
    pub prefs: Desktop,
    pub sys: System,
    pub home: PathBuf,
    pub section: Section,
    pub focus: Option<Field>,
    pub search: String,
    pub package_query: String,
    pub keyboard_menu: bool,
    pub hover: Option<usize>,
    pub scroll: f32,
    pub widgets: Vec<(Rect, Action)>,
    /// Alto del contenido de la sección, para limitar el desplazamiento.
    content_h: f32,
    view_h: f32,
    pub message: Option<String>,
    thumbs: Vec<(String, u32, u32, Canvas)>,
    /// Campo del teclado: el menú se despliega debajo.
    menu_anchor: Option<Rect>,
    /// Menú de zonas horarias: abierto, texto buscado y desplazamiento en px.
    pub zone_menu: bool,
    pub zone_query: String,
    zone_scroll: f32,
    zone_anchor: Option<Rect>,
    zones: Vec<crate::timezones::Zone>,
    /// Cambia la zona del sistema (sustituible en las pruebas).
    pub set_zone: fn(&str) -> Result<(), String>,
    pub zoneinfo: PathBuf,
}

/// Alto de una fila del menú de zonas.
const ZONE_ROW: f32 = 44.;


impl Settings {
    pub fn new(prefs: Desktop, sys: System, home: PathBuf) -> Self {
        Self {
            prefs,
            sys,
            home,
            section: Section::Appearance,
            focus: None,
            search: String::new(),
            package_query: String::new(),
            keyboard_menu: false,
            hover: None,
            scroll: 0.,
            widgets: Vec::new(),
            content_h: 0.,
            view_h: 0.,
            message: None,
            thumbs: Vec::new(),
            menu_anchor: None,
            zone_menu: false,
            zone_query: String::new(),
            zone_scroll: 0.,
            zone_anchor: None,
            zones: Vec::new(),
            set_zone: crate::timezones::set_system,
            zoneinfo: PathBuf::from(crate::timezones::ZONEINFO),
        }
    }

    fn zone_matches(&self) -> Vec<&crate::timezones::Zone> {
        self.zones.iter().filter(|z| crate::timezones::matches(z, &self.zone_query)).collect()
    }

    /// Abre el menú de zonas con la actual a la vista.
    pub fn open_zones(&mut self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        self.zones = crate::timezones::load(&self.zoneinfo, now);
        self.zone_query.clear();
        let at = self.zones.iter().position(|z| z.id == self.sys.timezone).unwrap_or(0);
        self.zone_scroll = (at as f32 - 2.).max(0.) * ZONE_ROW;
        self.zone_menu = true;
        self.keyboard_menu = false;
        self.focus = Some(Field::Zone);
    }

    pub fn close_menus(&mut self) {
        self.keyboard_menu = false;
        self.zone_menu = false;
        if self.focus == Some(Field::Zone) {
            self.focus = None;
        }
    }

    /// Intro: en el menú de zonas elige la primera coincidencia.
    pub fn enter(&mut self) {
        if self.zone_menu && !self.zone_query.trim().is_empty() {
            if let Some(id) = self.zone_matches().first().map(|z| z.id.clone()) {
                self.activate(Action::Zone(id), 0.);
            }
        } else {
            self.close_menus();
            self.focus = None;
        }
    }

    pub fn theme(&self) -> ThemeTokens {
        prefs::theme(&self.prefs)
    }

    /// Índice del control bajo el puntero (el último dibujado queda encima).
    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let (x, y) = (x as f32, y as f32);
        self.widgets
            .iter()
            .rposition(|(r, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
    }

    pub fn visible_sections(&self) -> Vec<&'static SectionInfo> {
        let q = norm(self.search.trim());
        GROUPS
            .iter()
            .flat_map(|g| g.1.iter())
            .filter(|s| q.is_empty() || norm(&format!("{} {} {}", s.label, s.keywords, s.desc)).contains(&q))
            .collect()
    }

    pub fn scroll_by(&mut self, dy: f32) {
        if self.zone_menu {
            // El límite lo pone `paint_zone_menu`, que sabe cuántas filas caben.
            self.zone_scroll = (self.zone_scroll + dy).max(0.);
            return;
        }
        let max = (self.content_h - self.view_h).max(0.);
        self.scroll = (self.scroll + dy).clamp(0., max);
    }

    /// Aplica la acción en `(x, y)` (la posición importa en la barra de transparencia).
    pub fn activate(&mut self, a: Action, x: f32) -> Effect {
        let p = &mut self.prefs;
        let close_menu = !matches!(a, Action::KeyboardMenu | Action::Keyboard(_));
        if close_menu {
            self.keyboard_menu = false;
        }
        if !matches!(a, Action::ZoneMenu | Action::Zone(_) | Action::Focus(Field::Zone)) {
            self.zone_menu = false;
        }
        let effect = match a {
            Action::ZoneMenu => {
                if self.zone_menu {
                    self.close_menus();
                } else {
                    self.open_zones();
                }
                return Effect::None;
            }
            Action::Zone(id) => {
                self.message = match (self.set_zone)(&id) {
                    Ok(()) => {
                        eprintln!("{{\"settings\":\"timezone\",\"zone\":{id:?}}}");
                        self.sys.timezone = id;
                        None
                    }
                    Err(e) => Some(format!("No se pudo cambiar la zona horaria: {e}.")),
                };
                self.close_menus();
                return Effect::None;
            }
            Action::Section(s) => {
                if self.section != s {
                    self.section = s;
                    self.scroll = 0.;
                    self.message = None;
                }
                self.focus = None;
                return Effect::None;
            }
            Action::Focus(f) => {
                self.focus = Some(f);
                return Effect::None;
            }
            Action::Mode(m) => {
                p.mode = m;
                Effect::Save
            }
            Action::Accent(id) => {
                p.accent = id.into();
                Effect::Save
            }
            Action::Avatar(id) => {
                p.avatar = id.into();
                Effect::Save
            }
            Action::Wallpaper(id) => {
                p.wallpaper = id.into();
                Effect::Save
            }
            Action::Transparency(track) => {
                let k = ((x - track.x) / track.w).clamp(0., 1.);
                let v = ((k * 20.).round() * 5.) as u8;
                if v == p.transparency {
                    return Effect::None;
                }
                p.transparency = v;
                Effect::Save
            }
            Action::Dock(id) => {
                p.dock = id.into();
                Effect::Save
            }
            Action::ReducedMotion => {
                p.reduced_motion = !p.reduced_motion;
                Effect::Save
            }
            Action::KeyboardMenu => {
                self.keyboard_menu = !self.keyboard_menu;
                return Effect::None;
            }
            Action::Keyboard(k) => {
                self.keyboard_menu = false;
                p.keyboard = k.into();
                Effect::Save
            }
            Action::Clock(h24) => {
                p.clock_24h = h24;
                Effect::Save
            }
            Action::EmptyTrash => {
                self.message = Some(match empty_trash(&self.home) {
                    Ok(()) => "Papelera vaciada.".into(),
                    Err(e) => format!("No se pudo vaciar la papelera: {e}"),
                });
                self.sys.disk = disk(&self.home);
                self.sys.disk.system = self.sys.packages.iter().map(|p| p.bytes).sum();
                return Effect::None;
            }
        };
        self.focus = None;
        effect
    }

    /// Texto escrito con el teclado. Devuelve `Save` si cambió el nombre.
    pub fn input(&mut self, text: &str) -> Effect {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return Effect::None;
        }
        match self.focus.unwrap_or(Field::Search) {
            Field::Search => {
                self.search.push_str(&text);
                self.follow_search();
                Effect::None
            }
            Field::Zone => {
                self.zone_query.push_str(&text);
                self.zone_scroll = 0.;
                Effect::None
            }
            Field::Packages => {
                self.package_query.push_str(&text);
                self.scroll = 0.;
                Effect::None
            }
            Field::Name => {
                if self.prefs.name.chars().count() < 48 {
                    self.prefs.name.push_str(&text);
                }
                Effect::Save
            }
        }
    }

    pub fn backspace(&mut self) -> Effect {
        match self.focus.unwrap_or(Field::Search) {
            Field::Search => {
                self.search.pop();
                self.follow_search();
                Effect::None
            }
            Field::Zone => {
                self.zone_query.pop();
                self.zone_scroll = 0.;
                Effect::None
            }
            Field::Packages => {
                self.package_query.pop();
                Effect::None
            }
            Field::Name => {
                self.prefs.name.pop();
                Effect::Save
            }
        }
    }

    /// Esc: cierra el menú, borra la búsqueda o suelta el foco. `true` si no había nada que hacer.
    pub fn escape(&mut self) -> bool {
        if self.keyboard_menu || self.zone_menu {
            self.close_menus();
        } else if self.focus == Some(Field::Search) && !self.search.is_empty() {
            self.search.clear();
        } else if self.focus.is_some() {
            self.focus = None;
        } else {
            return true;
        }
        false
    }

    /// Si la sección actual no coincide con la búsqueda, salta a la primera que sí.
    fn follow_search(&mut self) {
        let visible = self.visible_sections();
        if !visible.iter().any(|s| s.id == self.section)
            && let Some(first) = visible.first()
        {
            self.section = first.id;
            self.scroll = 0.;
        }
    }

    pub fn step_section(&mut self, step: i32) {
        let all: Vec<Section> = self.visible_sections().iter().map(|s| s.id).collect();
        if all.is_empty() {
            return;
        }
        let i = all.iter().position(|s| *s == self.section).unwrap_or(0) as i32;
        let n = all.len() as i32;
        self.activate(Action::Section(all[((i + step + n) % n) as usize]), 0.);
    }

    // ── Dibujo ───────────────────────────────────────────────────────────────

    pub fn paint(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let theme = self.theme();
        let k = Kit::new(&theme);
        let (wf, hf) = (w as f32, h as f32);
        let mut c = Canvas::new(w as usize, h as usize);
        self.widgets.clear();
        // Fondo transparente: debajo están la superficie translúcida del marco
        // y el vidrio desenfocado del compositor (`.glass` del prototipo).

        // Cuerpo primero (se recorta por debajo de la cabecera), después la
        // cabecera y la barra lateral encima.
        let side_w = 236.0_f32.min(wf * 0.36);
        let body_x = side_w;
        let head_h = 60.;
        self.view_h = hf - head_h;
        let col_w = (wf - body_x - 48.).clamp(200., 660.);
        let x0 = body_x + ((wf - body_x - col_w) / 2.).max(24.);
        let mut body = Canvas::new(w as usize, h as usize);
        self.menu_anchor = None;
        self.zone_anchor = None;
        let before = self.widgets.len();
        let end = {
            let mut p = P { c: &mut body, t: text, k: &k };
            let y0 = head_h + 24. - self.scroll;
            match self.section {
                Section::Account => self.paint_account(&mut p, x0, y0, col_w),
                Section::Network => self.paint_network(&mut p, x0, y0, col_w),
                Section::Appearance => self.paint_appearance(&mut p, x0, y0, col_w),
                Section::Language => self.paint_language(&mut p, x0, y0, col_w),
                Section::Apps => self.paint_apps(&mut p, x0, y0, col_w),
                Section::Storage => self.paint_storage(&mut p, x0, y0, col_w),
                Section::Privacy => self.paint_privacy(&mut p, x0, y0, col_w),
                Section::Shortcuts => self.paint_shortcuts(&mut p, x0, y0, col_w),
                Section::About => self.paint_about(&mut p, x0, y0, col_w),
            }
        };
        self.content_h = end + self.scroll - head_h + 24.;
        let max = (self.content_h - self.view_h).max(0.);
        if self.scroll > max {
            self.scroll = max;
        }
        // Controles tapados por la cabecera no reciben clics.
        self.widgets = self
            .widgets
            .drain(..)
            .enumerate()
            .filter_map(|(i, (r, a))| {
                if i < before {
                    return Some((r, a));
                }
                let top = r.y.max(head_h);
                (r.y + r.h > head_h).then_some((Rect::new(r.x, top, r.w, r.y + r.h - top), a))
            })
            .collect();
        clip_top(&mut body, head_h as usize);
        c.draw_canvas(&body, 0, 0);
        if let Some(hl) = self.hover_highlight(&k, side_w) {
            c.fill_rounded(hl.0, hl.1, k.hover);
        }

        // Cabecera de la sección.
        let cur = section_info(self.section);
        let mut p = P { c: &mut c, t: text, k: &k };
        p.c.fill_rect(Rect::new(body_x, head_h - 1., wf - body_x, 1.), k.line);
        chip(p.c, cur, body_x + 24., 15., 30.);
        p.text(body_x + 64., 30., cur.label, 19., 700., k.fg);
        p.text(body_x + 64., 47., cur.desc, 12., 400., k.muted);
        if max > 0. {
            // Indicador de desplazamiento.
            let track_h = self.view_h - 16.;
            let bar_h = (track_h * self.view_h / self.content_h).max(28.);
            let y = head_h + 8. + (track_h - bar_h) * (self.scroll / max);
            p.c.fill_rounded(Rect::new(wf - 8., y, 4., bar_h), 2., k.line_strong);
        }

        self.paint_sidebar(&mut p, side_w, hf);
        if self.keyboard_menu {
            self.paint_keyboard_menu(&mut p);
        }
        if self.zone_menu {
            self.paint_zone_menu(&mut p, wf, hf);
        }
        c
    }

    fn hover_highlight(&self, k: &Kit, side_w: f32) -> Option<(Rect, f32)> {
        let (r, a) = self.widgets.get(self.hover?)?;
        match a {
            Action::Section(_) | Action::Focus(_) | Action::Transparency(_) | Action::Keyboard(_) | Action::Zone(_) => None,
            Action::Accent(_) | Action::Avatar(_) => None,
            _ if r.x < side_w => None,
            _ => {
                let _ = k;
                Some((*r, 12.))
            }
        }
    }

    fn paint_sidebar(&mut self, p: &mut P, side_w: f32, hf: f32) {
        let k = p.k;
        p.c.fill_rect(Rect::new(0., 0., side_w, hf), k.side);
        p.c.fill_rect(Rect::new(side_w - 1., 0., 1., hf), k.line);
        let x = 12.;
        let iw = side_w - 24.;
        // Buscador.
        let search = Rect::new(x, 14., iw, 36.);
        let focused = self.focus == Some(Field::Search);
        field(p, search, "Search", &self.search, "Buscar en Ajustes", focused);
        self.widgets.push((search, Action::Focus(Field::Search)));
        let mut y = 60.;
        // Tarjeta de la cuenta.
        if self.search.trim().is_empty() {
            let card = Rect::new(x, y, iw, 60.);
            p.c.fill_rounded(card, 12., if self.section == Section::Account { k.card_hover } else { k.card });
            avatar(p, &self.prefs, card.x + 10. + 20., card.y + 30., 20.);
            let name = if self.prefs.name.trim().is_empty() { "Tu cuenta" } else { self.prefs.name.trim() };
            let fitted = ellipsis(p.t, name, iw - 72., 14., 600.);
            p.text(card.x + 60., card.y + 26., &fitted, 14., 600., k.fg);
            let sub = if self.sys.user.is_empty() { "Cuenta local".to_string() } else { format!("@{}", self.sys.user) };
            p.text(card.x + 60., card.y + 44., &sub, 12., 400., k.muted);
            self.widgets.push((card, Action::Section(Section::Account)));
            y += 70.;
        }
        let visible: Vec<Section> = self.visible_sections().iter().map(|s| s.id).collect();
        for (group, items) in GROUPS {
            let items: Vec<&SectionInfo> = items.iter().filter(|s| visible.contains(&s.id)).collect();
            if items.is_empty() {
                continue;
            }
            p.spaced(x + 10., y + 18., &group.to_uppercase(), 11., 700., k.muted, 0.6);
            y += 28.;
            for s in items {
                let r = Rect::new(x, y, iw, 34.);
                let on = self.section == s.id;
                let hovered = self.hover.and_then(|i| self.widgets.get(i)).is_some_and(|(_, a)| *a == Action::Section(s.id));
                if on {
                    p.c.fill_rounded(r, 9., k.accent);
                } else if hovered {
                    p.c.fill_rounded(r, 9., k.card);
                }
                chip(p.c, s, r.x + 8., r.y + 4., 26.);
                let fitted = ellipsis(p.t, s.label, iw - 52., 13.5, 600.);
                p.text(r.x + 44., r.y + 22., &fitted, 13.5, if on { 600. } else { 500. }, if on { Color::hex(0xffffff) } else { k.fg });
                self.widgets.push((r, Action::Section(s.id)));
                y += 36.;
            }
        }
        if visible.is_empty() {
            let msg = format!("Sin resultados para «{}».", self.search.trim());
            let fitted = ellipsis(p.t, &msg, iw - 8., 13., 400.);
            p.text_c(side_w / 2., y + 30., &fitted, 13., 400., k.muted);
        }
    }

    // Tu cuenta: nombre y avatar se guardan; el usuario y la contraseña son de
    // la cuenta del sistema y aquí solo se informa.
    fn paint_account(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let two = cw >= 560.;
        let side = if two { 220. } else { cw };
        let form_w = if two { cw - side - 20. } else { cw };
        let (fx, mut y) = (x0, if two { y0 } else { y0 + 236. });
        // Tarjeta de perfil (`lg:` a la derecha).
        let card = if two { Rect::new(x0 + cw - side, y0, side, 222.) } else { Rect::new(x0, y0, cw, 222.) };
        p.c.fill_rounded(card, 16., k.card);
        p.c.stroke_rounded(card, 16., 1., k.line);
        let cx = card.x + card.w / 2.;
        avatar(p, &self.prefs, cx, card.y + 58., 38.);
        let name = if self.prefs.name.trim().is_empty() { "Tu nombre" } else { self.prefs.name.trim() };
        let fitted = ellipsis(p.t, name, card.w - 24., 18., 700.);
        p.text_c(cx, card.y + 124., &fitted, 18., 700., k.fg);
        p.text_c(cx, card.y + 144., &format!("@{}", self.sys.user), 13., 400., k.muted);
        let role = if self.sys.admin { "Administrador" } else { "Cuenta estándar" };
        let rw = p.t.measure(role, style(12., 600., k.fg)) + 34.;
        let pill = Rect::new(cx - rw / 2., card.y + 154., rw, 24.);
        p.c.stroke_rounded(pill, 12., 1., k.line_strong);
        crate::icon::draw(p.c, "ShieldCheck", Rect::new(pill.x + 9., pill.y + 5., 14., 14.), 2., k.accent_text);
        p.text(pill.x + 26., pill.y + 16.5, role, 12., 600., k.fg);
        for (i, a) in Accent::ALL.iter().enumerate() {
            let sx = cx - 2.5 * 32. + i as f32 * 32.;
            let sy = card.y + 200.;
            let col: Color = a.rgb().into();
            let on = self.prefs.avatar == a.id();
            if on {
                p.c.fill_circle(sx, sy, 14., col);
                p.c.fill_circle(sx, sy, 12., k.card_solid);
            }
            p.c.fill_circle(sx, sy, 10., col);
            if on {
                crate::icon::draw(p.c, "Check", Rect::new(sx - 6., sy - 6., 12., 12.), 3., Color::hex(0xffffff));
            }
            self.widgets.push((Rect::new(sx - 14., sy - 14., 28., 28.), Action::Avatar(a.id())));
        }

        // Formulario.
        p.label(fx, y + 12., "Nombre");
        let r = Rect::new(fx, y + 22., form_w, 44.);
        field(p, r, "User", &self.prefs.name, "Cómo quieres que te llamemos", self.focus == Some(Field::Name));
        self.widgets.push((r, Action::Focus(Field::Name)));
        y += 84.;
        p.label(fx, y + 12., "Nombre de usuario");
        let r = Rect::new(fx, y + 22., form_w, 44.);
        p.c.fill_rounded(r, 12., k.track);
        crate::icon::draw(p.c, "KeyRound", Rect::new(r.x + 14., r.y + 13., 18., 18.), 2., k.muted);
        p.text(r.x + 42., r.y + 28., &self.sys.user, 14.5, 500., k.muted);
        p.text(fx, y + 84., "Con él inicias sesión. Es fijo: viene de la instalación.", 12., 400., k.muted);
        y += 104.;
        let r = Rect::new(fx, y, form_w, 64.);
        row(p, r, "Lock", "Contraseña", "Para cambiarla, escribe «passwd» en la Terminal.", false);
        y += 76.;
        p.wrap(fx, y + 10., form_w, "Tu nombre y el color del avatar se guardan al momento en este equipo.", 12., k.muted, 16.);
        let end = y + 30.;
        if two { end.max(card.y + card.h) } else { end }
    }

    fn paint_network(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let online = self.sys.interfaces.iter().find(|i| i.up && !i.ipv4.is_empty());
        let card = Rect::new(x0, y0, cw, 72.);
        if online.is_some() {
            p.c.fill_rounded(card, 16., k.accent_soft);
            p.c.stroke_rounded(card, 16., 1., k.accent);
        } else {
            p.c.fill_rounded(card, 16., k.card);
        }
        let tile = Rect::new(card.x + 16., card.y + 16., 40., 40.);
        p.c.fill_rounded(tile, 12., if online.is_some() { k.accent } else { k.track });
        let icon = match online {
            Some(i) if i.wireless => "Wifi",
            Some(_) => "Network",
            None => "WifiOff",
        };
        crate::icon::draw(p.c, icon, Rect::new(tile.x + 10., tile.y + 10., 20., 20.), 2., if online.is_some() { Color::hex(0xffffff) } else { k.muted });
        let (title, sub) = match online {
            Some(i) => (
                format!("Conectado por {} ({})", if i.wireless { "Wi-Fi" } else { "cable" }, i.name),
                format!("Dirección {}", i.ipv4.join(", ")),
            ),
            None => ("Sin conexión a internet".to_string(), "Conecta un cable de red: la configuración es automática (DHCP).".to_string()),
        };
        p.text(card.x + 70., card.y + 32., &title, 14.5, 600., k.fg);
        let fitted = ellipsis(p.t, &sub, cw - 86., 12.5, 400.);
        p.text(card.x + 70., card.y + 51., &fitted, 12.5, 400., k.muted);
        let mut y = y0 + 86.;
        let wifi = self.sys.interfaces.iter().any(|i| i.wireless);
        let r = Rect::new(x0, y, cw, 72.);
        row(
            p,
            r,
            if wifi { "Wifi" } else { "WifiOff" },
            "Wi-Fi",
            if wifi { "Adaptador detectado. Conectar a redes inalámbricas llegará con el servicio de Wi-Fi." } else { "Este equipo no tiene adaptador Wi-Fi." },
            !wifi,
        );
        y += 86.;
        p.label(x0, y + 12., "Interfaces");
        y += 24.;
        let n = self.sys.interfaces.len().max(1);
        let list = Rect::new(x0, y, cw, n as f32 * 58.);
        p.c.fill_rounded(list, 16., k.card);
        if self.sys.interfaces.is_empty() {
            p.text(x0 + 16., y + 34., "No se encontraron interfaces de red.", 13., 400., k.muted);
        }
        for (i, iface) in self.sys.interfaces.iter().enumerate() {
            let ry = y + i as f32 * 58.;
            if i > 0 {
                p.c.fill_rect(Rect::new(x0 + 16., ry, cw - 32., 1.), k.line);
            }
            let dot = if iface.up { Color::hex(0x1fa971) } else { k.line_strong };
            p.c.fill_circle(x0 + 22., ry + 29., 5., dot);
            p.text(x0 + 38., ry + 25., &iface.name, 14., 600., k.fg);
            let kind = if iface.wireless { "Wi-Fi" } else { "Cable" };
            p.text(x0 + 38., ry + 43., &format!("{kind} · {}", iface.mac), 12., 400., k.muted);
            let state = if !iface.up {
                "Desconectada".to_string()
            } else if iface.ipv4.is_empty() {
                "Sin dirección".to_string()
            } else {
                iface.ipv4.join(", ")
            };
            p.text_r(x0 + cw - 16., ry + 34., &state, 13., 500., if iface.up { k.fg } else { k.muted });
        }
        y + list.h + 12.
    }

    fn paint_appearance(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        // Vista previa arriba (`order-1` en columnas estrechas).
        p.text(x0, y0 + 12., "Vista previa", 13., 600., k.fg);
        let pw = cw.min(420.);
        let preview = Rect::new(x0, y0 + 24., pw, pw * 10. / 16.);
        self.mini_desktop(p, preview);
        let caption = format!(
            "{} · {} · {}",
            self.prefs.mode.label(),
            prefs::label(&prefs::ACCENT_LABELS, &self.prefs.accent),
            prefs::label(&prefs::WALLPAPERS, &self.prefs.wallpaper)
        );
        p.text(x0, preview.y + preview.h + 22., &caption, 12., 400., k.muted);
        let mut y = preview.y + preview.h + 46.;

        // Modo.
        p.text(x0, y + 12., "Modo", 13., 600., k.fg);
        y += 24.;
        let opts: Vec<(Action, &str, Option<&str>, bool)> = Mode::ALL
            .iter()
            .map(|(m, _, l)| {
                let icon = match m {
                    Mode::Light => "Sun",
                    Mode::Dark => "Moon",
                    Mode::Auto => "SunMoon",
                };
                (Action::Mode(*m), *l, Some(icon), self.prefs.mode == *m)
            })
            .collect();
        self.segmented(p, x0, y, cw.min(420.), &opts);
        if self.prefs.mode == Mode::Auto {
            p.text(x0, y + 58., "Claro de 7:00 a 19:00 y oscuro el resto del día.", 12., 400., k.muted);
            y += 18.;
        }
        y += 60.;

        // Color de acento.
        group_title(p, x0, y, cw, "Color de acento", prefs::label(&prefs::ACCENT_LABELS, &self.prefs.accent));
        y += 26.;
        for (i, a) in Accent::ALL.iter().enumerate() {
            let cx = x0 + 18. + i as f32 * 46.;
            let cy = y + 18.;
            let col: Color = a.rgb().into();
            let on = self.prefs.accent == a.id();
            if on {
                p.c.fill_circle(cx, cy, 23., col);
                p.c.fill_circle(cx, cy, 21., k.bg);
            }
            p.c.fill_circle(cx, cy, 18., col);
            if on {
                crate::icon::draw(p.c, "Check", Rect::new(cx - 8.5, cy - 8.5, 17., 17.), 3., Color::hex(0xffffff));
            }
            self.widgets.push((Rect::new(cx - 22., cy - 22., 44., 44.), Action::Accent(a.id())));
        }
        y += 58.;

        // Fondo de escritorio.
        group_title(p, x0, y, cw, "Fondo de escritorio", prefs::label(&prefs::WALLPAPERS, &self.prefs.wallpaper));
        y += 26.;
        let gap = 10.;
        let tw = ((cw - gap * 3.) / 4.).floor();
        let th = (tw * 10. / 16.).floor();
        for (i, (id, _)) in prefs::WALLPAPERS.iter().enumerate() {
            let r = Rect::new(x0 + i as f32 * (tw + gap), y, tw, th);
            let on = self.prefs.wallpaper == *id;
            if on {
                p.c.fill_rounded(Rect::new(r.x - 4., r.y - 4., r.w + 8., r.h + 8.), 15., k.accent);
                p.c.fill_rounded(Rect::new(r.x - 2., r.y - 2., r.w + 4., r.h + 4.), 13., k.bg);
            }
            let thumb = self.thumb(id, tw as u32, th as u32);
            p.c.draw_canvas(thumb, r.x as i32, r.y as i32);
            p.c.stroke_rounded(r, 11., 1., k.line);
            self.widgets.push((r, Action::Wallpaper(id)));
        }
        y += th + 22.;

        // Transparencia.
        group_title(p, x0, y, cw, "Transparencia de ventanas", &format!("{} %", self.prefs.transparency));
        y += 26.;
        let track = Rect::new(x0 + 10., y + 10., cw.min(420.) - 20., 6.);
        p.c.fill_rounded(track, 3., k.track);
        let fill = track.w * self.prefs.transparency as f32 / 100.;
        p.c.fill_rounded(Rect::new(track.x, track.y, fill.max(6.), 6.), 3., k.accent);
        p.c.fill_circle(track.x + fill, track.y + 3., 10., Color::hex(0xffffff));
        p.c.stroke_rounded(Rect::new(track.x + fill - 10., track.y - 7., 20., 20.), 10., 1., k.line_strong);
        self.widgets.push((Rect::new(x0, y - 4., cw.min(420.), 34.), Action::Transparency(track)));
        y += 46.;

        // Panel y dock.
        p.text(x0, y + 12., "Panel y dock", 13., 600., k.fg);
        y += 24.;
        let gap = 10.;
        let dw = ((cw - gap * 2.) / 3.).floor();
        for (i, (id, label, _)) in prefs::DOCKS.iter().enumerate() {
            let r = Rect::new(x0 + i as f32 * (dw + gap), y, dw, 92.);
            let on = self.prefs.dock == *id;
            p.c.fill_rounded(r, 16., if on { k.accent_soft } else { k.card });
            p.c.stroke_rounded(r, 16., if on { 2. } else { 1. }, if on { k.accent } else { k.line });
            dock_glyph(p.c, id, r.x + r.w / 2. - 27., r.y + 14., if on { k.accent_text } else { k.muted });
            p.text_c(r.x + r.w / 2., r.y + 74., label, 12.5, 600., k.fg);
            self.widgets.push((r, Action::Dock(id)));
        }
        y += 104.;
        let (_, _, hint) = prefs::DOCKS.iter().find(|d| d.0 == self.prefs.dock).unwrap_or(&prefs::DOCKS[0]);
        p.wrap(x0, y + 4., cw, &format!("{hint}. Se aplica al momento."), 12., k.muted, 16.);
        y += 30.;

        // Movimiento (no está en el prototipo de Ajustes, sí en la instalación).
        let r = Rect::new(x0, y, cw, 72.);
        row(p, r, "Sparkles", "Reducir movimiento", "Menos animaciones en ventanas, dock e islas.", !self.prefs.reduced_motion);
        toggle(p.c, Rect::new(r.x + r.w - 60., r.y + 24., 44., 24.), self.prefs.reduced_motion, k);
        self.widgets.push((r, Action::ReducedMotion));
        y + 84.
    }

    fn thumb(&mut self, id: &str, w: u32, h: u32) -> &Canvas {
        if let Some(i) = self.thumbs.iter().position(|t| t.0 == id && t.1 == w && t.2 == h) {
            return &self.thumbs[i].3;
        }
        let mut c = Canvas::new(w as usize, h as usize);
        crate::desktop_render::draw_wallpaper(&mut c, crate::desktop_render::wallpaper(id));
        c.mask_rounded(Rect::new(0., 0., w as f32, h as f32), 11., 1.);
        self.thumbs.retain(|t| t.0 != id);
        self.thumbs.push((id.to_string(), w, h, c));
        &self.thumbs.last().unwrap().3
    }

    /// `MiniDesktop`: fondo, panel, ventana y dock según las preferencias.
    fn mini_desktop(&mut self, p: &mut P, r: Rect) {
        let k = p.k;
        let mut c = Canvas::new(r.w as usize, r.h as usize);
        crate::desktop_render::draw_wallpaper(&mut c, crate::desktop_render::wallpaper(&self.prefs.wallpaper));
        let (w, h) = (r.w, r.h);
        let glass = k.surface;
        let dots = [0x4a86f5, 0x1fa971, 0xe8763a, 0xb46cf2, 0xd65ab0];
        if self.prefs.dock != "barra" {
            c.fill_rect(Rect::new(0., 0., w, 15.), glass);
            crate::topbar::draw_cairn_mark(&mut c, Rect::new(6., 3., 9., 9.), 1.);
            c.fill_rounded(Rect::new(w - 30., 6., 22., 3.), 1.5, k.muted);
        }
        let win = Rect::new(w * 0.24, h * 0.24, w * 0.58, h * 0.46);
        c.fill_rounded(win, 12., glass);
        c.fill_circle(win.x + 13., win.y + 13., 3., k.line_strong);
        c.fill_circle(win.x + 23., win.y + 13., 3., k.line_strong);
        c.fill_rounded(Rect::new(win.x + 10., win.y + 24., win.w * 0.4, 6.), 3., k.fg.with_alpha(0.85));
        c.fill_rounded(Rect::new(win.x + 10., win.y + 36., win.w * 0.8, 4.), 2., k.muted.with_alpha(0.6));
        c.fill_rounded(Rect::new(win.x + 10., win.y + 46., win.w * 0.6, 4.), 2., k.muted.with_alpha(0.6));
        c.fill_rounded(Rect::new(win.x + win.w - 54., win.y + win.h - 23., 44., 13.), 5., k.accent);
        let dot_row = |c: &mut Canvas, x: f32, y: f32, vertical: bool| {
            for (i, col) in dots.iter().enumerate() {
                let o = i as f32 * 16.;
                let (dx, dy) = if vertical { (x, y + o) } else { (x + o, y) };
                c.fill_rounded(Rect::new(dx, dy, 11., 11.), 4., Color::hex(*col));
            }
        };
        match self.prefs.dock.as_str() {
            "barra" => {
                c.fill_rect(Rect::new(0., h - 21., w, 21.), glass);
                crate::topbar::draw_cairn_mark(&mut c, Rect::new(7., h - 16., 10., 10.), 1.);
                dot_row(&mut c, w / 2. - 38., h - 16., false);
                c.fill_rounded(Rect::new(w - 26., h - 12., 18., 3.), 1.5, k.muted);
            }
            "lateral" => {
                let d = Rect::new(8., h / 2. - 45., 21., 90.);
                c.fill_rounded(d, 9., glass);
                dot_row(&mut c, d.x + 5., d.y + 8., true);
            }
            _ => {
                let d = Rect::new(w / 2. - 45., h - 29., 90., 21.);
                c.fill_rounded(d, 9., glass);
                dot_row(&mut c, d.x + 6., d.y + 5., false);
            }
        }
        c.mask_rounded(Rect::new(0., 0., w, h), 16., 1.);
        p.c.drop_shadow(r, 16., crate::paint::Shadow { offset_x: 0., offset_y: 22., blur: 44., spread: -24., color: Color::hex(0x080a28).with_alpha(0.6) });
        p.c.draw_canvas(&c, r.x as i32, r.y as i32);
        p.c.stroke_rounded(r, 16., 1., k.line);
    }

    fn paint_language(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let two = cw >= 520.;
        let colw = if two { (cw - 20.) / 2. } else { cw };
        let cell = |i: usize| -> (f32, f32) {
            if two { (x0 + (i % 2) as f32 * (colw + 20.), y0 + (i / 2) as f32 * 82.) } else { (x0, y0 + i as f32 * 82.) }
        };
        // El idioma es fijo por ahora: se muestra tal cual.
        let (x, y) = cell(0);
        p.label(x, y + 12., "Idioma del sistema");
        readonly(p, Rect::new(x, y + 22., colw, 44.), "Languages", "Español");
        let (x, y) = cell(1);
        p.label(x, y + 12., "Zona horaria");
        let r = Rect::new(x, y + 22., colw, 44.);
        p.c.fill_rounded(r, 12., k.card);
        p.c.stroke_rounded(r, 12., 1., if self.zone_menu { k.accent } else { k.line_strong });
        crate::icon::draw(p.c, "MapPin", Rect::new(r.x + 14., r.y + 13., 18., 18.), 2., k.accent_text);
        let name = ellipsis(p.t, &crate::timezones::city(&self.sys.timezone), r.w - 78., 14.5, 500.);
        p.text(r.x + 42., r.y + 28., &name, 14.5, 500., k.fg);
        crate::icon::draw(p.c, "ChevronDown", Rect::new(r.x + r.w - 30., r.y + 14., 16., 16.), 2., k.muted);
        self.widgets.push((r, Action::ZoneMenu));
        self.zone_anchor = Some(r);
        let (x, y) = cell(2);
        p.label(x, y + 12., "Distribución de teclado");
        let r = Rect::new(x, y + 22., colw, 44.);
        p.c.fill_rounded(r, 12., k.card);
        p.c.stroke_rounded(r, 12., 1., if self.keyboard_menu { k.accent } else { k.line_strong });
        crate::icon::draw(p.c, "Keyboard", Rect::new(r.x + 14., r.y + 13., 18., 18.), 2., k.accent_text);
        p.text(r.x + 42., r.y + 28., prefs::label(&prefs::KEYBOARDS, &self.prefs.keyboard), 14.5, 500., k.fg);
        crate::icon::draw(p.c, "ChevronDown", Rect::new(r.x + r.w - 30., r.y + 14., 16., 16.), 2., k.muted);
        self.widgets.push((r, Action::KeyboardMenu));
        self.menu_anchor = Some(r);
        let (x, y) = cell(3);
        p.label(x, y + 12., "Formato horario");
        let opts = [
            (Action::Clock(true), "24 horas", None, self.prefs.clock_24h),
            (Action::Clock(false), "12 horas", None, !self.prefs.clock_24h),
        ];
        self.segmented(p, x, y + 22., colw, &opts);
        let mut y = cell(3).1 + 86.;
        // Muestra real con la hora local.
        let card = Rect::new(x0, y, cw, 76.);
        p.c.fill_rounded(card, 16., k.card);
        let tile = Rect::new(card.x + 16., card.y + 16., 44., 44.);
        p.c.fill_rounded(tile, 13., k.accent_soft);
        crate::icon::draw(p.c, "Clock", Rect::new(tile.x + 11., tile.y + 11., 22., 22.), 2., k.accent_text);
        p.text(card.x + 76., card.y + 31., "Así verás la fecha y la hora", 12., 600., k.muted);
        let now = crate::clock::local_time();
        let time = crate::clock::strings(now, self.prefs.clock_24h).0;
        let mut date = crate::clock::long_date(now);
        if let Some(first) = date.get(0..1) {
            date = first.to_uppercase() + &date[1..];
        }
        let sample = ellipsis(p.t, &format!("{date} · {time}"), cw - 92., 18., 600.);
        p.text(card.x + 76., card.y + 55., &sample, 18., 600., k.fg);
        y += 92.;
        let note = match &self.message {
            Some(error) => error.as_str(),
            None => "La zona y el formato de hora cambian al momento; el teclado, al volver a iniciar sesión. Por ahora Cairn solo está en español.",
        };
        p.wrap(x0, y + 4., cw, note, 12.5, k.muted, 17.);
        y + 40.
    }

    /// Zonas horarias con buscador: ciudad, país, hora actual y desfase.
    fn paint_zone_menu(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let Some(anchor) = self.zone_anchor else { return };
        let width = anchor.w.max(380.).min(w - 24.);
        let x = (anchor.x + anchor.w - width).max(12.);
        let top = anchor.y + anchor.h + 6.;
        let head = 54.;
        let rows = (((h - 14. - top - head - 6.) / ZONE_ROW).floor() as usize).clamp(1, 8);
        let r = Rect::new(x, top, width, head + rows as f32 * ZONE_ROW + 6.);
        p.c.drop_shadow(r, 14., crate::paint::Shadow { offset_x: 0., offset_y: 18., blur: 36., spread: -12., color: Color::hex(0x000000).with_alpha(0.45) });
        p.c.fill_rounded(r, 14., k.menu);
        p.c.stroke_rounded(r, 14., 1., k.line_strong);
        // Todo el menú recibe el clic: nada pasa a los controles de debajo.
        self.widgets.push((r, Action::Focus(Field::Zone)));
        field(p, Rect::new(r.x + 8., r.y + 8., r.w - 16., 38.), "Search", &self.zone_query, "Buscar ciudad o país", true);

        let found: Vec<crate::timezones::Zone> = self.zone_matches().into_iter().cloned().collect();
        let max = found.len().saturating_sub(rows);
        self.zone_scroll = self.zone_scroll.min(max as f32 * ZONE_ROW);
        let first = (self.zone_scroll / ZONE_ROW).round() as usize;
        if found.is_empty() {
            p.text_c(r.x + r.w / 2., r.y + head + 27., "No hay ninguna ciudad ni país con ese nombre.", 13., 500., k.muted);
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        for (i, zone) in found.iter().skip(first).take(rows).enumerate() {
            let it = Rect::new(r.x + 6., r.y + head + i as f32 * ZONE_ROW, r.w - 18., ZONE_ROW - 2.);
            let on = zone.id == self.sys.timezone;
            let hovered = self.hover.and_then(|h| self.widgets.get(h)).is_some_and(|(_, a)| matches!(a, Action::Zone(id) if *id == zone.id));
            if on {
                p.c.fill_rounded(it, 9., k.accent_soft);
            } else if hovered {
                p.c.fill_rounded(it, 9., k.card_hover);
            }
            let minutes = (now + zone.offset as i64).rem_euclid(86_400) / 60;
            let local = crate::clock::LocalTime { hour: (minutes / 60) as u32, minute: (minutes % 60) as u32, day: 1, month: 1, ..Default::default() };
            let time = crate::clock::strings(local, self.prefs.clock_24h).0;
            let offset = crate::timezones::offset_label(zone.offset);
            let right = it.x + it.w - 12.;
            let side = p.t.measure(&time, style(13.5, 600., k.fg)).max(p.t.measure(&offset, style(11.5, 400., k.muted)));
            p.text_r(right, it.y + 18., &time, 13.5, 600., k.fg);
            p.text_r(right, it.y + 34., &offset, 11.5, 400., k.muted);
            let room = it.w - side - 40.;
            let city = ellipsis(p.t, &zone.city, room, 13.5, 600.);
            p.text(it.x + 12., it.y + 18., &city, 13.5, 600., if on { k.accent_text } else { k.fg });
            let country = ellipsis(p.t, &zone.country, room, 11.5, 400.);
            p.text(it.x + 12., it.y + 34., &country, 11.5, 400., k.muted);
            self.widgets.push((it, Action::Zone(zone.id.clone())));
        }
        if max > 0 {
            let track = rows as f32 * ZONE_ROW - 4.;
            let bar = (track * rows as f32 / found.len() as f32).max(28.);
            let y = r.y + head + (track - bar) * first as f32 / max as f32;
            p.c.fill_rounded(Rect::new(r.x + r.w - 9., y, 4., bar), 2., k.line_strong);
        }
    }

    fn paint_keyboard_menu(&mut self, p: &mut P) {
        let k = p.k;
        let Some(anchor) = self.menu_anchor else { return };
        let r = Rect::new(anchor.x, anchor.y + anchor.h + 6., anchor.w, prefs::KEYBOARDS.len() as f32 * 38. + 12.);
        p.c.drop_shadow(r, 14., crate::paint::Shadow { offset_x: 0., offset_y: 18., blur: 36., spread: -12., color: Color::hex(0x000000).with_alpha(0.45) });
        p.c.fill_rounded(r, 14., k.menu);
        p.c.stroke_rounded(r, 14., 1., k.line_strong);
        for (i, (id, label)) in prefs::KEYBOARDS.iter().enumerate() {
            let it = Rect::new(r.x + 6., r.y + 6. + i as f32 * 38., r.w - 12., 36.);
            let on = self.prefs.keyboard == *id;
            let hovered = self.hover.and_then(|h| self.widgets.get(h)).is_some_and(|(_, a)| *a == Action::Keyboard(id));
            if on {
                p.c.fill_rounded(it, 9., k.accent_soft);
            } else if hovered {
                p.c.fill_rounded(it, 9., k.card_hover);
            }
            p.text(it.x + 12., it.y + 23., label, 13.5, if on { 600. } else { 500. }, k.fg);
            if on {
                crate::icon::draw(p.c, "Check", Rect::new(it.x + it.w - 28., it.y + 10., 16., 16.), 2.6, k.accent_text);
            }
            self.widgets.push((it, Action::Keyboard(id)));
        }
    }

    fn paint_apps(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let r = Rect::new(x0, y0, cw, 44.);
        field(p, r, "Search", &self.package_query, "Buscar en los paquetes instalados", self.focus == Some(Field::Packages));
        self.widgets.push((r, Action::Focus(Field::Packages)));
        let q = norm(self.package_query.trim());
        let list: Vec<&Package> = self
            .sys
            .packages
            .iter()
            .filter(|pk| q.is_empty() || norm(&format!("{} {}", pk.name, pk.desc)).contains(&q))
            .collect();
        let total: u64 = self.sys.packages.iter().map(|p| p.bytes).sum();
        let summary = format!("{} de {} paquetes · {} en total", list.len(), self.sys.packages.len(), fmt_bytes(total));
        p.text(x0, y0 + 70., &summary, 12.5, 400., k.muted);
        let mut y = y0 + 84.;
        if self.sys.packages.is_empty() {
            let card = Rect::new(x0, y, cw, 90.);
            p.c.fill_rounded(card, 16., k.card);
            p.text_c(x0 + cw / 2., y + 40., "No se pudo leer la base de pacman", 14., 600., k.fg);
            p.text_c(x0 + cw / 2., y + 62., "/var/lib/pacman/local no está disponible.", 12.5, 400., k.muted);
            return y + 100.;
        }
        let card = Rect::new(x0, y, cw, list.len().max(1) as f32 * 56.);
        p.c.fill_rounded(card, 16., k.card);
        if list.is_empty() {
            p.text_c(x0 + cw / 2., y + 34., "No hay paquetes que coincidan", 13.5, 600., k.muted);
        }
        for (i, pk) in list.iter().enumerate() {
            let ry = y + i as f32 * 56.;
            // Solo se dibujan las filas visibles: la lista puede tener cientos.
            if ry + 56. < 0. || ry > self.view_h + 120. {
                continue;
            }
            if i > 0 {
                p.c.fill_rect(Rect::new(x0 + 16., ry, cw - 32., 1.), k.line);
            }
            let tile = Rect::new(x0 + 14., ry + 10., 36., 36.);
            p.c.fill_rounded(tile, 10., k.accent_soft);
            crate::icon::draw(p.c, "Box", Rect::new(tile.x + 9., tile.y + 9., 18., 18.), 2., k.accent_text);
            let size = fmt_bytes(pk.bytes);
            let sw = p.t.measure(&size, style(12.5, 500., k.muted));
            let name = ellipsis(p.t, &format!("{}  {}", pk.name, pk.version), cw - 90. - sw, 14., 600.);
            p.text(x0 + 62., ry + 25., &name, 14., 600., k.fg);
            let desc = ellipsis(p.t, &pk.desc, cw - 90. - sw, 12., 400.);
            p.text(x0 + 62., ry + 43., &desc, 12., 400., k.muted);
            p.text_r(x0 + cw - 16., ry + 33., &size, 12.5, 500., k.muted);
        }
        y += card.h + 12.;
        p.wrap(x0, y + 4., cw, "Para instalar o quitar aplicaciones usa pacman en la Terminal. La tienda llegará más adelante.", 12., k.muted, 16.);
        y + 30.
    }

    fn paint_storage(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let d = self.sys.disk.clone();
        let used = d.total.saturating_sub(d.free);
        let card = Rect::new(x0, y0, cw, 170.);
        p.c.fill_rounded(card, 16., k.card);
        let big = format!("{:.1} GB", used as f64 / 1e9);
        let end = p.text(x0 + 20., y0 + 46., &big, 28., 700., k.fg);
        p.text(end + 8., y0 + 46., &format!("de {:.0} GB", d.total as f64 / 1e9), 14., 500., k.muted);
        p.text_r(x0 + cw - 20., y0 + 44., &format!("{} libres", fmt_bytes(d.free)), 12.5, 400., k.muted);
        let other = if d.measured { used.saturating_sub(d.system + d.home + d.trash) } else { 0 };
        let parts = [
            ("Sistema y aplicaciones", d.system, Color::hex(0x7d83a8)),
            ("Tus archivos", d.home, Color::hex(0x1fa971)),
            ("Papelera", d.trash, Color::hex(0xe5565f)),
            ("Otros", other, k.accent),
        ];
        let bar = Rect::new(x0 + 20., y0 + 64., cw - 40., 12.);
        p.c.fill_rounded(bar, 6., k.track);
        let mut bx = bar.x;
        let mut seg = Canvas::new(p.c.width, p.c.height);
        for (_, v, col) in parts {
            if d.total == 0 {
                break;
            }
            let wpx = (bar.w * v as f32 / d.total as f32).max(if v > 0 { 3. } else { 0. });
            seg.fill_rect(Rect::new(bx, bar.y, wpx, bar.h), col);
            bx += wpx + if v > 0 { 2. } else { 0. };
        }
        seg.mask_rounded(bar, 6., 1.);
        p.c.draw_canvas(&seg, 0, 0);
        let colw = (cw - 40.) / 2.;
        for (i, (name, v, col)) in parts.iter().enumerate() {
            let lx = x0 + 20. + (i % 2) as f32 * colw;
            let ly = y0 + 104. + (i / 2) as f32 * 26.;
            p.c.fill_circle(lx + 5., ly - 4., 5., *col);
            p.text(lx + 18., ly, name, 13., 500., k.fg);
            let value = if d.measured || i == 0 { fmt_bytes(*v) } else { "Midiendo…".into() };
            p.text_r(lx + colw - 16., ly, &value, 13., 500., k.muted);
        }
        let mut y = y0 + 184.;
        let r = Rect::new(x0, y, cw, 72.);
        let desc = if !d.measured {
            "Midiendo…".to_string()
        } else if d.trash_items > 0 {
            format!("{} elemento{} · {}", d.trash_items, if d.trash_items == 1 { "" } else { "s" }, fmt_bytes(d.trash))
        } else {
            "La papelera está vacía".to_string()
        };
        row(p, r, "Trash2", "Papelera", &desc, d.trash_items == 0);
        let b = Rect::new(r.x + r.w - 92., r.y + 18., 76., 36.);
        button(p, b, "Vaciar", d.trash_items > 0);
        if d.trash_items > 0 {
            self.widgets.push((b, Action::EmptyTrash));
        }
        y += 84.;
        if let Some(m) = &self.message {
            p.text(x0, y + 8., m, 12.5, 500., k.accent_text);
            y += 24.;
        }
        p.wrap(x0, y + 4., cw, "Cifras reales del disco raíz. «Sistema y aplicaciones» suma los paquetes instalados con pacman.", 12., k.muted, 16.);
        y + 30.
    }

    fn paint_privacy(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let rows: [(&str, &str, String, bool); 4] = [
            (
                "RefreshCw",
                "Actualizaciones",
                "Del repositorio [cairn] con «pacman -Syu». Núcleo con arranque A/B y vuelta atrás si falla.".into(),
                true,
            ),
            (
                "ShieldCheck",
                "Paquetes firmados",
                if self.sys.signed_repo { "pacman exige la firma de cada paquete y de la base de datos." } else { "pacman no exige firmas: revisa /etc/pacman.conf." }.into(),
                self.sys.signed_repo,
            ),
            ("Activity", "Sin telemetría", "Cairn no envía datos de uso. No hay nada que activar.".into(), true),
            (
                "Lock",
                "Cifrado de almacenamiento",
                if self.sys.encrypted { "El disco está cifrado." } else { "El disco no está cifrado. Se elige al instalar." }.into(),
                self.sys.encrypted,
            ),
        ];
        let mut y = y0;
        for (icon, title, desc, on) in rows {
            let lines = if p.t.measure(&desc, style(12.5, 400., k.muted)) > cw - 170. { 2. } else { 1. };
            let r = Rect::new(x0, y, cw, 56. + lines * 17.);
            row(p, r, icon, title, &desc, !on);
            let label = if on { "Activo" } else { "No" };
            let bw = p.t.measure(label, style(12., 600., k.fg)) + 22.;
            let pill = Rect::new(r.x + r.w - bw - 16., r.y + r.h / 2. - 12., bw, 24.);
            p.c.fill_rounded(pill, 12., if on { k.accent_soft } else { k.track });
            p.text_c(pill.x + bw / 2., pill.y + 16.5, label, 12., 600., if on { k.accent_text } else { k.muted });
            y += r.h + 12.;
        }
        p.wrap(x0, y + 4., cw, "Estado real de este equipo. Los permisos por aplicación y el aislamiento llegarán con el portal de Cairn.", 12., k.muted, 16.);
        y + 30.
    }

    fn paint_shortcuts(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let groups: [(&str, &[(&str, &[&str])]); 3] = [
            (
                "Ventanas",
                &[
                    ("Cambiar de ventana", &["Super", "Tab"]),
                    ("Cerrar menús y el lanzador", &["Esc"]),
                ],
            ),
            (
                "Espacios de trabajo",
                &[
                    ("Espacio anterior · siguiente", &["Ctrl", "Alt", "← / →"]),
                    ("Llevar la ventana al espacio vecino", &["Ctrl", "Alt", "Mayús", "← / →"]),
                ],
            ),
            (
                "Sistema",
                &[
                    ("Cambiar a la consola 1–12", &["Ctrl", "Alt", "F1–F12"]),
                    ("Cerrar la sesión", &["Super", "Q"]),
                ],
            ),
        ];
        let mut y = y0;
        for (g, rows) in groups {
            let card = Rect::new(x0, y, cw, 34. + rows.len() as f32 * 44.);
            p.c.fill_rounded(card, 16., k.card);
            p.spaced(x0 + 16., y + 24., &g.to_uppercase(), 11., 700., k.muted, 0.6);
            for (i, (label, keys)) in rows.iter().enumerate() {
                let ry = y + 34. + i as f32 * 44.;
                if i > 0 {
                    p.c.fill_rect(Rect::new(x0 + 16., ry, cw - 32., 1.), k.line);
                }
                p.text(x0 + 16., ry + 27., label, 13.5, 500., k.fg);
                let mut kx = x0 + cw - 16.;
                for key in keys.iter().rev() {
                    let kw = p.t.measure(key, style(11.5, 600., k.fg)) + 14.;
                    kx -= kw.max(24.);
                    let kr = Rect::new(kx, ry + 10., kw.max(24.), 24.);
                    p.c.fill_rounded(Rect::new(kr.x, kr.y + 1., kr.w, kr.h), 6., k.line_strong);
                    p.c.fill_rounded(kr, 6., k.card_solid);
                    p.c.stroke_rounded(kr, 6., 1., k.line_strong);
                    p.text_c(kr.x + kr.w / 2., kr.y + 16.5, key, 11.5, 600., k.fg);
                    kx -= 4.;
                }
            }
            y += card.h + 14.;
        }
        y
    }

    fn paint_about(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let card = Rect::new(x0, y0, cw, 200.);
        p.c.fill_rounded(card, 16., k.card);
        let cx = x0 + cw / 2.;
        let icon = Rect::new(cx - 42., y0 + 24., 84., 84.);
        let top = k.accent.mix(Color::hex(0xffffff), 0.7);
        p.c.fill_rounded_with(icon, 24., |t| top.mix(k.accent, 1. - t));
        crate::topbar::draw_cairn_mark(p.c, Rect::new(icon.x + 20., icon.y + 20., 44., 44.), 1.);
        p.text_c(cx, y0 + 142., "Cairn OS", 26., 700., k.fg);
        p.text_c(cx, y0 + 168., "Tu sistema. Tus reglas.", 14., 600., k.accent_text);
        let mut y = y0 + 214.;
        let rows = [
            ("Versión", self.sys.version.clone()),
            ("Núcleo", format!("Linux {}", self.sys.kernel)),
            ("Equipo", self.sys.host.clone()),
            ("Procesador", self.sys.cpu.clone()),
            ("Memoria", format!("{:.1} GB", self.sys.memory as f64 / 1073741824.)),
            ("Disco", format!("{:.0} GB", self.sys.disk.total as f64 / 1e9)),
        ];
        y = kv_card(p, x0, y, cw, None, &rows);
        let p_ = &self.prefs;
        let digest = [
            ("Teclado", prefs::label(&prefs::KEYBOARDS, &p_.keyboard).to_string()),
            ("Hora", if p_.clock_24h { "24 horas".into() } else { "12 horas".into() }),
            ("Apariencia", format!("{} · {}", p_.mode.label(), prefs::label(&prefs::ACCENT_LABELS, &p_.accent))),
            ("Fondo", prefs::label(&prefs::WALLPAPERS, &p_.wallpaper).into()),
            ("Panel y dock", prefs::DOCKS.iter().find(|d| d.0 == p_.dock).map_or("", |d| d.1).into()),
            ("Transparencia", format!("{} %", p_.transparency)),
        ];
        kv_card(p, x0, y + 14., cw, Some("Tu configuración"), &digest)
    }

    fn segmented(&mut self, p: &mut P, x: f32, y: f32, w: f32, opts: &[(Action, &str, Option<&str>, bool)]) {
        let k = p.k;
        let r = Rect::new(x, y, w, 44.);
        p.c.fill_rounded(r, 12., k.track);
        let n = opts.len() as f32;
        let sw = (w - 8.) / n;
        for (i, (a, label, icon, on)) in opts.iter().enumerate() {
            let s = Rect::new(x + 4. + i as f32 * sw, y + 4., sw, 36.);
            if *on {
                p.c.drop_shadow(s, 9., crate::paint::Shadow { offset_x: 0., offset_y: 1., blur: 3., spread: 0., color: Color::hex(0x000000).with_alpha(0.18) });
                p.c.fill_rounded(s, 9., k.card_solid);
            }
            let tw = p.t.measure(label, style(13.5, 600., k.fg)) + if icon.is_some() { 22. } else { 0. };
            let mut tx = s.x + (s.w - tw) / 2.;
            let col = if *on { k.fg } else { k.muted };
            if let Some(ic) = icon {
                crate::icon::draw(p.c, ic, Rect::new(tx, s.y + 10., 16., 16.), 2., col);
                tx += 22.;
            }
            p.text(tx, s.y + 23., label, 13.5, 600., col);
            self.widgets.push((s, a.clone()));
        }
    }
}

// ── Piezas de dibujo ─────────────────────────────────────────────────────────

/// Colores resueltos del tema para dibujar.
pub struct Kit {
    pub(crate) fg: Color,
    pub(crate) muted: Color,
    pub(crate) accent: Color,
    pub(crate) accent_soft: Color,
    pub(crate) accent_text: Color,
    pub(crate) card: Color,
    pub(crate) card_hover: Color,
    /// Tarjeta opaca (teclas, segmento activo).
    pub(crate) card_solid: Color,
    pub(crate) line: Color,
    pub(crate) line_strong: Color,
    pub(crate) track: Color,
    pub(crate) side: Color,
    pub(crate) menu: Color,
    pub(crate) surface: Color,
    pub(crate) bg: Color,
    pub(crate) hover: Color,
}

impl Kit {
    pub(crate) fn new(t: &ThemeTokens) -> Self {
        let bg = crate::decoration::opaque(t);
        let card: Color = t.card.into();
        // `--side` del prototipo, translúcido sobre el vidrio de la ventana.
        let side: Color = t.side.into();
        Self {
            fg: t.text.into(),
            muted: t.muted.into(),
            accent: t.accent.into(),
            accent_soft: t.accent_soft.into(),
            accent_text: t.accent_text.into(),
            card,
            card_hover: t.card_hover.into(),
            card_solid: if t.dark { bg.mix(Color::hex(0xffffff), 0.86) } else { Color::hex(0xffffff) },
            line: t.line.into(),
            line_strong: t.line_strong.into(),
            track: t.track.into(),
            side,
            menu: {
                let pop: Color = t.pop.into();
                pop.with_alpha(1.0).mix(bg.mix(Color::hex(0xffffff), 0.94), pop.a)
            },
            surface: Color::from(t.surface).with_alpha(0.85),
            bg,
            hover: if t.dark { Color::hex(0xffffff).with_alpha(0.035) } else { Color::hex(0x000000).with_alpha(0.03) },
        }
    }
}

pub(crate) struct P<'a> {
    pub(crate) c: &'a mut Canvas,
    pub(crate) t: &'a mut dyn TextPainter,
    pub(crate) k: &'a Kit,
}

pub(crate) fn style(size: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px: size, weight, display: weight >= 700., color }
}

impl P<'_> {
    pub(crate) fn text(&mut self, x: f32, y: f32, s: &str, size: f32, weight: f32, color: Color) -> f32 {
        x + self.t.draw(self.c, x, y, s, style(size, weight, color))
    }
    pub(crate) fn text_c(&mut self, cx: f32, y: f32, s: &str, size: f32, weight: f32, color: Color) {
        let w = self.t.measure(s, style(size, weight, color));
        self.text(cx - w / 2., y, s, size, weight, color);
    }
    pub(crate) fn text_r(&mut self, rx: f32, y: f32, s: &str, size: f32, weight: f32, color: Color) {
        let w = self.t.measure(s, style(size, weight, color));
        self.text(rx - w, y, s, size, weight, color);
    }
    pub(crate) fn spaced(&mut self, mut x: f32, y: f32, s: &str, size: f32, weight: f32, color: Color, gap: f32) {
        for ch in s.chars() {
            x = self.text(x, y, &ch.to_string(), size, weight, color) + gap + if ch == ' ' { size * 0.3 } else { 0. };
        }
    }
    pub(crate) fn label(&mut self, x: f32, y: f32, s: &str) {
        let fg = self.k.fg;
        self.text(x, y, s, 12.5, 600., fg);
    }
    pub(crate) fn wrap(&mut self, x: f32, y: f32, width: f32, s: &str, size: f32, color: Color, lh: f32) -> f32 {
        self.paragraph(x, y, width, s, (size, 400.), color, lh)
    }
    /// Título en negrita que puede ocupar varias líneas.
    pub(crate) fn wrap_bold(&mut self, x: f32, y: f32, width: f32, s: &str) -> f32 {
        let fg = self.k.fg;
        self.paragraph(x, y, width, s, (16., 700.), fg, 22.)
    }
    #[allow(clippy::too_many_arguments)]
    fn paragraph(&mut self, x: f32, mut y: f32, width: f32, s: &str, (size, weight): (f32, f32), color: Color, lh: f32) -> f32 {
        let st = style(size, weight, color);
        let mut line = String::new();
        for word in s.split_whitespace() {
            let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if self.t.measure(&next, st) > width && !line.is_empty() {
                self.text(x, y, &line, size, weight, color);
                y += lh;
                line = word.into();
            } else {
                line = next;
            }
        }
        self.text(x, y, &line, size, weight, color);
        y + lh
    }
}

pub(crate) fn ellipsis(t: &mut dyn TextPainter, s: &str, max: f32, size: f32, weight: f32) -> String {
    let st = style(size, weight, Color::hex(0));
    if t.measure(s, st) <= max {
        return s.to_string();
    }
    let mut chars: Vec<char> = s.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let c: String = chars.iter().collect::<String>() + "…";
        if t.measure(&c, st) <= max {
            return c;
        }
    }
    "…".into()
}

/// Deja transparente la franja superior (por debajo de la cabecera).
fn clip_top(c: &mut Canvas, rows: usize) {
    let n = (rows * c.width).min(c.data.len());
    for px in &mut c.data[..n] {
        *px = [0.; 4];
    }
}

/// `SetChip`: cuadrado redondeado con degradado del color de la sección.
fn chip(c: &mut Canvas, s: &SectionInfo, x: f32, y: f32, size: f32) {
    let base = Color::hex(s.color);
    let light = base.mix(Color::hex(0xffffff), 0.72);
    c.fill_rounded_with(Rect::new(x, y, size, size), size * 0.3, |t| light.mix(base, 1. - t));
    let g = size * 0.58;
    crate::icon::draw(c, s.icon, Rect::new(x + (size - g) / 2., y + (size - g) / 2., g, g), 2.2, Color::hex(0xffffff));
}

/// Avatar con iniciales y el color elegido.
fn avatar(p: &mut P, d: &Desktop, cx: f32, cy: f32, r: f32) {
    let base: Color = Accent::ALL.iter().find(|a| a.id() == d.avatar).map_or(Accent::Violeta, |a| *a).rgb().into();
    let light = base.mix(Color::hex(0xffffff), 0.6);
    p.c.fill_rounded_with(Rect::new(cx - r, cy - r, r * 2., r * 2.), r, |t| light.mix(base, 1. - t));
    let initials: String = d
        .name
        .split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    let initials = if initials.is_empty() { "?".to_string() } else { initials };
    let size = r * 0.76;
    p.text_c(cx, cy + size * 0.36, &initials, size, 700., Color::hex(0xffffff));
}

pub(crate) fn field(p: &mut P, r: Rect, icon: &str, value: &str, placeholder: &str, focused: bool) {
    let k = p.k;
    p.c.fill_rounded(r, 12., k.card);
    p.c.stroke_rounded(r, 12., if focused { 2. } else { 1. }, if focused { k.accent } else { k.line_strong });
    let small = r.h < 40.;
    let is = if small { 14. } else { 18. };
    crate::icon::draw(p.c, icon, Rect::new(r.x + 12., r.y + (r.h - is) / 2., is, is), 2., if small { k.muted } else { k.accent_text });
    let size = if small { 13.5 } else { 14.5 };
    let tx = r.x + if small { 34. } else { 42. };
    let base = r.y + r.h / 2. + size * 0.36;
    let max = r.x + r.w - tx - 12.;
    if value.is_empty() {
        let ph = ellipsis(p.t, placeholder, max, size, 500.);
        p.text(tx, base, &ph, size, 500., k.muted.with_alpha(0.75));
        if focused {
            p.c.fill_rect(Rect::new(tx, r.y + r.h / 2. - size * 0.6, 1.5, size * 1.2), k.accent);
        }
    } else {
        // Muestra el final si no cabe.
        let mut shown: String = value.to_string();
        while p.t.measure(&shown, style(size, 500., k.fg)) > max - 4. && !shown.is_empty() {
            shown.remove(0);
        }
        let end = p.text(tx, base, &shown, size, 500., k.fg);
        if focused {
            p.c.fill_rect(Rect::new(end + 1., r.y + r.h / 2. - size * 0.6, 1.5, size * 1.2), k.accent);
        }
    }
}

fn readonly(p: &mut P, r: Rect, icon: &str, value: &str) {
    let k = p.k;
    p.c.fill_rounded(r, 12., k.track);
    crate::icon::draw(p.c, icon, Rect::new(r.x + 14., r.y + 13., 18., 18.), 2., k.muted);
    let v = ellipsis(p.t, value, r.w - 56., 14.5, 500.);
    p.text(r.x + 42., r.y + 28., &v, 14.5, 500., k.fg);
}

/// `SettingRow`: icono en mosaico, título, descripción (hasta dos líneas).
fn row(p: &mut P, r: Rect, icon: &str, title: &str, desc: &str, off: bool) {
    let k = p.k;
    p.c.fill_rounded(r, 16., k.card);
    let tile = Rect::new(r.x + 16., r.y + (r.h - 40.) / 2., 40., 40.);
    p.c.fill_rounded(tile, 12., if off { k.track } else { k.accent_soft });
    crate::icon::draw(p.c, icon, Rect::new(tile.x + 10.5, tile.y + 10.5, 19., 19.), 2., if off { k.muted } else { k.accent_text });
    let tx = r.x + 70.;
    let maxw = r.w - 70. - 110.;
    let one = p.t.measure(desc, style(12.5, 400., k.muted)) <= maxw;
    let top = if one { r.y + r.h / 2. - 3. } else { r.y + r.h / 2. - 12. };
    p.text(tx, top, title, 14., 600., k.fg);
    p.wrap(tx, top + 19., maxw, desc, 12.5, k.muted, 17.);
}

pub(crate) fn toggle(c: &mut Canvas, r: Rect, on: bool, k: &Kit) {
    c.fill_rounded(r, r.h / 2., if on { k.accent } else { k.line_strong });
    let knob = if on { r.x + r.w - r.h / 2. } else { r.x + r.h / 2. };
    c.fill_circle(knob, r.y + r.h / 2., r.h / 2. - 3., Color::hex(0xffffff));
}

pub(crate) fn button(p: &mut P, r: Rect, label: &str, enabled: bool) {
    let k = p.k;
    p.c.fill_rounded(r, 11., if enabled { k.accent_soft } else { k.track });
    p.text_c(r.x + r.w / 2., r.y + r.h / 2. + 5., label, 13.5, 600., if enabled { k.accent_text } else { k.muted });
}

fn group_title(p: &mut P, x: f32, y: f32, w: f32, title: &str, hint: &str) {
    let k = p.k;
    p.text(x, y + 12., title, 13., 600., k.fg);
    p.text_r(x + w, y + 12., hint, 12., 500., k.muted);
}

fn kv_card(p: &mut P, x: f32, y: f32, w: f32, head: Option<&str>, rows: &[(&str, String)]) -> f32 {
    let k = p.k;
    let top = if head.is_some() { 30. } else { 4. };
    let card = Rect::new(x, y, w, top + rows.len() as f32 * 40. + 4.);
    p.c.fill_rounded(card, 16., k.card);
    if let Some(h) = head {
        p.spaced(x + 16., y + 22., &h.to_uppercase(), 11., 700., k.muted, 0.6);
    }
    for (i, (key, v)) in rows.iter().enumerate() {
        let ry = y + top + i as f32 * 40.;
        if i > 0 {
            p.c.fill_rect(Rect::new(x + 16., ry, w - 32., 1.), k.line);
        }
        p.text(x + 16., ry + 25., key, 13., 400., k.muted);
        let kw = p.t.measure(key, style(13., 400., k.muted));
        let fitted = ellipsis(p.t, v, w - kw - 56., 13., 600.);
        p.text_r(x + w - 16., ry + 25., &fitted, 13., 600., k.fg);
    }
    y + card.h
}

/// `DockGlyph` del prototipo: esquema de pantalla con panel y dock.
fn dock_glyph(c: &mut Canvas, kind: &str, x: f32, y: f32, color: Color) {
    let r = Rect::new(x, y, 54., 36.);
    c.stroke_rounded(r, 6., 1.5, color.with_alpha(0.9));
    if kind != "barra" {
        c.fill_rounded(Rect::new(x + 3., y + 3., 48., 3.), 1.5, color.with_alpha(0.45));
    }
    match kind {
        "barra" => c.fill_rounded(Rect::new(x + 1., y + 28., 52., 7.), 2., color.with_alpha(0.85)),
        "lateral" => c.fill_rounded(Rect::new(x + 4., y + 10., 5., 21.), 2., color.with_alpha(0.85)),
        _ => c.fill_rounded(Rect::new(x + 14., y + 27., 26., 5.), 2., color.with_alpha(0.85)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    fn ui() -> Settings {
        let mut sys = System::default();
        sys.user = "ana".into();
        sys.packages = vec![
            Package { name: "bash".into(), version: "5.2".into(), desc: "Intérprete".into(), bytes: 9_000_000 },
            Package { name: "pacman".into(), version: "7.0".into(), desc: "Gestor de paquetes".into(), bytes: 5_000_000 },
        ];
        sys.disk = Disk { total: 100_000_000_000, free: 60_000_000_000, system: 14_000_000, home: 2_000_000_000, trash: 0, trash_items: 0, measured: true };
        Settings::new(Desktop::default(), sys, PathBuf::from("/nonexistent"))
    }

    fn click(s: &mut Settings, a: &Action) -> Effect {
        let (r, _) = s.widgets.iter().find(|(_, b)| b == a).cloned().expect("control");
        let i = s.hit((r.x + r.w / 2.) as f64, (r.y + r.h / 2.) as f64).unwrap();
        let action = s.widgets[i].1.clone();
        s.activate(action, r.x + r.w / 2.)
    }

    #[test]
    fn appearance_controls_change_and_save_preferences() {
        let mut s = ui();
        s.paint(900, 2000, &mut NoText);
        assert_eq!(click(&mut s, &Action::Mode(Mode::Auto)), Effect::Save);
        assert_eq!(s.prefs.mode, Mode::Auto);
        s.paint(900, 2000, &mut NoText);
        click(&mut s, &Action::Accent("rosa"));
        click(&mut s, &Action::Wallpaper("noche"));
        click(&mut s, &Action::Dock("lateral"));
        assert_eq!((s.prefs.accent.as_str(), s.prefs.wallpaper.as_str(), s.prefs.dock.as_str()), ("rosa", "noche", "lateral"));
        // La barra de transparencia toma el valor de la posición, en pasos de 5.
        let track = s.widgets.iter().find_map(|(_, a)| if let Action::Transparency(t) = a { Some(*t) } else { None }).unwrap();
        s.activate(Action::Transparency(track), track.x + track.w * 0.71);
        assert_eq!(s.prefs.transparency, 70);
    }

    #[test]
    fn search_filters_sections_and_follows_the_match() {
        let mut s = ui();
        s.focus = Some(Field::Search);
        s.input("tecl");
        let ids: Vec<Section> = s.visible_sections().iter().map(|i| i.id).collect();
        assert!(ids.contains(&Section::Language) && ids.contains(&Section::Shortcuts));
        assert!(!ids.contains(&Section::Storage));
        assert!(ids.contains(&s.section));
        s.backspace();
        assert!(!s.escape());
        assert!(s.search.is_empty());
    }

    #[test]
    fn keyboard_menu_opens_over_the_content_and_picks() {
        let mut s = ui();
        s.section = Section::Language;
        s.paint(900, 700, &mut NoText);
        click(&mut s, &Action::KeyboardMenu);
        s.paint(900, 700, &mut NoText);
        assert_eq!(click(&mut s, &Action::Keyboard("br")), Effect::Save);
        assert_eq!(s.prefs.keyboard, "br");
        assert!(!s.keyboard_menu);
    }

    #[test]
    fn timezone_menu_searches_applies_and_reports_errors() {
        let base = std::env::temp_dir().join(format!("cairn-ajustes-zonas-{}", std::process::id()));
        let mut zone = b"TZif2".to_vec();
        zone.extend([0; 15]);
        for n in [0u32, 0, 0, 0, 1, 1] {
            zone.extend(n.to_be_bytes());
        }
        let block = [zone.clone(), vec![0; 7]].concat();
        let file = [block.clone(), block].concat();
        let mut table = String::new();
        for i in 0..40 {
            table += &format!("CO\t+0\tAmerica/Ciudad_{i:02}\n");
            std::fs::create_dir_all(base.join("America")).unwrap();
            std::fs::write(base.join(format!("America/Ciudad_{i:02}")), &file).unwrap();
        }
        std::fs::write(base.join("zone.tab"), table).unwrap();
        let mut s = ui();
        s.zoneinfo = base.clone();
        s.set_zone = |_| Ok(());
        s.section = Section::Language;
        s.paint(980, 660, &mut NoText);
        click(&mut s, &Action::ZoneMenu);
        s.paint(980, 660, &mut NoText);
        let shown = |s: &Settings| -> Vec<String> {
            s.widgets.iter().filter_map(|(_, a)| if let Action::Zone(id) = a { Some(id.clone()) } else { None }).collect()
        };
        assert_eq!(shown(&s)[0], "America/Ciudad_00");
        // La rueda mueve la lista, no la página, y se para al final.
        s.scroll_by(100_000.);
        s.paint(980, 660, &mut NoText);
        assert_eq!(shown(&s).last().unwrap(), "America/Ciudad_39");
        assert_eq!(s.scroll, 0.);
        for (r, _) in &s.widgets {
            assert!(r.y + r.h <= 660. && r.x + r.w <= 980.);
        }
        // Buscar y elegir con el ratón; luego con Intro.
        s.input("ciudad 07");
        s.paint(980, 660, &mut NoText);
        assert_eq!(shown(&s), ["America/Ciudad_07"]);
        assert_eq!(click(&mut s, &Action::Zone("America/Ciudad_07".into())), Effect::None);
        assert_eq!(s.sys.timezone, "America/Ciudad_07");
        assert!(!s.zone_menu && s.focus.is_none());
        s.open_zones();
        s.input("12");
        s.set_zone = |_| Err("sin permiso".into());
        s.enter();
        assert_eq!(s.sys.timezone, "America/Ciudad_07");
        assert!(s.message.as_ref().unwrap().contains("sin permiso"));
        // Esc cierra el menú antes que la ventana.
        s.open_zones();
        assert!(!s.escape() && !s.zone_menu);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn clock_format_switches() {
        let mut s = ui();
        s.section = Section::Language;
        s.paint(980, 660, &mut NoText);
        assert_eq!(click(&mut s, &Action::Clock(false)), Effect::Save);
        assert!(!s.prefs.clock_24h);
        s.paint(980, 660, &mut NoText);
        assert_eq!(click(&mut s, &Action::Clock(true)), Effect::Save);
        assert!(s.prefs.clock_24h);
    }

    #[test]
    fn name_field_edits_the_display_name() {
        let mut s = ui();
        s.section = Section::Account;
        s.paint(900, 700, &mut NoText);
        click(&mut s, &Action::Focus(Field::Name));
        assert_eq!(s.input("Ana"), Effect::Save);
        assert_eq!(s.backspace(), Effect::Save);
        assert_eq!(s.prefs.name, "An");
    }

    #[test]
    fn every_section_keeps_its_controls_inside_the_window() {
        let mut s = ui();
        for g in GROUPS {
            for sec in g.1 {
                s.section = sec.id;
                s.scroll = 0.;
                s.paint(760, 520, &mut NoText);
                for (r, a) in &s.widgets {
                    assert!(r.x >= 0. && r.x + r.w <= 760. && r.y >= 0., "{:?}: {a:?} {r:?}", sec.id);
                }
                s.scroll_by(10_000.);
                s.paint(760, 520, &mut NoText);
            }
        }
    }

    #[test]
    fn reads_the_pacman_database() {
        let dir = std::env::temp_dir().join(format!("cairn-settings-db-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("zsh-5.9-1")).unwrap();
        std::fs::write(dir.join("zsh-5.9-1/desc"), "%NAME%\nzsh\n\n%VERSION%\n5.9-1\n\n%DESC%\nShell\n\n%SIZE%\n7340032\n").unwrap();
        let pk = packages(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(pk.len(), 1);
        assert_eq!((pk[0].name.as_str(), pk[0].version.as_str(), pk[0].bytes), ("zsh", "5.9-1", 7340032));
    }
}
