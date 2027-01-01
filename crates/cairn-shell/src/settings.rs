//! Ajustes de CairnOS: barra lateral con buscador y secciones, y a la derecha
//! grupos de filas sobrias (título, explicación y control). El color se reserva
//! para lo elegido; lo que cambia el aspecto se enseña dibujado en pequeño.
//!
//! Cada control actúa de verdad: las preferencias se guardan al momento en
//! `~/.config/cairn/desktop.conf` (ver [`crate::preferences`]) y el shell y el
//! compositor las aplican solos; el Wi-Fi lo cambia `cairn-wifi`. Lo que el
//! sistema aún no sabe cambiar (contraseña) se muestra como estado real, sin
//! interruptores de adorno.
use crate::desktop_render::{TextPainter, TextStyle};
use crate::paint::{Canvas, Color, Rect};
use crate::preferences::{self as prefs, Desktop, Mode};
use crate::i18n::{tr, trf};
use crate::wifi::{self, Press};
use cairn_theme::colors::{Accent, ThemeTokens};
use std::path::{Path, PathBuf};

pub mod region;
pub mod update;
pub mod energy;
pub mod installed;
pub mod account;
pub(crate) mod portrait;
use region::{Pick, Region};

/// Radio de las tarjetas y alto de la cabecera.
const RADIUS: f32 = 10.;
const HEAD_H: f32 = 52.;

// ── Secciones ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Account,
    Network,
    Bluetooth,
    Displays,
    Appearance,
    Dock,
    Launcher,
    Island,
    Games,
    Motion,
    Language,
    Apps,
    Storage,
    Energy,
    Updates,
    Security,
    Shortcuts,
    About,
}

impl Section {
    /// Nombre con el que otro programa pide abrir esta sección.
    pub fn named(id: &str) -> Option<Self> {
        Some(match id {
            "cuenta" => Self::Account,
            "red" => Self::Network,
            "bluetooth" => Self::Bluetooth,
            "pantallas" => Self::Displays,
            "apariencia" => Self::Appearance,
            "dock" => Self::Dock,
            "caja" => Self::Launcher,
            "isla" => Self::Island,
            "juegos" => Self::Games,
            "animaciones" => Self::Motion,
            "idioma" => Self::Language,
            "apps" => Self::Apps,
            "almacenamiento" => Self::Storage,
            "energia" => Self::Energy,
            "actualizaciones" => Self::Updates,
            "seguridad" | "privacidad" => Self::Security,
            "atajos" => Self::Shortcuts,
            "acerca" => Self::About,
            _ => return None,
        })
    }
}

fn section_request() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-settings.section"))
}

/// Pide a Ajustes, abierto o por abrir, que enseñe una sección.
pub fn request_section(id: &str) {
    if let Some(path) = section_request()
        && let Err(e) = std::fs::write(path, id)
    {
        eprintln!("cairn-settings: {e}");
    }
}

/// Sección pedida desde fuera; cada petición vale una vez.
pub fn requested_section() -> Option<Section> {
    let path = section_request()?;
    let id = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(path);
    Section::named(id.trim())
}

pub struct SectionInfo {
    pub id: Section,
    pub label: &'static str,
    pub icon: &'static str,
    pub desc: &'static str,
    pub keywords: &'static str,
}

const fn info(
    id: Section,
    label: &'static str,
    icon: &'static str,
    desc: &'static str,
    keywords: &'static str,
) -> SectionInfo {
    SectionInfo { id, label, icon, desc, keywords }
}

pub const GROUPS: [(&str, &[SectionInfo]); 3] = [
    (
        "Escritorio",
        &[
            info(Section::Appearance, "Apariencia", "Palette", "Modo, color, fondo y transparencia", "tema oscuro claro color acento fondo pantalla transparencia"),
            info(Section::Dock, "Dock", "PanelBottom", "Estilo, tamaño y comportamiento", "barra panel iconos lateral flotante ocultar aumento rebote tamaño"),
            info(Section::Launcher, "Caja de apps", "LayoutGrid", "Cómo se abren las aplicaciones", "lanzador aplicaciones buscador menu inicio completa compacta iconos"),
            info(Section::Island, "Isla dinámica", "RectangleEllipsis", "Qué muestra y cuándo se abre", "isla notificaciones avisos musica fecha hora"),
            info(Section::Games, "Modo juego", "Gamepad2", "Medidor de FPS, avisos y partidas", "juego juegos jugar fps medidor rendimiento partidas gamer"),
            info(Section::Motion, "Animaciones", "Wind", "Velocidad del movimiento", "movimiento animacion velocidad rapida reducir"),
        ],
    ),
    (
        "Personal",
        &[
            info(Section::Account, "Tu cuenta", "User", "Perfil, contraseña e inicio de sesión", "usuario nombre contraseña clave avatar perfil inicio automático"),
            info(Section::Language, "Idioma y región", "Languages", "Idioma, hora, formatos y teclado", "idioma language langue sprache lingua moneda region teclado hora formato zona horaria pais ciudad fecha"),
            info(Section::Shortcuts, "Atajos de teclado", "Keyboard", "Combinaciones útiles", "teclas combinaciones ctrl super"),
        ],
    ),
    (
        "Sistema",
        &[
            info(Section::Network, "Red y Wi-Fi", "Wifi", "Conexiones de este equipo", "internet conexion wifi cable ip"),
            info(Section::Bluetooth, "Bluetooth", "Bluetooth", "Auriculares, ratones, teclados y mandos", "bluetooth auriculares cascos altavoz raton teclado mando emparejar inalambrico"),
            info(Section::Displays, "Pantallas", "Monitor", "Monitores, resolución y cómo se usan", "pantalla pantallas monitor externo hdmi displayport proyector duplicar extender espejo resolucion segunda"),
            info(Section::Apps, "Aplicaciones", "Box", "Aplicaciones instaladas", "programas aplicaciones permisos caché predeterminadas desinstalar software"),
            info(Section::Storage, "Almacenamiento", "HardDrive", "Uso del disco", "disco espacio papelera archivos"),
            info(Section::Energy, "Energía", "BatteryCharging", "Pantalla, suspensión y batería", "energia bateria suspender suspension pantalla apagar tapa portatil boton encendido ahorro perfil inactividad"),
            info(Section::Updates, "Actualizaciones", "RefreshCw", "Versión de CairnOS y novedades", "actualizar actualizaciones version nueva nucleo paquetes firmas"),
            info(Section::Security, "Seguridad", "ShieldCheck", "Cifrado, aislamiento y contraseña", "seguridad privacidad cifrado aislamiento permisos contraseña administrador"),
            info(Section::About, "Acerca de Cairn", "Info", "Versión y equipo", "version nucleo equipo memoria procesador"),
        ],
    ),
];

pub fn section_info(s: Section) -> &'static SectionInfo {
    GROUPS.iter().flat_map(|g| g.1.iter()).find(|i| i.id == s).unwrap()
}

fn norm(s: &str) -> String {
    crate::timezones::sort_key(s)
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
            .unwrap_or_else(|| tr("en desarrollo").into());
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
            cpu: if cpu.is_empty() { trf("{} núcleos", &[&cores]) } else { trf("{} · {} hilos", &[&cpu, &cores]) },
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
pub(crate) fn interfaces() -> Vec<Interface> {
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
                wireless: p.join("phy80211").exists(),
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
    tree_size_in(p, depth, &mut std::collections::HashSet::new())
}

/// Como `tree_size`, pero un archivo con varios enlaces duros cuenta una sola
/// vez entre todo lo medido con el mismo `seen`. Flatpak guarda cada archivo en
/// su repositorio y lo despliega como enlace duro: sin esto contaba el doble.
fn tree_size_in(p: &Path, depth: u32, seen: &mut std::collections::HashSet<(u64, u64)>) -> (u64, usize) {
    use std::os::unix::fs::MetadataExt;
    let Ok(root) = std::fs::symlink_metadata(p) else {
        return (0, 0);
    };
    fn walk(p: &Path, meta: &std::fs::Metadata, dev: u64, depth: u32, seen: &mut std::collections::HashSet<(u64, u64)>) -> (u64, usize) {
        if !meta.is_dir() && meta.nlink() > 1 && !seen.insert((meta.dev(), meta.ino())) {
            return (0, 1);
        }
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
            let (b, n) = walk(&e.path(), &m, dev, depth - 1, seen);
            total.0 += b;
            total.1 += n;
        }
        total
    }
    walk(p, &root, root.dev(), depth, seen)
}

/// Lo que es CairnOS y los programas de Nixpkgs, en el disco raíz. La base no
/// se instala toda con pacman: sumar sus paquetes se quedaba muy corto.
const SYSTEM_DIRS: [&str; 6] = ["/usr", "/etc", "/opt", "/nix", "/var/lib", "/var/cache"];

fn trash_dir(home: &Path) -> PathBuf {
    home.join(".local/share/Trash")
}

/// Mide el disco y la carpeta personal (puede tardar: llamar fuera del hilo de dibujo).
pub fn measure_disk(home: &Path, packages: u64) -> Disk {
    let root = std::fs::metadata("/").map(|m| std::os::unix::fs::MetadataExt::dev(&m)).ok();
    let mut seen = std::collections::HashSet::new();
    let system: u64 = SYSTEM_DIRS
        .iter()
        .map(Path::new)
        .filter(|d| std::fs::metadata(d).is_ok_and(|m| Some(std::os::unix::fs::MetadataExt::dev(&m)) == root))
        .map(|d| tree_size_in(d, 64, &mut seen).0)
        .sum();
    Disk { system: if system > 0 { system } else { packages }, ..disk(home) }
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
    Account(account::Press),
    App(installed::Press),
    Section(Section),
    Focus(Field),
    Mode(Mode),
    Accent(&'static str),
    Avatar(&'static str),
    ChooseImage,
    Wallpaper(&'static str),
    /// Pulsación en la barra de transparencia: su rectángulo útil.
    Transparency(Rect),
    Dock(&'static str),
    /// Pulsación en el deslizador del tamaño del dock.
    DockSize(Rect),
    Launcher(&'static str),
    LauncherIcons(u8),
    NoticeSecs(u8),
    GameMeter(&'static str),
    Speed(&'static str),
    Toggle(Switch),
    Clock(bool),
    /// Abre el selector.
    Open(Pick),
    /// Elige un elemento del selector por su identificador.
    Pick(Pick, String),
    /// Pulsación en el mapa del mundo: su rectángulo.
    Map(Rect),
    /// Pone primero el teclado de esa posición.
    FirstKeyboard(usize),
    RemoveKeyboard(usize),
    EmptyTrash,
    Wifi(Press),
    Bluetooth(crate::bluetooth::Press),
    /// Actualizar CairnOS: buscar, empezar, dar o negar la contraseña.
    Update(update::Press),
    /// Reiniciar tras actualizar el núcleo.
    Power(crate::controls::Power),
    /// Una opción de Energía.
    Energy(EnergyPick),
    /// Una opción de Pantallas.
    Display(DisplayPick),
}

/// Lo que se elige en Pantallas.
#[derive(Debug, Clone, PartialEq)]
pub enum DisplayPick {
    Arrangement(crate::displays::Arrangement),
    Side(crate::displays::Side),
    /// La principal es una externa.
    PrimaryExternal(bool),
    /// Resolución de un conector.
    Mode(String, crate::displays::Mode),
}

/// Opciones de Ajustes → Energía. `battery` distingue «con batería» de «enchufado».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnergyPick {
    Lock(u16),
    ScreenOff { battery: bool, minutes: u16 },
    Suspend { battery: bool, minutes: u16 },
    Lid { battery: bool, action: &'static str },
    PowerKey(&'static str),
    Critical(&'static str),
    Profile(crate::controls::Profile),
    BatteryShape(&'static str),
    BatteryPercent(&'static str),
}

/// Preferencias de sí o no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    DockMagnify,
    DockHide,
    DockBounce,
    IslandHover,
    IslandDate,
    IslandMedia,
    /// «Animaciones»: lo contrario de reducir el movimiento.
    Motion,
    /// Perfil de ahorro solo con poca batería.
    AutoSaver,
    RestoreSession,
    BatteryAlerts,
    /// Los avisos esperan mientras se juega.
    GameQuiet,
    /// Una vista de la isla abierta: se enseña o no.
    IslandView(crate::island::IslandTab),
}

impl Switch {
    fn read(self, p: &Desktop) -> bool {
        match self {
            Self::DockMagnify => p.dock_magnify,
            Self::DockHide => p.dock_hide,
            Self::DockBounce => p.dock_bounce,
            Self::IslandHover => p.island_hover,
            Self::IslandDate => p.island_date,
            Self::IslandMedia => p.island_media,
            Self::Motion => !p.reduced_motion,
            Self::AutoSaver => p.auto_saver,
            Self::RestoreSession => p.restore_session,
            Self::BatteryAlerts => p.battery_alerts,
            Self::GameQuiet => p.game_quiet,
            Self::IslandView(tab) => crate::island::IslandTab::parse_list(&p.island_tabs).contains(&tab),
        }
    }

    fn flip(self, p: &mut Desktop) {
        if let Self::IslandView(tab) = self {
            use crate::island::IslandTab;
            let mut tabs = IslandTab::parse_list(&p.island_tabs);
            if tabs.contains(&tab) {
                // Siempre queda al menos una vista.
                if tabs.len() > 1 {
                    tabs.retain(|t| *t != tab);
                }
            } else {
                tabs.push(tab);
            }
            let tabs: Vec<&str> = IslandTab::ALL.into_iter().filter(|t| tabs.contains(t)).map(|t| t.id()).collect();
            p.island_tabs = tabs.join(",");
            return;
        }
        let field = match self {
            Self::DockMagnify => &mut p.dock_magnify,
            Self::DockHide => &mut p.dock_hide,
            Self::DockBounce => &mut p.dock_bounce,
            Self::IslandHover => &mut p.island_hover,
            Self::IslandDate => &mut p.island_date,
            Self::IslandMedia => &mut p.island_media,
            Self::Motion => &mut p.reduced_motion,
            Self::AutoSaver => &mut p.auto_saver,
            Self::RestoreSession => &mut p.restore_session,
            Self::BatteryAlerts => &mut p.battery_alerts,
            Self::GameQuiet => &mut p.game_quiet,
            Self::IslandView(_) => unreachable!(),
        };
        *field = !*field;
    }
}

impl Action {
    /// Deslizadores: siguen al puntero mientras está pulsado.
    pub fn drags(&self) -> bool {
        matches!(self, Self::Transparency(_) | Self::DockSize(_))
    }
}

/// Control al final de una fila.
enum Control {
    Switch(Switch),
    Choice(Vec<(Action, String, bool)>),
    /// Parte llena (0–1), valor escrito y la acción a partir de la barra.
    Slider(f32, String, fn(Rect) -> Action),
    Accents,
    /// Solo un dato.
    Value(String),
}

struct Row<'a> {
    title: &'a str,
    desc: &'a str,
    control: Control,
}

fn switch<'a>(title: &'a str, desc: &'a str, which: Switch) -> Row<'a> {
    Row { title, desc, control: Control::Switch(which) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Secret(usize),
    Search,
    Name,
    Apps,
    /// Buscador del selector.
    Picker,
    /// Campo para probar el teclado.
    Try,
    WifiPassword,
    /// Contraseña de administrador para actualizar.
    UpdatePassword,
}

/// Efecto de una acción para quien aloja la ventana.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    ChooseImage,
    None,
    Save,
    Wifi(wifi::Command),
    Bluetooth(crate::bluetooth::Command),
    Update(update::Order),
    Power(crate::controls::Power),
}

pub struct Settings {
    account: account::Panel,
    portrait: portrait::Portrait,
    pub prefs: Desktop,
    pub sys: System,
    pub home: PathBuf,
    pub section: Section,
    pub focus: Option<Field>,
    pub search: String,
    pub installed: installed::Panel,
    pub hover: Option<usize>,
    pub scroll: f32,
    pub widgets: Vec<(Rect, Action)>,
    /// Alto del contenido de la sección, para limitar el desplazamiento.
    content_h: f32,
    view_h: f32,
    pub message: Option<String>,
    /// Dibujos pequeños ya hechos: hueco, contenido y lienzo.
    pub(crate) image_error: bool,
    pub(crate) thumbs: Vec<(String, String, Canvas)>,
    pub region: Region,
    pub wifi: wifi::Picker,
    pub bluetooth: crate::bluetooth::Panel,
    pub update: update::Panel,
    /// Batería, tapa, perfiles y suspensión del equipo (Ajustes → Energía).
    pub energy: energy::Energy,
    /// Últimas partidas medidas.
    pub played: Vec<crate::games::Played>,
    /// Cambia la zona del sistema (sustituible en las pruebas).
    pub set_zone: fn(&str) -> Result<(), String>,
    pub zoneinfo: PathBuf,
    /// Lista de teclados de XKB y traducciones del sistema.
    pub xkb_rules: PathBuf,
    pub locales: PathBuf,
}

impl Settings {
    pub fn new(prefs: Desktop, sys: System, home: PathBuf) -> Self {
        Self {
            prefs,
            sys,
            portrait: portrait::Portrait::new(&home),
            home,
            section: Section::Appearance,
            focus: None,
            search: String::new(),
            account: account::Panel::default(),
            installed: installed::Panel::default(),
            hover: None,
            scroll: 0.,
            widgets: Vec::new(),
            content_h: 0.,
            view_h: 0.,
            message: None,
            image_error: false,
            thumbs: Vec::new(),
            region: Region::default(),
            wifi: wifi::Picker::default(),
            bluetooth: crate::bluetooth::Panel::default(),
            update: update::Panel::default(),
            energy: energy::Energy::default(),
            played: Vec::new(),
            set_zone: crate::timezones::set_system,
            zoneinfo: PathBuf::from(crate::timezones::ZONEINFO),
            xkb_rules: PathBuf::from(crate::keyboards::RULES),
            locales: PathBuf::from(crate::keyboards::LOCALES),
        }
    }

    pub fn close_menus(&mut self) {
        self.region.picker = None;
        if self.focus == Some(Field::Picker) {
            self.focus = None;
        }
    }

    /// Intro: en el selector elige la primera coincidencia.
    pub fn enter(&mut self) -> Effect {
        if let Some(Field::Secret(i)) = self.focus { self.account_enter(i); return Effect::None; }
        if let Some((kind, id)) = self.first_match() {
            return self.activate(Action::Pick(kind, id), (0., 0.));
        }
        if self.focus == Some(Field::WifiPassword) {
            return self.activate(Action::Wifi(Press::Join), (0., 0.));
        }
        if self.focus == Some(Field::UpdatePassword) {
            return self.activate(Action::Update(update::Press::Answer), (0., 0.));
        }
        if self.region.picker.is_none() {
            self.focus = None;
        }
        Effect::None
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
            .filter(|s| q.is_empty() || norm(&[s.label, tr(s.label), s.keywords, s.desc, tr(s.desc)].join(" ")).contains(&q))
            .collect()
    }

    pub fn scroll_by(&mut self, dy: f32) {
        if self.scroll_picker(dy) {
            return;
        }
        let max = (self.content_h - self.view_h).max(0.);
        self.scroll = (self.scroll + dy).clamp(0., max);
    }

    /// Aplica la acción en `(x, y)` (la posición importa en la barra de transparencia y en el mapa).
    pub fn activate(&mut self, a: Action, (x, y): (f32, f32)) -> Effect {
        if !matches!(a, Action::Open(_) | Action::Focus(Field::Picker)) {
            self.close_menus();
        }
        let p = &mut self.prefs;
        let effect = match a {
            Action::Account(a) => { self.account_press(a); return Effect::None; }
            Action::App(a) => { self.focus = None; self.app_press(a); return Effect::None; }
            Action::Open(kind) => {
                if self.region.picker.as_ref().is_some_and(|p| p.kind == kind) {
                    self.close_menus();
                } else {
                    self.open_picker(kind);
                }
                return Effect::None;
            }
            Action::Pick(kind, id) => self.pick(kind, id),
            Action::Map(map) => self.pick_on_map(map, (x, y)),
            Action::FirstKeyboard(i) => self.edit_keyboards(|l| {
                if i < l.len() {
                    let first = l.remove(i);
                    l.insert(0, first);
                }
            }),
            Action::RemoveKeyboard(i) => self.edit_keyboards(|l| {
                if l.len() > 1 && i < l.len() {
                    l.remove(i);
                }
            }),
            Action::Section(s) => {
                if self.section != s {
                    self.go_to(s);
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
            Action::ChooseImage => return Effect::ChooseImage,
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
            Action::DockSize(track) => {
                let (min, max, step) = prefs::DOCK_SIZE;
                let k = ((x - track.x) / track.w).clamp(0., 1.);
                let v = min + (k * ((max - min) / step) as f32).round() as u8 * step;
                if v == p.dock_size {
                    return Effect::None;
                }
                p.dock_size = v;
                Effect::Save
            }
            Action::Launcher(id) => {
                p.launcher = id.into();
                Effect::Save
            }
            Action::LauncherIcons(size) => {
                p.launcher_icons = size;
                Effect::Save
            }
            Action::NoticeSecs(secs) => {
                p.notice_secs = secs;
                Effect::Save
            }
            Action::GameMeter(id) => {
                p.game_meter = id.into();
                Effect::Save
            }
            Action::Speed(id) => {
                p.speed = id.into();
                Effect::Save
            }
            Action::Toggle(which) => {
                which.flip(p);
                Effect::Save
            }
            Action::Clock(h24) => {
                p.clock_24h = h24;
                Effect::Save
            }
            Action::EmptyTrash => {
                self.message = Some(match empty_trash(&self.home) {
                    Ok(()) => tr("Papelera vaciada.").into(),
                    Err(e) => trf("No se pudo vaciar la papelera: {}", &[&e]),
                });
                let system = self.sys.disk.system;
                self.sys.disk = disk(&self.home);
                self.sys.disk.system = system;
                return Effect::None;
            }
            Action::Update(press) => {
                let order = self.update.press(press);
                self.focus = self.update.password.is_some().then_some(Field::UpdatePassword);
                return order.map_or(Effect::None, Effect::Update);
            }
            Action::Power(action) => return Effect::Power(action),
            Action::Energy(pick) => {
                match pick {
                    EnergyPick::Lock(minutes) => p.lock_minutes = minutes,
                    EnergyPick::ScreenOff { battery: true, minutes } => p.screen_off_battery = minutes,
                    EnergyPick::ScreenOff { battery: false, minutes } => p.screen_off_ac = minutes,
                    EnergyPick::Suspend { battery: true, minutes } => p.suspend_battery = minutes,
                    EnergyPick::Suspend { battery: false, minutes } => p.suspend_ac = minutes,
                    EnergyPick::Lid { battery: true, action } => p.lid_battery = action.into(),
                    EnergyPick::Lid { battery: false, action } => p.lid_ac = action.into(),
                    EnergyPick::PowerKey(action) => p.power_key = action.into(),
                    EnergyPick::Critical(action) => p.critical = action.into(),
                    EnergyPick::BatteryShape(shape) => p.battery_shape = shape.into(),
                    EnergyPick::BatteryPercent(place) => p.battery_percent = place.into(),
                    EnergyPick::Profile(profile) => {
                        if !self.energy.set_profile(profile) {
                            self.message = Some(tr("No se pudo cambiar el perfil de energía.").into());
                        }
                        return Effect::None;
                    }
                }
                Effect::Save
            }
            Action::Display(pick) => {
                match pick {
                    DisplayPick::Arrangement(a) => p.displays = a.id().into(),
                    DisplayPick::Side(side) => p.display_side = side.id().into(),
                    DisplayPick::PrimaryExternal(external) => {
                        p.display_primary = if external { "external" } else { "internal" }.into()
                    }
                    DisplayPick::Mode(connector, mode) => {
                        let mut modes = crate::displays::parse_modes(&p.display_modes);
                        modes.retain(|(c, _)| *c != connector);
                        modes.push((connector, mode));
                        p.display_modes = crate::displays::format_modes(&modes);
                    }
                }
                Effect::Save
            }
            Action::Wifi(press) => {
                let order = self.wifi.press(press);
                // Al pedir una contraseña se puede escribir sin otro clic.
                self.focus = self.wifi.chosen.is_some().then_some(Field::WifiPassword);
                return order.map_or(Effect::None, Effect::Wifi);
            }
            Action::Bluetooth(press) => {
                return self.bluetooth.press(press).map_or(Effect::None, Effect::Bluetooth);
            }
        };
        self.focus = None;
        effect
    }

    /// Texto escrito con el teclado. Devuelve `Save` si cambió el nombre.
    pub fn input(&mut self, text: &str) -> Effect {
        if self.focus.is_none() && self.account_tab() {
            return Effect::None;
        }
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return Effect::None;
        }
        match self.focus.unwrap_or(Field::Search) {
            Field::Secret(i) => { self.account.edit(i, Some(&text)); Effect::None }
            Field::Search => {
                self.search.push_str(&text);
                self.follow_search();
                Effect::None
            }
            Field::Picker => {
                if let Some(picker) = &mut self.region.picker {
                    picker.edit(|q| q.push_str(&text));
                }
                Effect::None
            }
            Field::Try => {
                self.typed().push_str(&text);
                Effect::None
            }
            Field::WifiPassword => {
                if self.wifi.password.len() + text.len() <= 63 {
                    self.wifi.password.push_str(&text);
                }
                Effect::None
            }
            Field::UpdatePassword => {
                if let Some(typed) = &mut self.update.password
                    && typed.len() + text.len() <= 256
                {
                    typed.push_str(&text);
                }
                Effect::None
            }
            Field::Apps => {
                self.installed.query.push_str(&text);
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
            Field::Secret(i) => { self.account.edit(i, None); Effect::None }
            Field::Search => {
                self.search.pop();
                self.follow_search();
                Effect::None
            }
            Field::Picker => {
                if let Some(picker) = &mut self.region.picker {
                    picker.edit(|q| {
                        q.pop();
                    });
                }
                Effect::None
            }
            Field::Try => {
                self.typed().pop();
                Effect::None
            }
            Field::WifiPassword => {
                self.wifi.password.pop();
                Effect::None
            }
            Field::UpdatePassword => {
                if let Some(typed) = &mut self.update.password {
                    typed.pop();
                }
                Effect::None
            }
            Field::Apps => {
                self.installed.query.pop();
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
        if self.account_escape() { return false; }
        if self.section == Section::Apps && self.installed.selected.is_some() {
            self.app_press(installed::Press::Back);
            return false;
        }
        if self.region.picker.is_some() {
            self.close_menus();
        } else if let Some(ssid) = self.wifi.chosen.clone() {
            self.wifi.press(Press::Choose(ssid));
            self.focus = None;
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
            self.go_to(first.id);
        }
    }

    /// Pasa a otra sección, con sus datos al día.
    fn go_to(&mut self, section: Section) {
        match section {
            Section::Energy => self.energy = energy::Energy::read(),
            Section::Games => self.played = crate::games::last_sessions(8),
            _ => {}
        }
        self.account.close();
        self.section = section;
        self.scroll = 0.;
    }

    pub fn step_section(&mut self, step: i32) {
        let all: Vec<Section> = self.visible_sections().iter().map(|s| s.id).collect();
        if all.is_empty() {
            return;
        }
        let i = all.iter().position(|s| *s == self.section).unwrap_or(0) as i32;
        let n = all.len() as i32;
        self.activate(Action::Section(all[((i + step + n) % n) as usize]), (0., 0.));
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
        let head_h = HEAD_H;
        self.view_h = hf - head_h;
        let col_w = (wf - body_x - 48.).clamp(200., 660.);
        let x0 = body_x + ((wf - body_x - col_w) / 2.).max(24.);
        let mut body = Canvas::new(w as usize, h as usize);
        let before = self.widgets.len();
        let end = {
            let mut p = P { c: &mut body, t: text, k: &k };
            let y0 = head_h + 20. - self.scroll;
            match self.section {
                Section::Account => self.paint_account(&mut p, x0, y0, col_w),
                Section::Network => self.paint_network(&mut p, x0, y0, col_w),
                Section::Bluetooth => self.paint_bluetooth(&mut p, x0, y0, col_w),
                Section::Displays => self.paint_displays(&mut p, x0, y0, col_w),
                Section::Appearance => self.paint_appearance(&mut p, x0, y0, col_w),
                Section::Dock => self.paint_dock(&mut p, x0, y0, col_w),
                Section::Launcher => self.paint_launcher(&mut p, x0, y0, col_w),
                Section::Island => self.paint_island(&mut p, x0, y0, col_w),
                Section::Games => self.paint_games(&mut p, x0, y0, col_w),
                Section::Motion => self.paint_motion(&mut p, x0, y0, col_w),
                Section::Language => self.paint_language(&mut p, x0, y0, col_w),
                Section::Apps => self.paint_apps(&mut p, x0, y0, col_w),
                Section::Storage => self.paint_storage(&mut p, x0, y0, col_w),
                Section::Energy => self.paint_energy(&mut p, x0, y0, col_w),
                Section::Updates => self.paint_updates(&mut p, x0, y0, col_w),
                Section::Security => self.paint_security(&mut p, x0, y0, col_w),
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
        p.text(x0, 33., tr(cur.label), 17., 700., k.fg);
        if max > 0. {
            // Indicador de desplazamiento.
            let track_h = self.view_h - 16.;
            let bar_h = (track_h * self.view_h / self.content_h).max(28.);
            let y = head_h + 8. + (track_h - bar_h) * (self.scroll / max);
            p.c.fill_rounded(Rect::new(wf - 8., y, 4., bar_h), 2., k.line_strong);
        }

        self.paint_sidebar(&mut p, side_w, hf);
        if self.section == Section::Language {
            self.paint_picker(&mut p, wf, hf);
        }
        self.paint_update_password(&mut p, wf, hf);
        c
    }

    fn hover_highlight(&self, k: &Kit, side_w: f32) -> Option<(Rect, f32)> {
        let (r, a) = self.widgets.get(self.hover?)?;
        match a {
            Action::Section(_) | Action::Focus(_) | Action::Transparency(_) | Action::DockSize(_) | Action::Pick(..) | Action::Map(_) => None,
            Action::Accent(_) | Action::Avatar(_) | Action::Mode(_) | Action::Wallpaper(_) | Action::Dock(_) | Action::Launcher(_) => None,
            Action::LauncherIcons(_) | Action::NoticeSecs(_) | Action::GameMeter(_) | Action::Speed(_) | Action::Clock(_) | Action::Energy(_) => None,
            _ if r.x < side_w => None,
            _ => {
                let _ = k;
                Some((*r, RADIUS))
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
        field(p, search, "Search", &self.search, tr("Buscar en Ajustes"), focused);
        self.widgets.push((search, Action::Focus(Field::Search)));
        let mut y = 60.;
        // Tarjeta de la cuenta.
        if self.search.trim().is_empty() {
            let card = Rect::new(x, y, iw, 52.);
            avatar(p, &self.prefs, &self.portrait, card.x + 26., card.y + 26., 17.);
            let name = if self.prefs.name.trim().is_empty() { tr("Tu cuenta") } else { self.prefs.name.trim() };
            let fitted = ellipsis(p.t, name, iw - 62., 13.5, 600.);
            p.text(card.x + 52., card.y + 23., &fitted, 13.5, 600., k.fg);
            let sub = if self.sys.user.is_empty() { tr("Cuenta local").to_string() } else { format!("@{}", self.sys.user) };
            p.text(card.x + 52., card.y + 39., &sub, 12., 400., k.muted);
            self.widgets.push((card, Action::Section(Section::Account)));
            y += 56.;
        }
        let visible: Vec<Section> = self.visible_sections().iter().map(|s| s.id).collect();
        // En ventanas bajas las filas se juntan para que quepan todas.
        let step = ((hf - y - 8. - GROUPS.len() as f32 * 33.) / visible.len().max(1) as f32).clamp(22., 31.);
        let tall = step - 1.;
        for (group, items) in GROUPS {
            let items: Vec<&SectionInfo> = items.iter().filter(|s| visible.contains(&s.id)).collect();
            if items.is_empty() {
                continue;
            }
            p.text(x + 10., y + 18., tr(group), 11.5, 600., k.muted);
            y += 25.;
            for s in items {
                let r = Rect::new(x, y, iw, tall);
                let on = self.section == s.id;
                let hovered = self.hover.and_then(|i| self.widgets.get(i)).is_some_and(|(_, a)| *a == Action::Section(s.id));
                if on || hovered {
                    p.c.fill_rounded(r, 8., if on { k.card_hover } else { k.card });
                }
                let ink = if on { k.fg } else { k.muted };
                crate::icon::draw(p.c, s.icon, Rect::new(r.x + 10., r.y + tall / 2. - 8., 16., 16.), 1.8, ink);
                let fitted = ellipsis(p.t, tr(s.label), iw - 46., 13.5, 600.);
                p.text(r.x + 36., r.y + tall / 2. + 5., &fitted, 13.5, if on { 600. } else { 500. }, k.fg);
                self.widgets.push((r, Action::Section(s.id)));
                y += step;
            }
            y += 8.;
        }
        if visible.is_empty() {
            let msg = trf("Sin resultados para «{}».", &[&self.search.trim()]);
            let fitted = ellipsis(p.t, &msg, iw - 8., 13., 400.);
            p.text_c(side_w / 2., y + 30., &fitted, 13., 400., k.muted);
        }
    }

    // Tu cuenta: nombre y avatar se guardan; el usuario y la contraseña son de
    // la cuenta del sistema y aquí solo se informa.
    fn paint_network(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let online = self.sys.interfaces.iter().find(|i| i.up && !i.ipv4.is_empty());
        let card = Rect::new(x0, y0, cw, 72.);
        p.c.fill_rounded(card, RADIUS, k.card);
        let icon = match online {
            Some(i) if i.wireless => "Wifi",
            Some(_) => "Network",
            None => "WifiOff",
        };
        crate::icon::draw(p.c, icon, Rect::new(card.x + 18., card.y + 25., 22., 22.), 1.8, if online.is_some() { k.fg } else { k.muted });
        let ssid = cairn_wifi::name(&self.wifi.report.ssid);
        let (title, sub) = match online {
            Some(i) => (
                trf(if i.wireless { "Conectado por Wi-Fi ({})" } else { "Conectado por cable ({})" }, &[if i.wireless && !ssid.is_empty() { &ssid } else { &i.name }]),
                trf("Dirección {}", &[&i.ipv4.join(", ")]),
            ),
            None if self.wifi.report.adapter => (tr("Sin conexión a internet").to_string(), tr("Elige una red Wi-Fi o conecta un cable.").to_string()),
            None => (tr("Sin conexión a internet").to_string(), tr("Conecta un cable de red: la configuración es automática (DHCP).").to_string()),
        };
        p.text(card.x + 56., card.y + 32., &title, 14.5, 600., k.fg);
        let fitted = ellipsis(p.t, &sub, cw - 86., 12.5, 400.);
        p.text(card.x + 56., card.y + 51., &fitted, 12.5, 400., k.muted);
        let mut y = self.paint_wifi(p, x0, y0 + 86., cw) + 14.;
        p.label(x0, y + 12., tr("Interfaces"));
        y += 24.;
        let n = self.sys.interfaces.len().max(1);
        let list = Rect::new(x0, y, cw, n as f32 * 58.);
        p.c.fill_rounded(list, RADIUS, k.card);
        if self.sys.interfaces.is_empty() {
            p.text(x0 + 16., y + 34., tr("No se encontraron interfaces de red."), 13., 400., k.muted);
        }
        for (i, iface) in self.sys.interfaces.iter().enumerate() {
            let ry = y + i as f32 * 58.;
            if i > 0 {
                p.c.fill_rect(Rect::new(x0 + 16., ry, cw - 32., 1.), k.line);
            }
            let dot = if iface.up { Color::hex(0x1fa971) } else { k.line_strong };
            p.c.fill_circle(x0 + 22., ry + 29., 5., dot);
            p.text(x0 + 38., ry + 25., &iface.name, 14., 600., k.fg);
            let kind = if iface.wireless { "Wi-Fi" } else { tr("Cable") };
            p.text(x0 + 38., ry + 43., &format!("{kind} · {}", iface.mac), 12., 400., k.muted);
            let state = if !iface.up {
                tr("Desconectada").to_string()
            } else if iface.ipv4.is_empty() {
                tr("Sin dirección").to_string()
            } else {
                iface.ipv4.join(", ")
            };
            p.text_r(x0 + cw - 16., ry + 34., &state, 13., 500., if iface.up { k.fg } else { k.muted });
        }
        y + list.h + 12.
    }

    /// Interruptor de Bluetooth, equipos emparejados y equipos cerca.
    /// Pantallas conectadas: cómo se usan, dónde está cada una y su resolución.
    fn paint_displays(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        use crate::displays::{Arrangement, Side};
        let k = p.k;
        let heads = crate::displays::read_published();
        let wanted = crate::displays::Wanted::from_prefs(&self.prefs);
        let mut y = y0;
        // Dos monitores iguales se distinguen por el conector.
        let name_of = |h: &crate::displays::Head| {
            let label = h.label();
            if heads.iter().filter(|o| o.label() == label).count() > 1 { format!("{label} · {}", h.connector) } else { label }
        };
        // Esquema de las pantallas con su nombre.
        let placed = crate::displays::arrange(&heads, &wanted);
        let card = Rect::new(x0, y, cw, 150.);
        p.c.fill_rounded(card, RADIUS, k.card);
        if placed.is_empty() {
            p.text_c(x0 + cw / 2., y + 80., tr("No se detecta ninguna pantalla."), 13., 500., k.muted);
        } else {
            let shown: Vec<_> = placed.iter().filter(|pl| !pl.mirror).collect();
            let (l, t) = (shown.iter().map(|pl| pl.x).min().unwrap_or(0), shown.iter().map(|pl| pl.y).min().unwrap_or(0));
            let (r, b) = (
                shown.iter().map(|pl| pl.x + pl.mode.width).max().unwrap_or(1),
                shown.iter().map(|pl| pl.y + pl.mode.height).max().unwrap_or(1),
            );
            let scale = ((cw - 60.) / (r - l) as f32).min(110. / (b - t) as f32);
            let ox = x0 + (cw - (r - l) as f32 * scale) / 2.;
            let oy = y + (150. - (b - t) as f32 * scale) / 2.;
            for pl in &shown {
                let rect = Rect::new(
                    ox + (pl.x - l) as f32 * scale + 3.,
                    oy + (pl.y - t) as f32 * scale + 3.,
                    pl.mode.width as f32 * scale - 6.,
                    pl.mode.height as f32 * scale - 6.,
                );
                p.c.fill_rounded(rect, 8., if pl.primary { k.accent } else { k.card_solid });
                let ink = if pl.primary { Color::hex(0xffffff) } else { k.fg };
                let label = heads.iter().find(|h| h.connector == pl.connector).map(&name_of).unwrap_or_default();
                let mut label = ellipsis(p.t, &label, rect.w - 12., 12.5, 600.);
                if placed.iter().any(|o| o.mirror) {
                    label = tr("Todas muestran lo mismo").to_string();
                    label = ellipsis(p.t, &label, rect.w - 12., 12.5, 600.);
                }
                p.text_c(rect.x + rect.w / 2., rect.y + rect.h / 2. - 1., &label, 12.5, 600., ink);
                let size = format!("{} × {}", pl.mode.width, pl.mode.height);
                p.text_c(rect.x + rect.w / 2., rect.y + rect.h / 2. + 16., &size, 11.5, 500., ink);
            }
        }
        y += 150. + 16.;
        let internal = heads.iter().any(|h| h.internal());
        let external = heads.iter().any(|h| !h.internal());
        if heads.len() >= 2 {
            let current = wanted.arrangement;
            let options = Arrangement::ALL
                .iter()
                .filter(|(a, _, _)| (internal && external) || matches!(a, Arrangement::Extend | Arrangement::Mirror))
                .map(|(a, _, label)| (Action::Display(DisplayPick::Arrangement(*a)), tr(label).to_string(), current == *a))
                .collect();
            let mut rows = vec![Row {
                title: tr("Cómo se usan"),
                desc: tr("También con Super + P o la tecla de pantallas del portátil."),
                control: Control::Choice(options),
            }];
            if current == Arrangement::Extend || !(internal && external) && current != Arrangement::Mirror {
                let options = Side::ALL
                    .iter()
                    .map(|(side, _, label)| (Action::Display(DisplayPick::Side(*side)), tr(label).to_string(), wanted.side == *side))
                    .collect();
                rows.push(Row {
                    title: tr("Dónde está la otra"),
                    desc: tr("El puntero cruza por ese borde."),
                    control: Control::Choice(options),
                });
                if internal && external {
                    let options = vec![
                        (Action::Display(DisplayPick::PrimaryExternal(false)), tr("La del equipo").to_string(), !wanted.primary_external),
                        (Action::Display(DisplayPick::PrimaryExternal(true)), tr("La externa").to_string(), wanted.primary_external),
                    ];
                    rows.push(Row {
                        title: tr("Pantalla principal"),
                        desc: tr("La que lleva la barra, el dock y la isla."),
                        control: Control::Choice(options),
                    });
                }
            }
            y = self.group(p, (x0, y, cw), "", rows) + 16.;
        } else if !heads.is_empty() {
            p.text(x0 + 4., y + 4., tr("Conecta un monitor o un proyector para extender o duplicar la pantalla."), 12.5, 400., k.muted);
            y += 26.;
        }
        // Resolución de cada pantalla: las mayores, con su mejor refresco.
        for head in &heads {
            let chosen = placed.iter().find(|pl| pl.connector == head.connector).map(|pl| pl.mode);
            let mut sizes: Vec<crate::displays::Mode> = Vec::new();
            let preferred = head.modes.get(head.preferred).copied();
            for mode in preferred.iter().chain(head.modes.iter()) {
                if let Some(same) = sizes.iter_mut().find(|m| (m.width, m.height) == (mode.width, mode.height)) {
                    if mode.refresh > same.refresh && Some(*same) != preferred {
                        *same = *mode;
                    }
                } else {
                    sizes.push(*mode);
                }
            }
            let rest = sizes.split_off(1.min(sizes.len()));
            let mut rest = rest;
            rest.sort_by_key(|m| std::cmp::Reverse(m.width * m.height));
            sizes.extend(rest.into_iter().take(3));
            let options = sizes
                .iter()
                .map(|m| {
                    let on = chosen.is_some_and(|c| (c.width, c.height) == (m.width, m.height));
                    (Action::Display(DisplayPick::Mode(head.connector.clone(), *m)), format!("{} × {}", m.width, m.height), on)
                })
                .collect();
            let desc = if chosen.is_none() { tr("Apagada con lo elegido arriba.") } else { "" };
            let label = name_of(head);
            let rows = vec![Row { title: tr("Resolución"), desc, control: Control::Choice(options) }];
            y = self.group(p, (x0, y, cw), &label, rows) + 16.;
        }
        y
    }

    fn paint_bluetooth(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        use crate::bluetooth::Press as Bt;
        let k = p.k;
        let red = Color::hex(0xe5484d);
        let report = self.bluetooth.report.clone();
        let r = Rect::new(x0, y0, cw, 60.);
        p.c.fill_rounded(r, RADIUS, k.card);
        let usable = report.adapter && !report.blocked;
        let (desc, failed) = match &self.bluetooth.error {
            Some(e) => (e.clone(), true),
            None => (self.bluetooth.summary().to_string(), false),
        };
        p.text(x0 + 16., y0 + 26., "Bluetooth", 13.5, 500., k.fg);
        let fitted = ellipsis(p.t, &desc, cw - 100., 12.5, 400.);
        p.text(x0 + 16., y0 + 44., &fitted, 12.5, 400., if failed { red } else { k.muted });
        if usable {
            toggle(p.c, Rect::new(x0 + cw - 56., y0 + 19., 40., 22.), report.powered, k);
            self.widgets.push((r, Action::Bluetooth(Bt::Toggle)));
        }
        let mut y = y0 + 60.;
        if !usable || !report.powered {
            return y;
        }
        const ROW: f32 = 54.;
        let groups = [
            (tr("Mis dispositivos"), report.devices.iter().filter(|d| d.paired).cloned().collect::<Vec<_>>()),
            (tr("Dispositivos cerca"), report.devices.iter().filter(|d| !d.paired).cloned().collect::<Vec<_>>()),
        ];
        for (index, (label, devices)) in groups.into_iter().enumerate() {
            if devices.is_empty() && index == 0 {
                continue;
            }
            y += 14.;
            p.label(x0, y + 12., label);
            y += 24.;
            if devices.is_empty() {
                let card = Rect::new(x0, y, cw, ROW);
                p.c.fill_rounded(card, RADIUS, k.card);
                p.text(x0 + 16., y + 32., tr("Buscando… Pon el otro equipo en modo de emparejamiento."), 12.5, 400., k.muted);
                y += ROW;
                continue;
            }
            p.c.fill_rounded(Rect::new(x0, y, cw, devices.len() as f32 * ROW), RADIUS, k.card);
            for (i, d) in devices.iter().enumerate() {
                if i > 0 {
                    p.c.fill_rect(Rect::new(x0 + 16., y, cw - 32., 1.), k.line);
                }
                if !d.connected {
                    self.widgets.push((Rect::new(x0, y, cw, ROW), Action::Bluetooth(Bt::Choose(d.path.clone()))));
                }
                let icon = Rect::new(x0 + 16., y + 17., 20., 20.);
                crate::icon::draw(p.c, crate::bluetooth::device_icon(&d.kind), icon, 1.9, if d.connected { k.accent } else { k.fg });
                let mut right = x0 + cw - 16.;
                let mut buttons = Vec::new();
                if d.paired {
                    buttons.push((tr("Olvidar"), Bt::Forget(d.path.clone())));
                }
                if d.connected {
                    buttons.push((tr("Desconectar"), Bt::Disconnect(d.path.clone())));
                }
                for (label, press) in buttons {
                    let w = p.t.measure(label, style(13., 600., k.fg)) + 24.;
                    let b = Rect::new(right - w, y + 12., w, 30.);
                    button(p, b, label, true);
                    self.widgets.push((b, Action::Bluetooth(press)));
                    right = b.x - 8.;
                }
                let name = ellipsis(p.t, &d.name, right - x0 - 56., 13.5, 500.);
                p.text(x0 + 48., y + 24., &name, 13.5, if d.connected { 600. } else { 500. }, k.fg);
                let detail = ellipsis(p.t, &self.bluetooth.detail(d), right - x0 - 56., 12.5, 400.);
                p.text(x0 + 48., y + 42., &detail, 12.5, 400., k.muted);
                y += ROW;
            }
        }
        y
    }

    /// Interruptor del Wi-Fi y redes a la vista. La que pide contraseña se abre en su sitio.
    fn paint_wifi(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let red = Color::hex(0xe5484d);
        let r = Rect::new(x0, y0, cw, 60.);
        p.c.fill_rounded(r, RADIUS, k.card);
        let usable = self.wifi.report.adapter && !self.wifi.report.blocked;
        let (desc, failed) = match &self.wifi.error {
            Some(e) => (e.as_str(), true),
            None => (self.wifi.summary(), false),
        };
        p.text(x0 + 16., y0 + 26., "Wi-Fi", 13.5, 500., k.fg);
        let fitted = ellipsis(p.t, desc, cw - 100., 12.5, 400.);
        p.text(x0 + 16., y0 + 44., &fitted, 12.5, 400., if failed { red } else { k.muted });
        if usable {
            toggle(p.c, Rect::new(x0 + cw - 56., y0 + 19., 40., 22.), self.wifi.report.enabled, k);
            self.widgets.push((r, Action::Wifi(Press::Toggle)));
        }
        let mut y = y0 + 60.;
        let networks = self.wifi.report.networks.clone();
        if !usable || networks.is_empty() {
            return y;
        }
        y += 14.;
        p.label(x0, y + 12., tr("Redes"));
        y += 24.;
        const ROW: f32 = 54.;
        const FORM: f32 = 52.;
        let open = |ssid: &[u8]| self.wifi.chosen.as_deref() == Some(ssid);
        let height: f32 = networks.iter().map(|n| ROW + if open(&n.ssid) { FORM } else { 0. }).sum();
        p.c.fill_rounded(Rect::new(x0, y, cw, height), RADIUS, k.card);
        for (i, n) in networks.iter().enumerate() {
            let chosen = open(&n.ssid);
            if i > 0 {
                p.c.fill_rect(Rect::new(x0 + 16., y, cw - 32., 1.), k.line);
            }
            let supported = n.security != cairn_wifi::Security::Unsupported;
            if supported {
                self.widgets.push((Rect::new(x0, y, cw, ROW), Action::Wifi(Press::Choose(n.ssid.clone()))));
            }
            let ink = if supported { k.fg } else { k.muted };
            // La señal completa, atenuada, detrás de la que hay.
            let signal = Rect::new(x0 + 16., y + 17., 20., 20.);
            crate::icon::draw(p.c, "Wifi", signal, 1.9, ink.with_alpha(0.22));
            crate::icon::draw(p.c, wifi::signal_icon(n.signal), signal, 1.9, if n.active { k.accent } else { ink });
            // Botones a la derecha: solo lo que se puede hacer con esta red.
            let mut right = x0 + cw - 16.;
            let mut buttons = Vec::new();
            if n.saved {
                buttons.push((tr("Olvidar"), Press::Forget(n.ssid.clone())));
            }
            if n.active {
                buttons.push((tr("Desconectar"), Press::Disconnect));
            }
            for (label, press) in buttons {
                let w = p.t.measure(label, style(13., 600., k.fg)) + 24.;
                let b = Rect::new(right - w, y + 12., w, 30.);
                button(p, b, label, true);
                self.widgets.push((b, Action::Wifi(press)));
                right = b.x - 8.;
            }
            if n.security != cairn_wifi::Security::Open {
                crate::icon::draw(p.c, "Lock", Rect::new(right - 15., y + 20., 14., 14.), 1.9, k.muted);
                right -= 23.;
            }
            let name = ellipsis(p.t, &n.name(), right - x0 - 56., 13.5, 500.);
            p.text(x0 + 48., y + 24., &name, 13.5, if n.active { 600. } else { 500. }, ink);
            let (detail, problem) = self.wifi.detail(n);
            let detail = ellipsis(p.t, detail, right - x0 - 56., 12.5, 400.);
            p.text(x0 + 48., y + 42., &detail, 12.5, 400., if problem { red } else { k.muted });
            y += ROW;
            if !chosen {
                continue;
            }
            let join = p.t.measure(tr("Conectar"), style(13., 600., k.fg)) + 32.;
            let field_r = Rect::new(x0 + 48., y, cw - 48. - 16. - join - 10., 36.);
            let focused = self.focus == Some(Field::WifiPassword);
            field(p, field_r, "KeyRound", &self.wifi.shown_password(), tr("Contraseña de la red"), focused);
            self.widgets.push((field_r, Action::Focus(Field::WifiPassword)));
            let eye = Rect::new(field_r.x + field_r.w - 34., field_r.y, 34., field_r.h);
            crate::icon::draw(p.c, if self.wifi.reveal { "EyeOff" } else { "Eye" }, Rect::new(eye.x + 9., eye.y + 10., 16., 16.), 1.8, k.muted);
            self.widgets.push((eye, Action::Wifi(Press::Reveal)));
            let b = Rect::new(x0 + cw - 16. - join, y, join, 36.);
            let ready = self.wifi.can_join();
            p.c.fill_rounded(b, 8., if ready { k.accent } else { k.track });
            p.text_c(b.x + b.w / 2., b.y + 23., tr("Conectar"), 13., 600., if ready { Color::hex(0xffffff) } else { k.muted });
            if ready {
                self.widgets.push((b, Action::Wifi(Press::Join)));
            }
            y += FORM;
        }
        y
    }

    fn paint_appearance(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        // El modo se elige viendo el escritorio propio en claro y en oscuro.
        let current = Mini::of(&self.prefs);
        let modes: Vec<Picture> = Mode::ALL
            .iter()
            .map(|(m, _, label)| Picture {
                action: Action::Mode(*m),
                label: tr(label),
                on: self.prefs.mode == *m,
                mini: Mini { mode: *m, ..current.clone() },
            })
            .collect();
        let mut y = self.pictures(p, x0, y0, cw, tr("Modo"), modes);
        if self.prefs.mode == Mode::Auto {
            let muted = p.k.muted;
            p.text(x0, y + 2., tr("Claro de 7:00 a 19:00 y oscuro el resto del día."), 12., 400., muted);
            y += 18.;
        }
        let transparency = self.prefs.transparency;
        y = self.group(
            p,
            (x0, y + 8., cw),
            "",
            vec![
                Row { title: tr("Color de acento"), desc: "", control: Control::Accents },
                Row {
                    title: tr("Transparencia de ventanas"),
                    desc: "",
                    control: Control::Slider(transparency as f32 / 100., format!("{transparency} %"), Action::Transparency),
                },
            ],
        ) + 24.;

        // Fondo de escritorio.
        let k = p.k;
        p.text(x0, y + 10., tr("Fondo de escritorio"), 13., 600., k.fg);
        y += 24.;
        let gap = 12.;
        let tw = ((cw - gap * 3.) / 4.).floor();
        let th = (tw * 10. / 16.).floor();
        for (i, (id, label)) in prefs::WALLPAPERS.iter().enumerate() {
            let r = Rect::new((x0 + i as f32 * (tw + gap)).round(), y.round(), tw, th);
            let on = self.prefs.wallpaper == *id;
            let thumb = self.cached(&format!("fondo-{id}"), String::new(), (tw, th), |c| {
                crate::desktop_render::draw_wallpaper(c, crate::desktop_render::wallpaper(id));
            });
            p.c.draw_canvas(thumb, r.x as i32, r.y as i32);
            outline(p, r, on);
            p.text_c(r.x + tw / 2., r.y + th + 20., tr(label), 12.5, if on { 600. } else { 400. }, if on { k.fg } else { k.muted });
            self.widgets.push((Rect::new(r.x, r.y, tw, th + 26.), Action::Wallpaper(id)));
        }
        y += th + 40.;
        let pick = Rect::new(x0, y, 154., 34.);
        button(p, pick, tr("Elegir imagen…"), true);
        self.widgets.push((pick, Action::ChooseImage));
        if crate::wallpaper::available() {
            let mut modes = vec![("custom-cover", tr("Rellenar")), ("custom-fit", tr("Ajustar"))];
            if !self.prefs.reduced_motion && crate::wallpaper::gif() {
                modes.push(("custom-play", tr("Animar GIF")));
            }
            let width = (cw - pick.w) / modes.len() as f32;
            for (i, (id, label)) in modes.into_iter().enumerate() {
                let r = Rect::new(x0 + pick.w + width * i as f32 + 8., y, width - 8., 34.);
                button(p, r, label, true);
                outline(p, r, self.prefs.wallpaper == id || (self.prefs.wallpaper == "custom-play" && self.prefs.reduced_motion && id == "custom-cover"));
                self.widgets.push((r, Action::Wallpaper(id)));
            }
        }
        if self.image_error {
            y += 28.;
            p.text(x0, y + 26., tr("No se pudo cargar la imagen"), 13., 500., k.fg);
        }
        y + 46.
    }

    fn paint_dock(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let current = Mini::of(&self.prefs);
        let styles: Vec<Picture> = prefs::DOCKS
            .iter()
            .map(|(id, label, _)| Picture {
                action: Action::Dock(id),
                label: tr(label),
                on: self.prefs.dock == *id,
                mini: Mini { dock: id.to_string(), ..current.clone() },
            })
            .collect();
        let y = self.pictures(p, x0, y0, cw, tr("Estilo"), styles);
        let (min, max, _) = prefs::DOCK_SIZE;
        let size = self.prefs.dock_size;
        let filled = (size - min) as f32 / (max - min) as f32;
        let y = self.group(
            p,
            (x0, y + 8., cw),
            "",
            vec![
                Row { title: tr("Tamaño de los iconos"), desc: "", control: Control::Slider(filled, format!("{size} px"), Action::DockSize) },
                switch(tr("Aumentar al pasar el puntero"), tr("Los iconos crecen bajo el puntero, como una ola."), Switch::DockMagnify),
                switch(tr("Ocultar el dock"), tr("Aparece al llevar el puntero a su borde."), Switch::DockHide),
                switch(tr("Rebote al abrir una app"), tr("El icono salta hasta que aparece la ventana."), Switch::DockBounce),
            ],
        );
        let muted = p.k.muted;
        p.wrap(x0, y + 20., cw, tr("Arrastra una app desde la caja para ponerla en el dock. Para quitarla, sácala de él."), 12., muted, 16.) + 8.
    }

    fn paint_launcher(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let current = Mini::of(&self.prefs);
        let views: Vec<Picture> = prefs::LAUNCHERS
            .iter()
            .map(|(id, label, _)| Picture {
                action: Action::Launcher(id),
                label: tr(label),
                on: self.prefs.launcher == *id,
                mini: Mini { launcher: id.to_string(), ..current.clone() },
            })
            .collect();
        let y = self.pictures(p, x0, y0, cw, tr("Vista"), views);
        let hint = prefs::LAUNCHERS.iter().find(|l| l.0 == self.prefs.launcher).unwrap_or(&prefs::LAUNCHERS[0]).2;
        let muted = p.k.muted;
        let y = p.wrap(x0, y + 2., cw, tr(hint), 12.5, muted, 16.);
        let icons = prefs::LAUNCHER_ICONS
            .iter()
            .map(|(size, label)| (Action::LauncherIcons(*size), tr(label).to_string(), self.prefs.launcher_icons == *size))
            .collect();
        let y = self.group(
            p,
            (x0, y + 8., cw),
            "",
            vec![Row { title: tr("Tamaño de los iconos"), desc: "", control: Control::Choice(icons) }],
        );
        p.wrap(x0, y + 20., cw, tr("Super + Espacio abre el buscador con cualquier vista."), 12., muted, 16.) + 8.
    }

    fn paint_island(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        // La isla en reposo tal como queda con lo elegido.
        let stage = Rect::new(x0.round(), y0.round(), cw.round(), 92.);
        let wallpaper = self.prefs.wallpaper.clone();
        let back = self.cached("isla", wallpaper.clone(), (stage.w, stage.h), |c| {
            crate::wallpaper::draw(c, &wallpaper);
        });
        p.c.draw_canvas(back, stage.x as i32, stage.y as i32);
        let now = crate::clock::local_time();
        let (hour, minute, suffix) = crate::clock::time_parts(now, self.prefs.clock_24h);
        let time = format!("{hour}:{minute}{}{suffix}", if suffix.is_empty() { "" } else { " " });
        let date = if self.prefs.island_date { crate::clock::short_date(now) } else { String::new() };
        let white = Color::hex(0xffffff);
        let time_w = p.t.measure(&time, style(14.5, 700., white));
        let date_w = if date.is_empty() { 0. } else { p.t.measure(&date, style(13., 500., white)) + 10. };
        let media_w = if self.prefs.island_media { 28. } else { 0. };
        let w = time_w + date_w + media_w + 36.;
        let pill = Rect::new(stage.x + (stage.w - w) / 2., stage.y + 27., w, 38.);
        p.c.fill_rounded(pill, 19., Color::hex(0x000000));
        if self.prefs.island_media {
            crate::icon::draw(p.c, "Music", Rect::new(pill.x + 18., pill.y + 11., 16., 16.), 2., white);
        }
        let tx = p.text(pill.x + 18. + media_w, pill.y + 24.5, &time, 14.5, 700., white);
        p.text(tx + 10., pill.y + 24., &date, 13., 500., white.with_alpha(0.7));

        let secs = prefs::NOTICE_SECS
            .iter()
            .map(|s| (Action::NoticeSecs(*s), format!("{s} s"), self.prefs.notice_secs == *s))
            .collect();
        let y = self.group(
            p,
            (x0, stage.y + stage.h + 16., cw),
            "",
            vec![
                switch(tr("Abrir al pasar el puntero"), tr("Si lo apagas, se abre con un clic."), Switch::IslandHover),
                switch(tr("Mostrar la fecha"), tr("Junto a la hora, cuando la isla está en reposo."), Switch::IslandDate),
                switch(tr("Mostrar la música"), tr("Carátula y ritmo de lo que suena."), Switch::IslandMedia),
                Row { title: tr("Duración de los avisos"), desc: tr("Tiempo que una notificación queda a la vista."), control: Control::Choice(secs) },
            ],
        ) + 12.;
        // Qué vistas tiene la isla abierta; siempre queda al menos una.
        use crate::island::IslandTab;
        let views = IslandTab::ALL
            .into_iter()
            .map(|tab| {
                let desc = match tab {
                    IslandTab::Calendar => tr("El mes, con el día de hoy marcado."),
                    IslandTab::Ahora => tr("Lo que suena, con sus controles."),
                    IslandTab::Timer => tr("Cuenta atrás con duraciones rápidas."),
                    IslandTab::Avisos => tr("Las últimas notificaciones."),
                    IslandTab::Bandeja => tr("Archivos recientes."),
                };
                switch(tab.label(), desc, Switch::IslandView(tab))
            })
            .collect();
        self.group(p, (x0, y, cw), tr("Vistas de la isla"), views) + 12.
    }

    fn paint_games(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let meters = prefs::GAME_METERS
            .iter()
            .map(|(id, label)| (Action::GameMeter(id), tr(label).to_string(), self.prefs.game_meter == *id))
            .collect();
        let rows = vec![
            Row {
                title: tr("Medidor"),
                desc: tr("En una esquina mientras juegas. Super + F lo cambia."),
                control: Control::Choice(meters),
            },
            switch(tr("Avisos en silencio"), tr("Mientras juegas esperan en la isla y al salir te dice cuántos llegaron."), Switch::GameQuiet),
        ];
        let y = self.group(p, (x0, y0, cw), "", rows) + 12.;
        if self.played.is_empty() {
            return p.wrap(x0, y + 8., cw, tr("Al cerrar un juego, aquí queda cómo fue la partida."), 12., p.k.muted, 16.) + 8.;
        }
        let texts: Vec<String> = self
            .played
            .iter()
            .map(|s| {
                let minutes = (s.seconds / 60.).round().max(1.) as u64;
                let time = if minutes < 60 { format!("{minutes} min") } else { format!("{} h {} min", minutes / 60, minutes % 60) };
                let date = crate::clock::short_date(crate::clock::at(s.started as i64));
                format!("{date} · {time} · {}", trf("tirones: {} FPS", &[&format!("{:.0}", s.low)]))
            })
            .collect();
        let played = self.played.clone();
        let rows = played
            .iter()
            .zip(&texts)
            .map(|(s, desc)| Row { title: &s.name, desc, control: Control::Value(format!("{:.0} FPS", s.fps)) })
            .collect();
        self.group(p, (x0, y, cw), tr("Últimas partidas"), rows) + 12.
    }

    fn paint_motion(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let mut rows = vec![switch(
            tr("Animaciones"),
            tr("Si las apagas, ventanas, dock, caja de apps e isla cambian al instante."),
            Switch::Motion,
        )];
        if !self.prefs.reduced_motion {
            let speeds = prefs::SPEEDS
                .iter()
                .map(|(id, label, _)| (Action::Speed(id), tr(label).to_string(), self.prefs.speed == *id))
                .collect();
            rows.push(Row { title: tr("Velocidad"), desc: tr("Vale para todo el escritorio."), control: Control::Choice(speeds) });
        }
        self.group(p, (x0, y0, cw), "", rows) + 12.
    }

    /// Opciones que se eligen viendo un dibujo del escritorio.
    fn pictures(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32, title: &str, options: Vec<Picture>) -> f32 {
        let k = p.k;
        p.text(x0, y0 + 10., title, 13., 600., k.fg);
        let y = (y0 + 24.).round();
        let gap = 14.;
        let w = ((cw - gap * (options.len() as f32 - 1.)) / options.len() as f32).floor();
        let h = (w * 0.625).floor();
        for (i, o) in options.into_iter().enumerate() {
            let r = Rect::new((x0 + i as f32 * (w + gap)).round(), y, w, h);
            let picture = self.cached(&format!("{title}-{i}"), format!("{:?}", o.mini), (w, h), |c| o.mini.draw(c));
            p.c.draw_canvas(picture, r.x as i32, r.y as i32);
            outline(p, r, o.on);
            let label = ellipsis(p.t, o.label, w, 13., 600.);
            p.text_c(r.x + w / 2., y + h + 21., &label, 13., if o.on { 600. } else { 400. }, if o.on { k.fg } else { k.muted });
            self.widgets.push((Rect::new(r.x, y, w, h + 28.), o.action));
        }
        y + h + 40.
    }

    /// Filas en una tarjeta, separadas por una línea fina.
    fn group(&mut self, p: &mut P, (x, mut y, w): (f32, f32, f32), title: &str, rows: Vec<Row>) -> f32 {
        let k = p.k;
        if !title.is_empty() {
            p.text(x, y + 10., title, 13., 600., k.fg);
            y += 24.;
        }
        // Ancho de cada control; si no cabe junto al título, baja a otra línea.
        let sizes: Vec<(f32, bool, f32)> = rows
            .iter()
            .map(|row| {
                let aside = match &row.control {
                    Control::Switch(_) => 40.,
                    Control::Slider(..) => (w * 0.5).min(290.),
                    Control::Value(value) => p.t.measure(value, style(15., 600., k.fg)),
                    Control::Accents => Accent::ALL.len() as f32 * 32.,
                    Control::Choice(options) => {
                        options.iter().map(|o| p.t.measure(&o.1, style(13., 500., k.fg)) + 26.).sum::<f32>() + 4.
                    }
                };
                let label = p.t.measure(row.title, style(13.5, 500., k.fg));
                let below = label + aside + 56. > w;
                let text = if row.desc.is_empty() { 46. } else {
                    let room = w - 32. - if below { 0. } else { aside + 20. };
                    if p.t.measure(row.desc, style(12.5, 400., k.muted)) > room { 76. } else { 60. }
                };
                (aside, below, text)
            })
            .collect();
        let total: f32 = sizes.iter().map(|s| s.2 + if s.1 { 40. } else { 0. }).sum();
        p.c.fill_rounded(Rect::new(x, y, w, total), RADIUS, k.card);
        for (i, (item, (aside, below, text))) in rows.into_iter().zip(sizes).enumerate() {
            if i > 0 {
                p.c.fill_rect(Rect::new(x + 16., y, w - 32., 1.), k.line);
            }
            let r = Rect::new(x, y, w, text);
            row(p, r, item.title, item.desc, if below { 0. } else { aside + 20. });
            let (left, mid) = if below { (x + 16., y + text + 14.) } else { (x + w - 16. - aside, y + text / 2.) };
            match item.control {
                Control::Switch(which) => {
                    toggle(p.c, Rect::new(left, mid - 11., 40., 22.), which.read(&self.prefs), k);
                    self.widgets.push((r, Action::Toggle(which)));
                }
                Control::Choice(options) => {
                    p.c.fill_rounded(Rect::new(left, mid - 15., aside, 30.), 8., k.track);
                    let mut cx = left + 2.;
                    for (action, label, on) in options {
                        let s = Rect::new(cx, mid - 13., p.t.measure(&label, style(13., 500., k.fg)) + 26., 26.);
                        if on {
                            p.c.fill_rounded(s, 6., k.card_solid);
                        }
                        p.text_c(s.x + s.w / 2., mid + 4.5, &label, 13., 500., if on { k.fg } else { k.muted });
                        cx += s.w;
                        self.widgets.push((s, action));
                    }
                }
                Control::Value(value) => {
                    p.text_r(left + aside, mid + 5., &value, 15., 600., k.fg);
                }
                Control::Slider(filled, value, action) => {
                    p.text_r(left + aside, mid + 4.5, &value, 13., 500., k.muted);
                    let track = Rect::new(left + 8., mid - 2., aside - 70., 4.);
                    p.c.fill_rounded(track, 2., k.line_strong);
                    p.c.fill_rounded(Rect::new(track.x, track.y, (track.w * filled).max(4.), 4.), 2., k.accent);
                    let knob = track.x + track.w * filled;
                    p.c.fill_circle(knob, mid, 8.5, k.line_strong);
                    p.c.fill_circle(knob, mid, 8., Color::hex(0xffffff));
                    self.widgets.push((Rect::new(track.x - 10., mid - 16., track.w + 20., 32.), action(track)));
                }
                Control::Accents => {
                    for (i, a) in Accent::ALL.iter().enumerate() {
                        let cx = left + 16. + i as f32 * 32.;
                        if self.prefs.accent == a.id() {
                            p.c.stroke_rounded(Rect::new(cx - 12.5, mid - 12.5, 25., 25.), 12.5, 2., k.fg);
                        }
                        p.c.fill_circle(cx, mid, 8.5, a.rgb().into());
                        self.widgets.push((Rect::new(cx - 16., mid - 16., 32., 32.), Action::Accent(a.id())));
                    }
                }
            }
            y += text + if below { 40. } else { 0. };
        }
        y
    }

    /// Dibujo pequeño de un hueco; solo se repite si cambia `key` o el tamaño.
    fn cached(&mut self, slot: &str, key: String, (w, h): (f32, f32), draw: impl FnOnce(&mut Canvas)) -> &Canvas {
        let (w, h) = (w as usize, h as usize);
        let at = match self.thumbs.iter().position(|t| t.0 == slot) {
            Some(i) if self.thumbs[i].1 == key && (self.thumbs[i].2.width, self.thumbs[i].2.height) == (w, h) => i,
            found => {
                let mut c = Canvas::new(w, h);
                draw(&mut c);
                c.mask_rounded(Rect::new(0., 0., w as f32, h as f32), 8., 1.);
                let entry = (slot.to_string(), key, c);
                match found {
                    Some(i) => {
                        self.thumbs[i] = entry;
                        i
                    }
                    None => {
                        self.thumbs.push(entry);
                        self.thumbs.len() - 1
                    }
                }
            }
        };
        &self.thumbs[at].2
    }

    fn paint_storage(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let d = self.sys.disk.clone();
        let used = d.total.saturating_sub(d.free);
        let card = Rect::new(x0, y0, cw, 170.);
        p.c.fill_rounded(card, RADIUS, k.card);
        let big = format!("{:.1} GB", used as f64 / 1e9);
        let end = p.text(x0 + 20., y0 + 46., &big, 28., 700., k.fg);
        p.text(end + 8., y0 + 46., &trf("de {} GB", &[&format!("{:.0}", d.total as f64 / 1e9)]), 14., 500., k.muted);
        p.text_r(x0 + cw - 20., y0 + 44., &trf("{} libres", &[&fmt_bytes(d.free)]), 12.5, 400., k.muted);
        let other = if d.measured { used.saturating_sub(d.system + d.home + d.trash) } else { 0 };
        let parts = [
            (tr("Sistema y aplicaciones"), d.system, Color::hex(0x7d83a8)),
            (tr("Tus archivos"), d.home, Color::hex(0x1fa971)),
            (tr("Papelera"), d.trash, Color::hex(0xe5565f)),
            (tr("Otros"), other, k.accent),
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
            let value = if d.measured || i == 0 { fmt_bytes(*v) } else { tr("Midiendo…").into() };
            p.text_r(lx + colw - 16., ly, &value, 13., 500., k.muted);
        }
        let mut y = y0 + 184.;
        let r = Rect::new(x0, y, cw, 72.);
        let desc = if !d.measured {
            tr("Midiendo…").to_string()
        } else if d.trash_items > 0 {
            if d.trash_items == 1 { trf("1 elemento · {}", &[&fmt_bytes(d.trash)]) } else { trf("{} elementos · {}", &[&d.trash_items, &fmt_bytes(d.trash)]) }
        } else {
            tr("La papelera está vacía").to_string()
        };
        p.c.fill_rounded(r, RADIUS, k.card);
        row(p, r, tr("Papelera"), &desc, 110.);
        let b = Rect::new(r.x + r.w - 92., r.y + 18., 76., 36.);
        button(p, b, tr("Vaciar"), d.trash_items > 0);
        if d.trash_items > 0 {
            self.widgets.push((b, Action::EmptyTrash));
        }
        y += 84.;
        if let Some(m) = &self.message {
            p.text(x0, y + 8., m, 12.5, 500., k.accent_text);
            y += 24.;
        }
        p.wrap(x0, y + 4., cw, tr("Cifras reales del disco raíz. «Sistema y aplicaciones» es CairnOS y los programas de Nixpkgs; las apps de Flathub cuentan en «Tus archivos»."), 12., k.muted, 16.);
        y + 30.
    }

    fn paint_energy(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let e = self.energy.clone();
        let laptop = e.battery.is_some();
        let mut y = y0;
        if let Some(b) = e.battery {
            y = self.paint_battery(p, x0, y, cw, b) + 16.;
        }
        if !e.profiles.is_empty() {
            let options = e
                .profiles
                .iter()
                .map(|pr| (Action::Energy(EnergyPick::Profile(*pr)), tr(pr.label()).to_string(), e.profile == Some(*pr)))
                .collect();
            let desc = tr("Ahorro gasta menos batería; Rendimiento da más potencia y calienta más.");
            y = self.group(p, (x0, y, cw), "", vec![Row { title: tr("Perfil de energía"), desc, control: Control::Choice(options) }]) + 16.;
        }
        // Pantalla y suspensión: enchufado y, en un portátil, con batería.
        let supplies: &[(bool, &str)] = if laptop { &[(false, "Enchufado"), (true, "Con batería")] } else { &[(false, "")] };
        for (battery, title) in supplies {
            let (screen, suspend) = if *battery {
                (self.prefs.screen_off_battery, self.prefs.suspend_battery)
            } else {
                (self.prefs.screen_off_ac, self.prefs.suspend_ac)
            };
            let screen_options = prefs::SCREEN_OFF_MINUTES
                .iter()
                .map(|m| (Action::Energy(EnergyPick::ScreenOff { battery: *battery, minutes: *m }), energy::minutes_label(*m), screen == *m))
                .collect();
            let mut rows = vec![Row {
                title: tr("Apagar la pantalla"),
                desc: tr("Un vídeo en reproducción la mantiene encendida."),
                control: Control::Choice(screen_options),
            }];
            if e.can_suspend {
                let suspend_options = prefs::SUSPEND_MINUTES
                    .iter()
                    .map(|m| (Action::Energy(EnergyPick::Suspend { battery: *battery, minutes: *m }), energy::minutes_label(*m), suspend == *m))
                    .collect();
                rows.push(Row {
                    title: tr("Suspender"),
                    desc: tr("Al volver, todo sigue como lo dejaste."),
                    control: Control::Choice(suspend_options),
                });
            }
            y = self.group(p, (x0, y, cw), tr(title), rows) + 16.;
        }
        // Botones y tapa.
        let choice = |table: &[(&'static str, &'static str)], current: &str, pick: &dyn Fn(&'static str) -> EnergyPick| -> Vec<(Action, String, bool)> {
            table.iter().map(|(id, label)| (Action::Energy(pick(id)), tr(label).to_string(), current == *id)).collect()
        };
        let lid_table: Vec<(&'static str, &'static str)> =
            prefs::LID_ACTIONS.iter().copied().filter(|(id, _)| e.can_suspend || *id != "suspend").collect();
        let key_table: Vec<(&'static str, &'static str)> =
            prefs::POWER_KEY_ACTIONS.iter().copied().filter(|(id, _)| e.can_suspend || *id != "suspend").collect();
        let mut rows = Vec::new();
        if e.lid {
            if laptop {
                rows.push(Row {
                    title: tr("Al cerrar la tapa, enchufado"),
                    desc: "",
                    control: Control::Choice(choice(&lid_table, &self.prefs.lid_ac, &|a| EnergyPick::Lid { battery: false, action: a })),
                });
                rows.push(Row {
                    title: tr("Al cerrar la tapa, con batería"),
                    desc: "",
                    control: Control::Choice(choice(&lid_table, &self.prefs.lid_battery, &|a| EnergyPick::Lid { battery: true, action: a })),
                });
            } else {
                rows.push(Row {
                    title: tr("Al cerrar la tapa"),
                    desc: "",
                    control: Control::Choice(choice(&lid_table, &self.prefs.lid_ac, &|a| EnergyPick::Lid { battery: false, action: a })),
                });
            }
        }
        rows.push(Row {
            title: tr("Botón de encendido"),
            desc: tr("«Preguntar» abre el menú para suspender, reiniciar o apagar."),
            control: Control::Choice(choice(&key_table, &self.prefs.power_key, &|a| EnergyPick::PowerKey(a))),
        });
        y = self.group(p, (x0, y, cw), if e.lid { tr("Botones y tapa") } else { "" }, rows) + 16.;
        if laptop {
            let critical_table: Vec<(&'static str, &'static str)> =
                prefs::CRITICAL_ACTIONS.iter().copied().filter(|(id, _)| e.can_suspend || *id != "suspend").collect();
            let mut rows = Vec::new();
            if !e.profiles.is_empty() {
                rows.push(switch(tr("Ahorro automático"), tr("Por debajo del 20 % pasa al perfil Ahorro hasta que conectes el cargador."), Switch::AutoSaver));
            }
            rows.push(Row {
                title: tr("Batería casi vacía"),
                desc: tr("Qué hacer al bajar del 5 % sin cargador, antes de que se apague de golpe."),
                control: Control::Choice(choice(&critical_table, &self.prefs.critical, &|a| EnergyPick::Critical(a))),
            });
            y = self.group(p, (x0, y, cw), tr("Batería baja"), rows) + 16.;
            // Cómo se ve la batería en la barra.
            let rows = vec![
                Row {
                    title: tr("Forma de la pila"),
                    desc: "",
                    control: Control::Choice(choice(&prefs::BATTERY_SHAPES, &self.prefs.battery_shape, &|a| EnergyPick::BatteryShape(a))),
                },
                Row {
                    title: tr("Porcentaje"),
                    desc: tr("El estado de carga se ve siempre por el color y el rayo."),
                    control: Control::Choice(choice(&prefs::BATTERY_PERCENT, &self.prefs.battery_percent, &|a| EnergyPick::BatteryPercent(a))),
                },
                switch(tr("Avisos en la isla"), tr("Al conectar o quitar el cargador, con poca batería y al terminar de cargar."), Switch::BatteryAlerts),
            ];
            y = self.group(p, (x0, y, cw), tr("Indicador de batería en la barra"), rows) + 16.;
        }
        if let Some(m) = &self.message {
            p.text(x0, y + 4., m, 12.5, 500., k.accent_text);
            y += 22.;
        }
        y
    }

    /// Tarjeta con la carga de la batería y si está cargando.
    fn paint_battery(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32, b: crate::controls::Battery) -> f32 {
        let k = p.k;
        let card = Rect::new(x0, y0, cw, 86.);
        p.c.fill_rounded(card, RADIUS, k.card);
        let icon = if b.charging { "BatteryCharging" } else { "BatteryFull" };
        crate::icon::draw(p.c, icon, Rect::new(x0 + 18., y0 + 18., 22., 22.), 1.8, k.accent_text);
        p.text(x0 + 50., y0 + 36., &format!("{} %", b.percent), 20., 700., k.fg);
        let state = match (b.full, b.charging, b.minutes) {
            (true, _, _) => tr("Cargada").to_string(),
            (_, true, Some(m)) => trf("Cargando · llena en {}", &[&crate::controls::duration(m)]),
            (_, true, None) => tr("Cargando").to_string(),
            (_, false, Some(m)) => trf("Con batería · quedan {}", &[&crate::controls::duration(m)]),
            (_, false, None) => tr("Con batería").to_string(),
        };
        p.text_r(x0 + cw - 18., y0 + 35., &state, 13., 500., k.muted);
        let bar = Rect::new(x0 + 18., y0 + 56., cw - 36., 8.);
        p.c.fill_rounded(bar, 4., k.track);
        let low = b.percent <= prefs::LOW_PERCENT && !b.charging;
        let fill = if low { Color::hex(0xe5484d) } else { k.accent };
        p.c.fill_rounded(Rect::new(bar.x, bar.y, (bar.w * b.percent as f32 / 100.).max(8.), bar.h), 4., fill);
        y0 + card.h
    }

    fn paint_updates(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        // Lo que ya vio el sistema por su cuenta: sin pulsar «Buscar».
        self.update.preload();
        let y = self.paint_update(p, x0, y0, cw) + 12.;
        let rows = [
            (
                tr("Paquetes firmados"),
                if self.sys.signed_repo { tr("pacman exige la firma de cada paquete y de la base de datos.") } else { tr("pacman no exige firmas: revisa /etc/pacman.conf.") },
                Some(self.sys.signed_repo),
            ),
            (tr("Sin cerrar la sesión"), tr("El escritorio pasa a la versión nueva al momento; un núcleo nuevo se usa al reiniciar."), None),
        ];
        status_rows(p, x0, y, cw, &rows)
    }

    fn paint_security(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let rows = [
            (
                tr("Cifrado de almacenamiento"),
                if self.sys.encrypted { tr("El disco está cifrado.") } else { tr("El disco no está cifrado. Se elige al instalar.") },
                Some(self.sys.encrypted),
            ),
            (tr("Aplicaciones aisladas"), tr("Cada app con ventana se abre en su propio encierro, con los permisos que ves en Aplicaciones."), Some(true)),
            (tr("Contraseña para cambiar el sistema"), tr("Actualizar CairnOS o arrancar servicios pide la contraseña de un administrador."), Some(true)),
        ];
        let mut y = status_rows(p, x0, y0, cw, &rows) + 14.;
        let options = [0, 1, 5, 10, 15, 30].into_iter().map(|minutes| (
            Action::Energy(EnergyPick::Lock(minutes)), energy::minutes_label(minutes), self.prefs.lock_minutes == minutes
        )).collect();
        y = self.group(p, (x0, y, cw), tr("Sesión"), vec![
            Row { title: tr("Bloquear por inactividad"), desc: tr("Super + L bloquea ahora. Antes de suspender se bloquea siempre."), control: Control::Choice(options) },
            switch(tr("Reabrir las ventanas al entrar"), tr("Recupera las apps y su colocación. Cada app recupera sus documentos si lo admite."), Switch::RestoreSession),
        ]) + 14.;
        p.wrap(x0, y + 4., cw, tr("CairnOS no recopila datos: no sabe qué haces con tu equipo ni lo envía a ningún sitio."), 12., k.muted, 16.);
        y + 30.
    }

    /// Ventana sobre Ajustes que pide la contraseña para instalar la actualización:
    /// qué se va a instalar, la contraseña y los botones.
    fn paint_update_password(&mut self, p: &mut P, w: f32, h: f32) {
        use update::Press as U;
        let k = p.k;
        let Some(typed) = self.update.password.as_ref() else { return };
        let (wrong, reveal) = (self.update.wrong, self.update.reveal);
        let red = Color::hex(0xd63a45);
        let white = Color::hex(0xffffff);
        // Velo del prototipo: todo lo de debajo queda tapado y no recibe clics.
        p.c.fill_rect(Rect::new(0., 0., w, h), Color::hex(0x080a22).with_alpha(0.5));
        self.widgets.push((Rect::new(0., 0., w, h), Action::Focus(Field::UpdatePassword)));

        let offer: Vec<(String, String, String)> = self.update.offer.iter().take(4).cloned().collect();
        let reboot = offer.iter().any(|o| o.0 == "cairn-kernel" || o.0 == "cairn-bootloader");
        let main = offer.iter().find(|o| o.0 == "cairn-desktop").or(offer.first()).cloned();
        let cw = 460_f32.min(w - 32.);
        let sub = if reboot {
            tr("El escritorio se actualiza al momento; el núcleo, al reiniciar.")
        } else {
            tr("Se aplica al momento, sin cerrar la sesión.")
        };
        let hero_h = if p.t.measure(sub, style(12.5, 400., k.muted)) > cw - 40. - 72. { 64. } else { 56. };
        let list_h = if offer.is_empty() { 0. } else { offer.len() as f32 * 34. + 8. + 16. };
        let note_h = if reboot { 22. } else { 0. };
        let ch = 52. + 20. + hero_h + 16. + list_h + note_h + 22. + 42. + 26. + 16. + 64.;
        let r = Rect::new(((w - cw) / 2.).round(), ((h - ch) / 2.).max(16.).round(), cw, ch);
        p.c.drop_shadow(r, 18., crate::paint::Shadow { offset_x: 0., offset_y: 24., blur: 48., spread: -12., color: Color::hex(0x000000).with_alpha(0.5) });
        p.c.fill_rounded(r, 18., k.menu);
        p.c.stroke_rounded(r, 18., 1., k.line_strong);
        self.widgets.push((r, Action::Focus(Field::UpdatePassword)));

        // Cabecera con su botón de cerrar.
        let (x, inner) = (r.x + 20., cw - 40.);
        p.text(x, r.y + 32., tr("Actualizar CairnOS"), 14., 600., k.fg);
        let close = Rect::new(r.x + cw - 12. - 32., r.y + 10., 32., 32.);
        if self.hover.and_then(|i| self.widgets.get(i)).is_some_and(|(b, a)| *a == Action::Update(U::Cancel) && *b == close) {
            p.c.fill_rounded(close, 9., k.card_hover);
        }
        crate::icon::draw(p.c, "X", Rect::new(close.x + 7., close.y + 7., 18., 18.), 1.8, k.muted);
        self.widgets.push((close, Action::Update(U::Cancel)));
        p.c.fill_rect(Rect::new(r.x, r.y + 52., cw, 1.), k.line);

        // Qué se instala.
        let mut y = r.y + 52. + 20.;
        let tile = Rect::new(x, y, 56., 56.);
        let (top, bottom) = (k.accent.mix(white, 0.18), k.accent.mix(Color::hex(0x080a22), 0.35));
        p.c.fill_rounded_with(tile, 15., |t| top.mix(bottom, t));
        crate::topbar::draw_cairn_mark(p.c, Rect::new(tile.x + 13., tile.y + 13., 30., 30.), 1.);
        let new = main.as_ref().map_or(String::new(), |o| o.2.clone());
        let title = if new.is_empty() { tr("Versión nueva").to_owned() } else { trf("Versión {}", &[&new]) };
        let title = ellipsis(p.t, &title, inner - 72., 17., 700.);
        p.text(x + 72., y + if hero_h > 56. { 21. } else { 25. }, &title, 17., 700., k.fg);
        p.wrap(x + 72., y + if hero_h > 56. { 41. } else { 45. }, inner - 72., sub, 12.5, k.muted, 16.);
        y += hero_h + 16.;
        if !offer.is_empty() {
            let list = Rect::new(x, y, inner, offer.len() as f32 * 34. + 8.);
            p.c.fill_rounded(list, 12., k.card);
            for (i, (name, old, new)) in offer.iter().enumerate() {
                let ry = list.y + 4. + i as f32 * 34.;
                if i > 0 {
                    p.c.fill_rect(Rect::new(list.x + 12., ry, list.w - 24., 1.), k.line);
                }
                let (icon, label) = match name.as_str() {
                    "cairn-desktop" => ("Monitor", tr("Escritorio")),
                    "cairn-kernel" => ("Cpu", tr("Núcleo")),
                    "cairn-boot" | "cairn-bootloader" => ("HardDrive", tr("Arranque")),
                    "cairn-keyring" => ("ShieldCheck", tr("Claves de firma")),
                    other => ("Box", other),
                };
                crate::icon::draw(p.c, icon, Rect::new(list.x + 12., ry + 9., 16., 16.), 1.8, k.accent_text);
                p.text(list.x + 38., ry + 22., label, 13., 500., k.fg);
                let change = if old.is_empty() { new.clone() } else { format!("{old}  →  {new}") };
                let change = ellipsis(p.t, &change, list.w * 0.62, 12., 500.);
                p.text_r(list.x + list.w - 12., ry + 22., &change, 12., 500., k.muted);
            }
            y += list.h + 16.;
        }
        if reboot {
            crate::icon::draw(p.c, "Info", Rect::new(x, y - 10., 14., 14.), 1.8, k.muted);
            p.text(x + 20., y + 1., tr("Si el núcleo nuevo no arranca, el equipo vuelve solo al anterior."), 12., 400., k.muted);
            y += note_h;
        }

        // Contraseña.
        p.text(x, y + 12., tr("Contraseña de administrador"), 12., 600., k.muted);
        y += 22.;
        let field_r = Rect::new(x, y, inner, 42.);
        let shown = if reveal { typed.clone() } else { "•".repeat(typed.chars().count()) };
        field(p, field_r, "Lock", &shown, tr("Escribe tu contraseña"), self.focus == Some(Field::UpdatePassword));
        if wrong {
            p.c.stroke_rounded(field_r, 10., 2., red);
        }
        let eye = Rect::new(field_r.x + field_r.w - 40., field_r.y + 5., 32., 32.);
        crate::icon::draw(p.c, if reveal { "EyeOff" } else { "Eye" }, Rect::new(eye.x + 8., eye.y + 8., 16., 16.), 1.8, k.muted);
        self.widgets.push((field_r, Action::Focus(Field::UpdatePassword)));
        self.widgets.push((eye, Action::Update(U::Reveal)));
        y += 42.;
        let (hint, ink) = if wrong {
            (tr("Contraseña incorrecta. Inténtalo de nuevo."), red)
        } else {
            (tr("Se usa solo para esta actualización y no se guarda."), k.muted)
        };
        p.text(x, y + 19., hint, 12., 500., ink);

        // Pie con los botones.
        let foot = r.y + ch - 64.;
        p.c.fill_rect(Rect::new(r.x, foot, cw, 1.), k.line);
        let ready = !typed.is_empty();
        let ok_w = p.t.measure(tr("Instalar"), style(13., 600., k.fg)) + 56.;
        let no_w = p.t.measure(tr("Cancelar"), style(13., 600., k.fg)) + 36.;
        let ok = Rect::new(r.x + cw - 20. - ok_w, foot + 14., ok_w, 36.);
        let no = Rect::new(ok.x - 10. - no_w, foot + 14., no_w, 36.);
        button(p, no, tr("Cancelar"), true);
        self.widgets.push((no, Action::Update(U::Cancel)));
        p.c.fill_rounded(ok, 9., if ready { k.accent } else { k.track });
        let ink = if ready { white } else { k.muted };
        let label_w = p.t.measure(tr("Instalar"), style(13., 600., ink));
        let lx = ok.x + (ok.w - label_w - 22.) / 2.;
        crate::icon::draw(p.c, "Download", Rect::new(lx, ok.y + 10., 16., 16.), 2., ink);
        p.text(lx + 22., ok.y + 23., tr("Instalar"), 13., 600., ink);
        if ready {
            self.widgets.push((ok, Action::Update(U::Answer)));
        }
    }

    /// Tarjeta de Actualizaciones: si hay versión nueva, el avance, la contraseña y qué hacer al final.
    fn paint_update(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        use crate::controls::Power;
        use update::{Finish, Press as U, State};
        let k = p.k;
        let red = Color::hex(0xe5484d);
        let u = &self.update;
        let current = match self.sys.packages.iter().find(|p| p.name == "cairn-desktop") {
            Some(p) => trf("Versión {}.", &[&p.version]),
            None => String::new(),
        };
        let join = |a: &str, b: &str| if a.is_empty() { b.to_owned() } else { format!("{a} {b}") };
        let (mut desc, mut problem) = match &u.state {
            State::Unknown | State::Checking => (join(&current, tr("Buscando si hay una versión nueva…")), false),
            State::UpToDate | State::Done(Finish::Nothing) => (join(&current, tr("Está al día.")), false),
            State::Available => {
                let new = u.offer.iter().find(|o| o.0 == "cairn-desktop").or(u.offer.first()).map_or("", |o| o.2.as_str());
                (join(&current, &trf("Hay una versión nueva: {}.", &[&new])), false)
            }
            State::Live => (tr("En la sesión live del USB no se actualiza: los cambios se pierden al apagar. Instala CairnOS para actualizarlo.").into(), false),
            State::Unreachable(e) => (trf("No se pudo buscar: {}", &[e]), true),
            State::Working { step, download, .. } => (
                match (step.as_str(), download) {
                    ("descargar", Some((done, total))) => trf("Descargando: {} de {}", &[&fmt_bytes(*done), &fmt_bytes(*total)]),
                    ("descargar", None) => tr("Descargando…").into(),
                    ("buscar", _) => tr("Buscando la versión nueva…").into(),
                    ("comprobar", _) => tr("Comprobando…").into(),
                    ("instalar", _) => tr("Instalando…").into(),
                    ("terminar", _) => tr("Terminando…").into(),
                    _ => tr("Actualizando…").into(),
                },
                false,
            ),
            State::Done(Finish::Desktop) => (tr("Actualizado. El escritorio ya usa la versión nueva; las apps abiertas, al volver a abrirlas.").into(), false),
            State::Done(Finish::Reboot) => (tr("Actualizado. El núcleo nuevo se usará la próxima vez que reinicies; si no arranca, vuelve solo al anterior.").into(), false),
            State::Failed(e) => (trf("No se pudo actualizar: {}", &[e]), true),
        };
        if u.password.is_some() {
            (desc, problem) = (tr("Esperando tu contraseña…").into(), false);
        }
        let action: Option<(&str, Action, bool)> = match &u.state {
            _ if u.password.is_some() => None,
            State::UpToDate | State::Done(Finish::Nothing) => Some((tr("Volver a buscar"), Action::Update(U::Check), false)),
            State::Unreachable(_) => Some((tr("Reintentar"), Action::Update(U::Check), false)),
            State::Available => Some((tr("Actualizar"), Action::Update(U::Start), true)),
            State::Failed(_) => Some((tr("Reintentar"), Action::Update(U::Start), true)),
            State::Done(Finish::Desktop) => Some((tr("Volver a buscar"), Action::Update(U::Check), false)),
            State::Done(Finish::Reboot) => Some((tr("Reiniciar ahora"), Action::Power(Power::Restart), true)),
            _ => None,
        };
        let aside = match action {
            Some((label, ..)) => (p.t.measure(label, style(13., 600., k.fg)) + 32.).max(92.),
            None => 100.,
        };
        let head = if p.t.measure(&desc, style(12.5, 400., k.muted)) > cw - 32. - aside { 76. } else { 60. };
        let working = matches!(u.state, State::Working { .. });
        let extra = if working && u.password.is_none() { 22. } else { 0. };
        p.c.fill_rounded(Rect::new(x0, y0, cw, head + extra), RADIUS, k.card);
        row_colored(p, Rect::new(x0, y0, cw, head), "CairnOS", &desc, aside, if problem { red } else { k.muted });
        if let Some((label, action, accent)) = action {
            let b = Rect::new(x0 + cw - 16. - aside, y0 + head / 2. - 18., aside, 36.);
            if accent {
                p.c.fill_rounded(b, 8., k.accent);
                p.text_c(b.x + b.w / 2., b.y + 23., label, 13., 600., Color::hex(0xffffff));
            } else {
                button(p, b, label, true);
            }
            self.widgets.push((b, action));
        } else if u.state == State::Checking {
            p.text_r(x0 + cw - 16., y0 + head / 2. + 5., tr("Buscando…"), 13., 500., k.muted);
        } else if let (true, Some(f), None) = (working, u.fraction(), &u.password) {
            p.text_r(x0 + cw - 16., y0 + head / 2. + 5., &format!("{:.0} %", f * 100.), 13., 600., k.fg);
        }
        if working && u.password.is_none() {
            let bar = Rect::new(x0 + 16., y0 + head - 2., cw - 32., 6.);
            p.c.fill_rounded(bar, 3., k.track);
            // Sin cifras, un tramo que avanza con el reloj indica que sigue trabajando.
            match u.fraction() {
                Some(f) => p.c.fill_rounded(Rect::new(bar.x, bar.y, (bar.w * f).max(6.), bar.h), 3., k.accent),
                None => {
                    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_millis() as f32 / 1000.);
                    let w = bar.w * 0.25;
                    let x = bar.x + (bar.w - w) * ((t * 0.6).sin() * 0.5 + 0.5);
                    p.c.fill_rounded(Rect::new(x, bar.y, w, bar.h), 3., k.accent);
                }
            }
        }
        y0 + head + extra
    }

    fn paint_shortcuts(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let groups: [(&str, &[(&str, &[&str])]); 3] = [
            (
                tr("Ventanas"),
                &[
                    (tr("Cambiar de ventana"), &["Super", "Tab"]),
                    (tr("Cerrar menús y el lanzador"), &["Esc"]),
                    (tr("Llevar la ventana a la otra pantalla"), &["Super", tr("Mayús"), "← / →"]),
                ],
            ),
            (
                tr("Espacios de trabajo"),
                &[
                    (tr("Espacio anterior · siguiente"), &["Ctrl", "Alt", "← / →"]),
                    (tr("Llevar la ventana al espacio vecino"), &["Ctrl", "Alt", tr("Mayús"), "← / →"]),
                ],
            ),
            (
                tr("Sistema"),
                &[
                    (tr("Buscar aplicaciones"), &["Super", tr("Espacio")]),
                    (tr("Cambiar de teclado"), &["Super", tr("Mayús"), tr("Espacio")]),
                    (tr("Extender o duplicar las pantallas"), &["Super", "P"]),
                    (tr("Historial del portapapeles"), &["Super", "V"]),
                    (tr("Modo consola"), &["Super", "G"]),
                    (tr("Medidor de juegos"), &["Super", "F"]),
                    (tr("Cambiar a la consola 1–12"), &["Ctrl", "Alt", "F1–F12"]),
                    (tr("Cerrar la sesión"), &["Super", "Q"]),
                ],
            ),
        ];
        let mut y = y0;
        for (g, rows) in groups {
            let card = Rect::new(x0, y, cw, 34. + rows.len() as f32 * 44.);
            p.c.fill_rounded(card, RADIUS, k.card);
            p.text(x0 + 16., y + 24., tr(g), 12., 600., k.muted);
            for (i, (label, keys)) in rows.iter().enumerate() {
                let ry = y + 34. + i as f32 * 44.;
                if i > 0 {
                    p.c.fill_rect(Rect::new(x0 + 16., ry, cw - 32., 1.), k.line);
                }
                p.text(x0 + 16., ry + 27., tr(label), 13.5, 500., k.fg);
                let mut kx = x0 + cw - 16.;
                for key in keys.iter().rev() {
                    let key = tr(key);
                    let kw = p.t.measure(key, style(11.5, 600., k.fg)) + 14.;
                    kx -= kw.max(24.);
                    let kr = Rect::new(kx, ry + 10., kw.max(24.), 24.);
                    p.c.fill_rounded(kr, 6., k.track);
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
        p.c.fill_rounded(card, RADIUS, k.card);
        let cx = x0 + cw / 2.;
        let icon = Rect::new(cx - 42., y0 + 24., 84., 84.);
        p.c.fill_rounded(icon, 20., k.accent);
        crate::topbar::draw_cairn_mark(p.c, Rect::new(icon.x + 20., icon.y + 20., 44., 44.), 1.);
        p.text_c(cx, y0 + 142., "Cairn OS", 26., 700., k.fg);
        p.text_c(cx, y0 + 168., tr("Tu sistema. Tus reglas."), 14., 400., k.muted);
        let mut y = y0 + 214.;
        let rows = [
            (tr("Versión"), self.sys.version.clone()),
            (tr("Núcleo"), format!("Linux {}", self.sys.kernel)),
            (tr("Equipo"), self.sys.host.clone()),
            (tr("Procesador"), self.sys.cpu.clone()),
            (tr("Memoria"), format!("{:.1} GB", self.sys.memory as f64 / 1073741824.)),
            (tr("Disco"), format!("{:.0} GB", self.sys.disk.total as f64 / 1e9)),
        ];
        y = kv_card(p, x0, y, cw, None, &rows);
        let keyboards = self.keyboard_names();
        let p_ = &self.prefs;
        let digest = [
            (tr("Idioma"), crate::i18n::language().name.into()),
            (tr("Teclado"), keyboards),
            (tr("Hora"), if p_.clock_24h { tr("24 horas").into() } else { tr("12 horas").into() }),
            (tr("Apariencia"), format!("{} · {}", tr(p_.mode.label()), tr(prefs::label(&prefs::ACCENT_LABELS, &p_.accent)))),
            (tr("Fondo"), (if p_.wallpaper.starts_with("custom-") { tr("Mi imagen") } else { tr(prefs::label(&prefs::WALLPAPERS, &p_.wallpaper)) }).into()),
            (tr("Panel y dock"), prefs::DOCKS.iter().find(|d| d.0 == p_.dock).map_or("", |d| tr(d.1)).into()),
            (tr("Transparencia"), format!("{} %", p_.transparency)),
        ];
        kv_card(p, x0, y + 14., cw, Some(tr("Tu configuración")), &digest)
    }

    fn segmented(&mut self, p: &mut P, x: f32, y: f32, w: f32, opts: &[(Action, &str, Option<&str>, bool)]) {
        let k = p.k;
        p.c.fill_rounded(Rect::new(x, y + 6., w, 32.), 8., k.track);
        let n = opts.len() as f32;
        let sw = (w - 4.) / n;
        for (i, (a, label, icon, on)) in opts.iter().enumerate() {
            let s = Rect::new(x + 2. + i as f32 * sw, y + 8., sw, 28.);
            if *on {
                p.c.fill_rounded(s, 6., k.card_solid);
            }
            let tw = p.t.measure(label, style(13., 500., k.fg)) + if icon.is_some() { 22. } else { 0. };
            let mut tx = s.x + (s.w - tw) / 2.;
            let col = if *on { k.fg } else { k.muted };
            if let Some(ic) = icon {
                crate::icon::draw(p.c, ic, Rect::new(tx, s.y + 6., 16., 16.), 2., col);
                tx += 22.;
            }
            p.text(tx, s.y + 19., label, 13., 500., col);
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
    /// Arco con extremos redondos. Con cifras parte de las doce, sin ellas gira.
    pub(crate) fn ring(&mut self, x: f32, y: f32, radius: f32, fraction: Option<f32>, seconds: f32) {
        use std::f32::consts::TAU;
        let start = if fraction.is_some() { 0. } else { (seconds * 0.85).fract() * TAU };
        let sweep = fraction.unwrap_or(0.26).clamp(0., 1.) * TAU;
        let half = (radius * 0.105).clamp(1.45, 2.4);
        let extent = radius + half + 1.;
        let end = start + sweep;
        let caps = [start, end].map(|a| (radius * a.sin(), -radius * a.cos()));
        for py in (y - extent).max(0.) as usize..((y + extent).ceil() as usize).min(self.c.height) {
            for px in (x - extent).max(0.) as usize..((x + extent).ceil() as usize).min(self.c.width) {
                let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                let d = (dx.hypot(dy) - radius).abs();
                let coverage = half + 0.5 - d;
                if coverage <= 0. { continue }
                self.c.blend(px, py, self.k.accent.with_alpha(0.18), coverage);
                if sweep == 0. { continue }
                let dist = if (dx.atan2(-dy) - start).rem_euclid(TAU) <= sweep { d } else {
                    caps.map(|(a,b)| (dx-a).hypot(dy-b)).into_iter().fold(f32::INFINITY, f32::min)
                };
                self.c.blend(px, py, self.k.accent, half + 0.5 - dist);
            }
        }
    }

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

/// Avatar con iniciales y el color elegido.
fn avatar(p: &mut P, d: &Desktop, photo: &portrait::Portrait, cx: f32, cy: f32, r: f32) {
    let base: Color = Accent::ALL.iter().find(|a| a.id() == d.avatar).map_or(Accent::Violeta, |a| *a).rgb().into();
    p.c.fill_circle(cx, cy, r, base);
    if photo.draw(p.c, cx, cy, r) { return; }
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
    let radius = if r.h < 40. { 8. } else { 10. };
    p.c.fill_rounded(r, radius, k.card);
    p.c.stroke_rounded(r, radius, if focused { 2. } else { 1. }, if focused { k.accent } else { k.line });
    let small = r.h < 40.;
    let is = if small { 14. } else { 18. };
    crate::icon::draw(p.c, icon, Rect::new(r.x + 12., r.y + (r.h - is) / 2., is, is), 1.8, k.muted);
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

/// Título y descripción (hasta dos líneas) a la izquierda de una fila, dejando
/// `aside` píxeles a la derecha para su control.
fn row(p: &mut P, r: Rect, title: &str, desc: &str, aside: f32) {
    let muted = p.k.muted;
    row_colored(p, r, title, desc, aside, muted);
}

fn row_colored(p: &mut P, r: Rect, title: &str, desc: &str, aside: f32, ink: Color) {
    let k = p.k;
    let (x, room) = (r.x + 16., r.w - 32. - aside);
    if desc.is_empty() {
        p.text(x, r.y + r.h / 2. + 5., title, 13.5, 500., k.fg);
        return;
    }
    let one = p.t.measure(desc, style(12.5, 400., k.muted)) <= room;
    let top = r.y + r.h / 2. - if one { 4. } else { 12. };
    p.text(x, top, title, 13.5, 500., k.fg);
    p.wrap(x, top + 18., room, desc, 12.5, ink, 16.);
}

pub(crate) fn toggle(c: &mut Canvas, r: Rect, on: bool, k: &Kit) {
    c.fill_rounded(r, r.h / 2., if on { k.accent } else { k.line_strong });
    let knob = if on { r.x + r.w - r.h / 2. } else { r.x + r.h / 2. };
    c.fill_circle(knob, r.y + r.h / 2., r.h / 2. - 3., Color::hex(0xffffff));
}

pub(crate) fn button(p: &mut P, r: Rect, label: &str, enabled: bool) {
    let k = p.k;
    p.c.fill_rounded(r, 8., k.track);
    p.text_c(r.x + r.w / 2., r.y + r.h / 2. + 5., label, 13., 600., if enabled { k.fg } else { k.muted });
}

/// Tarjeta con filas de estado: título, explicación y, si lo hay, «Activo» o «No».
fn status_rows(p: &mut P, x0: f32, y0: f32, cw: f32, rows: &[(&str, &str, Option<bool>)]) -> f32 {
    let k = p.k;
    let heights: Vec<f32> = rows
        .iter()
        .map(|(_, desc, _)| if p.t.measure(desc, style(12.5, 400., k.muted)) > cw - 116. { 76. } else { 60. })
        .collect();
    p.c.fill_rounded(Rect::new(x0, y0, cw, heights.iter().sum()), RADIUS, k.card);
    let mut y = y0;
    for (i, ((title, desc, on), height)) in rows.iter().zip(heights).enumerate() {
        if i > 0 {
            p.c.fill_rect(Rect::new(x0 + 16., y, cw - 32., 1.), k.line);
        }
        row(p, Rect::new(x0, y, cw, height), title, desc, 100.);
        if let Some(on) = on {
            let label = if *on { tr("Activo") } else { tr("No") };
            p.text_r(x0 + cw - 16., y + height / 2. + 5., label, 13., 500., if *on { k.fg } else { k.muted });
        }
        y += height;
    }
    y
}

fn kv_card(p: &mut P, x: f32, y: f32, w: f32, head: Option<&str>, rows: &[(&str, String)]) -> f32 {
    let k = p.k;
    let top = if head.is_some() { 30. } else { 4. };
    let card = Rect::new(x, y, w, top + rows.len() as f32 * 40. + 4.);
    p.c.fill_rounded(card, RADIUS, k.card);
    if let Some(h) = head {
        p.text(x + 16., y + 22., h, 12., 600., k.muted);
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

/// Borde de un dibujo: del color de acento si es el elegido.
fn outline(p: &mut P, r: Rect, on: bool) {
    let k = p.k;
    if on {
        p.c.stroke_rounded(Rect::new(r.x - 4., r.y - 4., r.w + 8., r.h + 8.), 12., 2., k.accent);
    } else {
        p.c.stroke_rounded(r, 8., 1., k.line);
    }
}

/// Una opción con su dibujo.
struct Picture<'a> {
    action: Action,
    label: &'a str,
    on: bool,
    mini: Mini,
}

/// El escritorio en pequeño con unas preferencias dadas.
#[derive(Debug, Clone)]
struct Mini {
    mode: Mode,
    accent: String,
    wallpaper: String,
    dock: String,
    /// Vista de la caja abierta; vacía, se ve una ventana.
    launcher: String,
}

impl Mini {
    fn of(p: &Desktop) -> Self {
        Self { mode: p.mode, accent: p.accent.clone(), wallpaper: p.wallpaper.clone(), dock: p.dock.clone(), launcher: String::new() }
    }

    fn draw(&self, c: &mut Canvas) {
        if self.mode != Mode::Auto {
            return self.scene(c, self.mode);
        }
        // Automático: mitad de día, mitad de noche.
        self.scene(c, Mode::Light);
        let mut night = Canvas::new(c.width, c.height);
        self.scene(&mut night, Mode::Dark);
        for y in 0..c.height {
            let row = y * c.width;
            c.data[row + c.width / 2..row + c.width].copy_from_slice(&night.data[row + c.width / 2..row + c.width]);
        }
    }

    fn scene(&self, c: &mut Canvas, mode: Mode) {
        let k = Kit::new(&prefs::theme(&Desktop { mode, accent: self.accent.clone(), ..Desktop::default() }));
        let (w, h) = (c.width as f32, c.height as f32);
        let u = w / 200.;
        let glass = k.bg.with_alpha(0.86);
        let icon = k.fg.with_alpha(0.5);
        crate::wallpaper::draw(c, &self.wallpaper);
        let icons = |c: &mut Canvas, x: f32, y: f32, (cols, rows): (usize, usize), size: f32, gap: f32| {
            for i in 0..cols * rows {
                let (dx, dy) = ((i % cols) as f32 * (size + gap), (i / cols) as f32 * (size + gap));
                c.fill_rounded(Rect::new(x + dx, y + dy, size, size), size * 0.28, icon);
            }
        };
        if self.launcher != "completa" {
            let win = Rect::new(w * 0.22, h * 0.22, w * 0.56, h * 0.46);
            let veil = if self.launcher.is_empty() { 1. } else { 0.45 };
            c.fill_rounded(win, 5. * u, glass.with_alpha(0.86 * veil));
            c.fill_rounded(Rect::new(win.x + 8. * u, win.y + 10. * u, win.w * 0.4, 4. * u), 2. * u, k.fg.with_alpha(0.8 * veil));
            for (row, part) in [0.8, 0.62].into_iter().enumerate() {
                let y = win.y + (20. + row as f32 * 7.) * u;
                c.fill_rounded(Rect::new(win.x + 8. * u, y, win.w * part, 2.5 * u), 1.2 * u, k.fg.with_alpha(0.3 * veil));
            }
            if self.launcher.is_empty() {
                c.fill_rounded(Rect::new(win.x + win.w - 30. * u, win.y + win.h - 14. * u, 22. * u, 7. * u), 2.5 * u, k.accent);
            }
        }
        match self.launcher.as_str() {
            "completa" => {
                c.fill_rect(Rect::new(0., 0., w, h), k.bg.with_alpha(0.6));
                c.fill_rounded(Rect::new(w * 0.5 - 28. * u, h * 0.14, 56. * u, 8. * u), 3. * u, k.fg.with_alpha(0.18));
                icons(c, w * 0.5 - 59. * u, h * 0.32, (6, 3), 13. * u, 8. * u);
            }
            "compacta" => {
                let panel = match self.dock.as_str() {
                    "lateral" => Rect::new(26. * u, h * 0.5 - 37. * u, 68. * u, 74. * u),
                    _ => Rect::new(w * 0.5 - 34. * u, h - 100. * u, 68. * u, 74. * u),
                };
                c.fill_rounded(panel, 6. * u, k.bg.with_alpha(0.96));
                c.fill_rounded(Rect::new(panel.x + 6. * u, panel.y + 6. * u, panel.w - 12. * u, 8. * u), 3. * u, k.fg.with_alpha(0.14));
                icons(c, panel.x + 7. * u, panel.y + 21. * u, (4, 3), 9. * u, 6. * u);
            }
            "buscador" => {
                let bar = Rect::new(w * 0.5 - 48. * u, h * 0.28, 96. * u, 46. * u);
                c.fill_rounded(bar, 6. * u, k.bg.with_alpha(0.96));
                c.fill_rounded(Rect::new(bar.x + 8. * u, bar.y + 7. * u, 34. * u, 4. * u), 2. * u, k.fg.with_alpha(0.75));
                c.fill_rounded(Rect::new(bar.x + 4. * u, bar.y + 17. * u, bar.w - 8. * u, 11. * u), 3. * u, k.fg.with_alpha(0.12));
                for row in 0..2 {
                    let y = bar.y + (19. + row as f32 * 13.) * u;
                    icons(c, bar.x + 8. * u, y, (1, 1), 7. * u, 0.);
                    c.fill_rounded(Rect::new(bar.x + 20. * u, y + 2. * u, 40. * u, 3. * u), 1.5 * u, k.fg.with_alpha(0.4));
                }
            }
            _ => {}
        }
        // Barra de arriba con la isla, y el dock.
        if self.dock != "barra" {
            c.fill_rounded(Rect::new(w * 0.5 - 20. * u, 4. * u, 40. * u, 8. * u), 4. * u, Color::hex(0x000000));
        }
        match self.dock.as_str() {
            "barra" => {
                c.fill_rect(Rect::new(0., h - 14. * u, w, 14. * u), glass);
                icons(c, w * 0.5 - 30. * u, h - 11. * u, (5, 1), 8. * u, 5. * u);
            }
            "lateral" => {
                let d = Rect::new(5. * u, h * 0.5 - 34. * u, 15. * u, 68. * u);
                c.fill_rounded(d, 5. * u, glass);
                icons(c, d.x + 3. * u, d.y + 4. * u, (1, 5), 9. * u, 3.7 * u);
            }
            _ => {
                let d = Rect::new(w * 0.5 - 34. * u, h - 20. * u, 68. * u, 15. * u);
                c.fill_rounded(d, 5. * u, glass);
                icons(c, d.x + 4. * u, d.y + 3. * u, (5, 1), 9. * u, 3.7 * u);
            }
        }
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
        s.activate(action, (r.x + r.w / 2., r.y + r.h / 2.))
    }

    #[test]
    fn hard_links_count_once() {
        let dir = std::env::temp_dir().join(format!("cairn-settings-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        std::fs::create_dir_all(dir.join("app")).unwrap();
        std::fs::write(dir.join("repo/object"), vec![7u8; 1 << 20]).unwrap();
        let alone = tree_size(&dir, 8).0;
        std::fs::hard_link(dir.join("repo/object"), dir.join("app/file")).unwrap();
        let linked = tree_size(&dir, 8).0;
        // El enlace duro no ocupa más disco: solo suma la entrada del directorio.
        assert!(alone >= 1 << 20);
        assert!(linked < alone + 64 * 1024, "{linked} vs {alone}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn energy_shows_what_the_computer_has_and_saves_choices() {
        use crate::controls::{Battery, Profile};
        let mut s = ui();
        s.section = Section::Energy;
        // Un sobremesa sin suspensión: solo la pantalla y el botón, sin «Suspender».
        s.paint(900, 1600, &mut NoText);
        let has = |s: &Settings, a: Action| s.widgets.iter().any(|(_, b)| *b == a);
        assert!(has(&s, Action::Energy(EnergyPick::ScreenOff { battery: false, minutes: 0 })));
        assert!(!has(&s, Action::Energy(EnergyPick::ScreenOff { battery: true, minutes: 0 })));
        assert!(!has(&s, Action::Energy(EnergyPick::PowerKey("suspend"))));
        assert!(!has(&s, Action::Energy(EnergyPick::Lid { battery: false, action: "nothing" })));
        // Un portátil: con batería y enchufado, tapa, perfiles y batería baja.
        s.energy = energy::Energy {
            battery: Some(Battery { percent: 30, charging: false, full: false, minutes: None }),
            lid: true,
            profiles: Profile::ALL.to_vec(),
            profile: Some(Profile::Balanced),
            can_suspend: true,
        };
        s.paint(900, 2400, &mut NoText);
        assert_eq!(click(&mut s, &Action::Energy(EnergyPick::ScreenOff { battery: true, minutes: 2 })), Effect::Save);
        click(&mut s, &Action::Energy(EnergyPick::Suspend { battery: false, minutes: 60 }));
        click(&mut s, &Action::Energy(EnergyPick::Lid { battery: true, action: "screen" }));
        click(&mut s, &Action::Energy(EnergyPick::PowerKey("suspend")));
        click(&mut s, &Action::Energy(EnergyPick::Critical("poweroff")));
        click(&mut s, &Action::Toggle(Switch::AutoSaver));
        let p = &s.prefs;
        assert_eq!((p.screen_off_battery, p.suspend_ac, p.lid_battery.as_str()), (2, 60, "screen"));
        assert_eq!((p.power_key.as_str(), p.critical.as_str(), p.auto_saver), ("suspend", "poweroff", false));
    }

    #[test]
    fn update_password_is_asked_in_a_modal() {
        let mut s = ui();
        s.section = Section::Updates;
        s.update.password = Some(String::new());
        s.focus = Some(Field::UpdatePassword);
        s.paint(900, 700, &mut NoText);
        // La ventana tapa todo: ni la barra lateral ni la tarjeta reciben el clic.
        let i = s.hit(40., 300.).unwrap();
        assert_eq!(s.widgets[i].1, Action::Focus(Field::UpdatePassword));
        assert!(!s.widgets.iter().any(|(_, a)| *a == Action::Update(update::Press::Answer)));
        s.input("clave");
        s.paint(900, 700, &mut NoText);
        assert!(s.widgets.iter().any(|(_, a)| *a == Action::Update(update::Press::Answer)));
        // El ojo enseña lo escrito; la cruz de la cabecera también cancela.
        click(&mut s, &Action::Update(update::Press::Reveal));
        assert!(s.update.reveal);
        s.paint(900, 700, &mut NoText);
        // «Cancelar» la cierra y le responde a sudo con una contraseña vacía.
        assert_eq!(click(&mut s, &Action::Update(update::Press::Cancel)), Effect::Update(update::Order::Answer(String::new())));
        assert!(s.update.password.is_none());
        s.paint(900, 700, &mut NoText);
        assert!(!s.widgets.iter().any(|(_, a)| *a == Action::Focus(Field::UpdatePassword)));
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
        s.section = Section::Dock;
        s.paint(900, 2000, &mut NoText);
        click(&mut s, &Action::Dock("lateral"));
        s.section = Section::Appearance;
        s.paint(900, 2000, &mut NoText);
        assert_eq!((s.prefs.accent.as_str(), s.prefs.wallpaper.as_str(), s.prefs.dock.as_str()), ("rosa", "noche", "lateral"));
        // La barra de transparencia toma el valor de la posición, en pasos de 5.
        let track = s.widgets.iter().find_map(|(_, a)| if let Action::Transparency(t) = a { Some(*t) } else { None }).unwrap();
        s.activate(Action::Transparency(track), (track.x + track.w * 0.71, 0.));
        assert_eq!(s.prefs.transparency, 70);
    }

    #[test]
    fn desktop_sections_change_every_preference() {
        let mut s = ui();
        s.section = Section::Dock;
        s.paint(900, 900, &mut NoText);
        for which in [Switch::DockMagnify, Switch::DockHide, Switch::DockBounce] {
            assert_eq!(click(&mut s, &Action::Toggle(which)), Effect::Save);
        }
        assert_eq!((s.prefs.dock_magnify, s.prefs.dock_hide, s.prefs.dock_bounce), (false, true, false));
        let track = s.widgets.iter().find_map(|(_, a)| if let Action::DockSize(t) = a { Some(*t) } else { None }).unwrap();
        assert_eq!(s.activate(Action::DockSize(track), (track.x + track.w + 50., 0.)), Effect::Save);
        assert_eq!(s.prefs.dock_size, prefs::DOCK_SIZE.1);
        s.activate(Action::DockSize(track), (track.x - 50., 0.));
        assert_eq!(s.prefs.dock_size, prefs::DOCK_SIZE.0);

        s.section = Section::Launcher;
        s.paint(900, 900, &mut NoText);
        click(&mut s, &Action::Launcher("buscador"));
        click(&mut s, &Action::LauncherIcons(80));
        assert_eq!((s.prefs.launcher.as_str(), s.prefs.launcher_icons), ("buscador", 80));

        s.section = Section::Island;
        s.paint(900, 900, &mut NoText);
        // Vistas de la isla: se quitan y se ponen, pero nunca quedan cero.
        for tab in crate::island::IslandTab::ALL {
            click(&mut s, &Action::Toggle(Switch::IslandView(tab)));
        }
        assert_eq!(s.prefs.island_tabs, "bandeja", "la última vista no se quita");
        click(&mut s, &Action::Toggle(Switch::IslandView(crate::island::IslandTab::Calendar)));
        assert_eq!(s.prefs.island_tabs, "calendario,bandeja");
        for which in [Switch::IslandHover, Switch::IslandDate, Switch::IslandMedia] {
            click(&mut s, &Action::Toggle(which));
        }
        click(&mut s, &Action::NoticeSecs(12));
        assert!(!s.prefs.island_hover && !s.prefs.island_date && !s.prefs.island_media && s.prefs.notice_secs == 12);

        s.section = Section::Games;
        s.played = vec![crate::games::Played { name: "Crash".into(), started: 1_700_000_000, seconds: 4000., fps: 58.2, low: 41. }];
        s.paint(900, 900, &mut NoText);
        click(&mut s, &Action::GameMeter("completo"));
        click(&mut s, &Action::Toggle(Switch::GameQuiet));
        assert!(s.prefs.game_meter == "completo" && !s.prefs.game_quiet);

        s.section = Section::Motion;
        s.paint(900, 900, &mut NoText);
        click(&mut s, &Action::Speed("rapida"));
        click(&mut s, &Action::Toggle(Switch::Motion));
        assert!(s.prefs.reduced_motion && s.prefs.speed == "rapida");
        // Y todo sobrevive al archivo.
        assert_eq!(prefs::parse(&prefs::render(&s.prefs)), s.prefs);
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
    fn a_wifi_password_is_typed_hidden_and_sent_with_enter() {
        let mut s = ui();
        s.section = Section::Network;
        s.wifi.receive(Ok(crate::wifi::tests::sample()));
        s.paint(980, 660, &mut NoText);
        assert_eq!(click(&mut s, &Action::Wifi(Press::Choose("Vecina".into()))), Effect::None);
        assert_eq!(s.focus, Some(Field::WifiPassword));
        s.input("clave segurx");
        s.backspace();
        s.input("a");
        assert!(s.wifi.shown_password().chars().all(|c| c == '•'));
        s.paint(980, 660, &mut NoText);
        click(&mut s, &Action::Wifi(Press::Reveal));
        assert_eq!(s.wifi.shown_password(), "clave segura");
        assert_eq!(s.focus, Some(Field::WifiPassword), "enseñarla no quita el foco");
        assert_eq!(s.enter(), Effect::Wifi(wifi::Command::Connect("Vecina".into(), Some("clave segura".into()))));
        assert!(s.wifi.password.is_empty() && s.focus.is_none());
        s.paint(980, 660, &mut NoText);
        assert_eq!(click(&mut s, &Action::Wifi(Press::Forget("Trabajo".into()))), Effect::Wifi(wifi::Command::Forget("Trabajo".into())));
        assert_eq!(click(&mut s, &Action::Wifi(Press::Toggle)), Effect::Wifi(wifi::Command::Enable(false)));
    }

    #[test]
    fn account_forms_keep_secrets_out_of_preferences_and_search() {
        let mut s = ui();
        s.section = Section::Account;
        s.paint(900, 700, &mut NoText);
        click(&mut s, &Action::Account(account::Press::Password));
        assert_eq!(s.input("test-old"), Effect::None);
        s.enter();
        assert_eq!(s.focus, Some(Field::Secret(1)));
        s.input("new-test-password");
        assert!(s.account_tab());
        s.input("different");
        s.enter();
        assert_eq!(s.focus, Some(Field::Secret(2)));
        assert!(s.search.is_empty() && s.prefs.name.is_empty());
        assert!(!s.escape());
        s.paint(760, 520, &mut NoText);
        click(&mut s, &Action::Account(account::Press::Automatic));
        s.enter();
        assert_eq!(s.focus, Some(Field::Secret(0)));
        assert!(!s.escape());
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
