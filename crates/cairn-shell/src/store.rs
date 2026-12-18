//! Tienda e instalador de archivos. Todo lo hace `cairn`: aquí solo se muestra el
//! catálogo, se sigue su avance (líneas `@…`) y se le pasa la contraseña.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

mod flathub;

use crate::app_window::{AppUi, Cursor, Key};
use crate::apps::{AppEntry, normalize};
use crate::desktop_render::TextPainter;
use crate::file_dialog::{primary, secondary};
use crate::i18n::{tr, trf};
use crate::paint::{Canvas, Color, Rect, Shadow};
use crate::preferences::Desktop;
use crate::settings::{Kit, P, ellipsis, field, fmt_bytes, style, toggle};

type Details = Arc<Mutex<String>>;
struct DownloadBus {
    details: Details,
    progress: Arc<std::sync::atomic::AtomicI32>,
    tx: Sender<Event>,
}

#[zbus::interface(name = "org.cairnos.Downloads")]
impl DownloadBus {
    #[zbus(property)]
    fn progress(&self) -> i32 { self.progress.load(std::sync::atomic::Ordering::Relaxed) }
    fn control(&self, pid:u32, command:&str) { let _=self.tx.send(Event::Control(pid,command.into())); }
    fn snapshot(&self) -> String { self.details.lock().unwrap().clone() }
    fn activate(&self) { let _ = self.tx.send(Event::Present(None)); }
}

impl Store {
    /// Cerrar destruye las superficies Wayland, pero se conserva el dueño de la cola.
    pub fn run(mut self) -> Result<(), String> {
        let progress = Arc::new(std::sync::atomic::AtomicI32::new(-3));
        self.progress_bus = Some(progress.clone());
        let details = Details::default();
        let (wake, events) = std::sync::mpsc::sync_channel(1);
        self.publisher = Some((details.clone(), wake));
        let service = DownloadBus { details, progress, tx: self.tx.clone() };
        let _bus = zbus::block_on(async {
            zbus::connection::Builder::session().name("org.cairnos.Downloads")
                .serve_at("/org/cairnos/Downloads", service).build().await
        }).ok();
        if let Some(c) = _bus {
            std::thread::spawn(move || {
                while events.recv().is_ok() {
                    zbus::block_on(async {
                        if let Ok(p) = zbus::Proxy::new(&c, "org.cairnos.Indicators", "/org/cairnos/Indicators", "org.cairnos.Indicators").await {
                            let _ = p.call::<_, _, ()>("Refresh", &()).await;
                        }
                    });
                }
            });
        }
        loop {
            self = crate::app_window::run(self)?;
            while self.finished && self.job.is_some() {
                match self.rx.recv_timeout(Duration::from_millis(120)) {
                    Ok(event) => self.event(event),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                    Err(_) => {}
                }
                self.tick();
                if self.password.is_some() || matches!(self.modal, Some(Modal::Error { .. })) {
                    self.finished = false;
                }
            }
            if self.finished { return Ok(()) }
            self.dirty = true;
        }
    }
}

/// Categorías de `data/store.tsv`, con su nombre visible.
pub const CATEGORIES: [(&str, &str); 9] = [
    ("all", "Todas"),
    ("internet", "Internet"),
    ("office", "Oficina"),
    ("create", "Creación"),
    ("media", "Multimedia"),
    ("dev", "Desarrollo"),
    ("util", "Utilidades"),
    ("games", "Juegos"),
    ("education", "Educación"),
];

/// App del catálogo de CairnOS que se puede elegir al instalar el sistema. Se
/// descarga de Flathub en el primer inicio de sesión.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub flathub: &'static str,
    pub hue: u32,
    pub glyph: &'static str,
    pub featured: bool,
    pub summary: &'static str,
}

/// Navegadores del catálogo (ids de `store.tsv`), en el orden en que se ofrecen.
pub const BROWSERS: [&str; 7] = ["firefox", "brave", "chrome", "chromium", "librewolf", "vivaldi", "edge"];

/// Las apps del catálogo que hay en Flathub, sin red: salen de `store.tsv`.
pub fn choices() -> Vec<Choice> {
    include_str!("../../cairn-programs/data/store.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let [id, title, _, category, flathub, hue, glyph, featured, summary] = f[..] else { return None };
            // Ghostty no está en Flathub: solo se instala de Nixpkgs.
            (!flathub.is_empty() && id != "ghostty").then(|| Choice {
                id, title, category, flathub, hue: u32::from_str_radix(hue, 16).unwrap_or(0x5b8df5), glyph, featured: featured == "1", summary,
            })
        })
        .collect()
}

/// Icono publicado en Flathub para `flathub_id`: de la caché de la Tienda o de la red.
/// Bloquea mientras descarga; el asistente lo llama desde sus propios hilos.
pub fn flathub_icon(flathub_id: &str) -> Option<Canvas> {
    flathub::icon(flathub_id, Path::new(""))
}

/// Extensiones que se ofrecen en «Instalar archivo».
const PACKAGES: &str = "glob:*.deb\tglob:*.rpm\tglob:*.AppImage\tglob:*.appimage\tglob:*.tar\tglob:*.tar.*\tglob:*.tgz\tglob:*.txz\tglob:*.tbz\tglob:*.tbz2\tglob:*.tzst";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Flathub,
    Nix,
    Official,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Permission {
    Files,
    Network,
    Development,
}

/// App aislada que se instaló de un paquete: lo que guarda `cairn` de ella.
#[derive(Debug, Clone, PartialEq)]
struct Local {
    kind: String,
    size: u64,
    files: bool,
    network: bool,
    /// Herramienta de desarrollo: carpeta personal real y órdenes de la cuenta.
    development: bool,
}

#[derive(Debug, Clone)]
struct Row {
    id: String,
    title: String,
    summary: String,
    category: String,
    hue: u32,
    glyph: String,
    flathub: String,
    featured: bool,
    source: Source,
    /// Nombre con el que la conoce `cairn`.
    program: String,
    /// Versión instalada.
    version: Option<String>,
    /// Entradas de escritorio con las que se abre.
    entries: Vec<String>,
    local: Option<Local>,
    /// Texto por el que se busca, sin tildes ni mayúsculas.
    key: String,
    /// Puesto entre las más instaladas de Flathub.
    rank: usize,
}

impl Row {
    fn index(&mut self) {
        self.key = normalize(&format!("{} {} {}", self.title, tr(&self.summary), self.program));
    }
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

/// Filas de la tienda a partir de `cairn __describe`: el catálogo y, al final, lo
/// que la persona instaló por su cuenta.
fn rows(v: &Value) -> Vec<Row> {
    let empty = Vec::new();
    let list = |key: &str| v[key].as_array().unwrap_or(&empty).iter();
    let local = |a: &Value| Local {
        kind: text(a, "kind"),
        size: a["size"].as_u64().unwrap_or(0),
        files: a["files"].as_bool().unwrap_or(false),
        network: a["network"].as_bool().unwrap_or(false),
        development: a["development"].as_bool().unwrap_or(false),
    };
    let entries = |p: &Value| p["entries"].as_array().unwrap_or(&empty).iter().filter_map(|e| e.as_str()).map(str::to_owned).collect();
    let mut out: Vec<Row> = list("items")
        .map(|i| {
            let id = text(i, "id");
            let nix = i["source"] == "nix";
            let program = if nix { text(i, "program") } else { id.clone() };
            let mut row = Row {
                title: text(i, "title"),
                summary: text(i, "summary"),
                category: text(i, "category"),
                hue: u32::from_str_radix(&text(i, "hue"), 16).unwrap_or(0x5b8df5),
                glyph: text(i, "glyph"),
                flathub: text(i, "flathub"),
                featured: i["featured"].as_bool().unwrap_or(false),
                source: if nix { Source::Nix } else { Source::Official },
                version: None,
                entries: Vec::new(),
                local: None,
                program,
                id,
                key: String::new(),
                rank: usize::MAX,
            };
            if let Some(a) = list("apps").find(|a| !nix && a["name"] == row.program.as_str()) {
                row.version = Some(text(a, "version"));
                row.entries = vec![text(a, "entry")];
                row.local = Some(local(a));
            } else if let Some(p) = list("programs").find(|p| nix && p["name"] == row.program.as_str()) {
                row.version = Some(text(p, "version"));
                row.entries = entries(p);
            } else if i["flatpak"] == true {
                // Lo que no está ya instalado de otra fuente viene de Flathub.
                row.source = Source::Flathub;
                row.program = row.flathub.clone();
                if let Some(f) = list("flatpaks").find(|f| f["id"] == row.flathub.as_str()) {
                    row.version = Some(text(f, "version"));
                    row.entries = entries(f);
                }
            }
            row
        })
        .collect();
    let extra = |id: String, title: String, summary: String, source, program: String| Row {
        id, title, summary, source, program,
        category: String::new(), hue: 0x7d83a8, glyph: "Package".into(), flathub: String::new(), featured: false,
        version: None, entries: Vec::new(), local: None, key: String::new(), rank: usize::MAX,
    };
    for f in list("flatpaks") {
        let id = text(f, "id");
        if !out.iter().any(|r| r.source == Source::Flathub && r.program == id) {
            let mut row = extra(format!("flathub:{id}"), text(f, "title"), text(f, "summary"), Source::Flathub, id.clone());
            row.flathub = id;
            row.version = Some(text(f, "version"));
            row.entries = entries(f);
            out.push(row);
        }
    }
    for a in list("apps") {
        let name = text(a, "name");
        if !out.iter().any(|r| r.source != Source::Nix && r.program == name) {
            let mut row = extra(format!("app:{name}"), text(a, "title"), text(a, "summary"), Source::File, name);
            row.version = Some(text(a, "version"));
            row.entries = vec![text(a, "entry")];
            row.local = Some(local(a));
            out.push(row);
        }
    }
    for p in list("programs") {
        let name = text(p, "name");
        if !out.iter().any(|r| r.source == Source::Nix && r.program == name) {
            let mut row = extra(format!("nix:{name}"), name.clone(), text(p, "summary"), Source::Nix, name);
            row.version = Some(text(p, "version"));
            row.entries = entries(p);
            if row.entries.is_empty() {
                row.glyph = "Terminal".into();
            }
            out.push(row);
        }
    }
    for row in &mut out {
        row.entries.retain(|e| !e.is_empty());
    }
    out
}

/// Apps del índice de Flathub que entrega `cairn __flathub`.
fn flathub_rows(v: &Value) -> Vec<Row> {
    let mut out: Vec<Row> = v["apps"].as_array().into_iter().flatten().map(|a| {
        let id = text(a, "id");
        Row {
            id: format!("flathub:{id}"), title: text(a, "title"), summary: text(a, "summary"), category: text(a, "category"),
            hue: 0x5b60d8, glyph: "Package".into(), flathub: id.clone(), featured: false, source: Source::Flathub,
            program: id, version: None, entries: Vec::new(), local: None, key: String::new(), rank: usize::MAX,
        }
    }).collect();
    out.iter_mut().for_each(Row::index);
    out
}

/// Programas de `cairn __find` que la tienda no lista ya.
fn found_rows(v: &Value, known: &[Row]) -> Vec<Row> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = text(p, "name");
            (!name.is_empty() && !known.iter().any(|r| r.id == name || (r.source == Source::Nix && r.program == name))).then(|| Row {
                id: format!("nix:{name}"), title: name.clone(), summary: text(p, "summary"), category: String::new(),
                hue: 0x7d83a8, glyph: "Package".into(), flathub: String::new(), featured: false, source: Source::Nix,
                program: name, version: None, entries: Vec::new(), local: None, key: String::new(), rank: usize::MAX,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
enum Task {
    Install { id: String, program: String },
    Remove { id: String, program: String, data: bool },
    File { path: PathBuf, files: bool, network: bool },
    Update,
    /// Compatibilidad con X11 que pidió `program` al instalar CairnOS.
    X11 { program: String },
}

impl Task {
    fn arguments(&self) -> Vec<String> {
        match self {
            Self::Install { program, .. } => vec!["install".into(), program.clone()],
            Self::Remove { program, data, .. } => {
                let mut a = vec!["remove".into(), program.clone()];
                if *data {
                    a.push("--datos".into());
                }
                a
            }
            Self::File { path, .. } => vec!["install".into(), path.to_string_lossy().into_owned()],
            Self::Update => vec!["update".into()],
            Self::X11 { .. } => vec!["x11".into()],
        }
    }
}

enum Event {
    Control(u32,String),
    Loaded(Result<Value, String>),
    Found(String, Value),
    Catalog(Result<Value, String>),
    Popular(Vec<String>),
    Icon(String, Option<Canvas>),
    Listing(String, flathub::Listing),
    Picture(String, Option<Canvas>),
    Line(String),
    Done(Result<(), String>),
    Inspected(PathBuf, Result<Value, String>),
    Present(Option<PathBuf>),
    Picked(Option<PathBuf>),
    Extracted(Result<PathBuf, String>),
}

/// Algo que hace falta para lo que se ve ahora.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Want {
    Icon { id: String, flathub: String },
    Listing { id: String, flathub: String },
}

/// Peticiones pendientes; se atiende antes la última, que es lo que está a la vista.
type Requests = Arc<(Mutex<VecDeque<(Want, PathBuf)>>, Condvar)>;

/// Trabajo en marcha: `cairn` hace uno a la vez.
struct Job {
    task: Task,
    title: String,
    step: String,
    progress: Option<(u64, u64)>,
    /// Avance de Flatpak, que no da cifras de descarga.
    advance: Option<f32>,
    displayed: Option<f32>,
    last_frame: Instant,
    input: Option<ChildStdin>,
    pid: u32,
    /// Nombre de lo instalado, cuando `cairn` lo dice.
    ready: Option<String>,
    cancelled: bool,
    paused: bool,
}

impl Job {
    fn can_pause(&self) -> bool {
        self.paused || (self.step == "descargar" && !self.cancelled && self.ready.is_none()
            && !matches!(self.task, Task::Remove { .. }) && self.fraction().is_none_or(|v| v < 1.))
    }

    fn signal(&self, signal: rustix::process::Signal) -> bool {
        rustix::process::Pid::from_raw(self.pid as i32)
            .is_some_and(|group| rustix::process::kill_process_group(group, signal).is_ok())
    }

    fn set_paused(&mut self, pause: bool) {
        use rustix::process::Signal;
        if self.paused != pause && self.can_pause() && self.signal(if pause { Signal::STOP } else { Signal::CONT }) {
            self.paused = pause;
            self.last_frame = Instant::now();
        }
    }

    fn text(&self) -> &'static str {
        if self.cancelled { return tr("Cancelando…"); }
        if self.paused { return tr("En pausa"); }
        match self.step.as_str() {
            "descargar" => tr("Descargando…"),
            "comprobar" => tr("Comprobando firmas…"),
            "bibliotecas" => tr("Preparando las bibliotecas comunes…"),
            "organizar" => tr("Organizando la app…"),
            _ if matches!(self.task, Task::Remove { .. }) => tr("Quitando…"),
            _ => tr("Preparando…"),
        }
    }
    fn amount(&self) -> String {
        if let Some((done,total)) = self.progress.filter(|p| p.1 > 0) {
            trf("{} de {}", &[&fmt_bytes(done), &fmt_bytes(total)])
        } else {
            self.fraction().map(|f| format!("{} %", (100. * f).floor() as u32)).unwrap_or_default()
        }
    }
    fn fraction(&self) -> Option<f32> {
        self.progress.filter(|p| p.1 > 0).map(|(done, total)| (done as f32 / total as f32).clamp(0., 1.)).or(self.advance)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Modal {
    Detail(String),
    Manage(String),
    Reading(PathBuf),
    /// Instalando un archivo: el avance, hasta que termina.
    Working,
    Review { path: PathBuf, info: Value, files: bool, network: bool },
    Remove { id: String, data: bool },
    Error { heading: String, body: String, extract: Option<PathBuf> },
}

#[derive(Debug, Clone, PartialEq)]
enum Action {
    Search,
    ClearSearch,
    Category(&'static str),
    ByName(bool),
    Installed(bool),
    Reset,
    PickFile,
    UpdateAll,
    Card(String),
    Manage(String),
    Picture(usize),
    Install(String),
    Open(String),
    Cancel(u32),
    Dequeue(Task),
    ToggleDownload(u32),
    AskRemove(String),
    RemoveData,
    ConfirmRemove,
    Files,
    Network,
    Development,
    ConfirmFile,
    Extract,
    Submit,
    Deny,
    Close,
    /// El velo y la hoja: no dejan pasar el clic a lo de atrás.
    Nothing,
}

pub struct Store {
    prefs: Desktop,
    stamp: Option<std::time::SystemTime>,
    cairn: PathBuf,
    rows: Vec<Row>,
    found: Vec<Row>,
    /// Búsqueda a la que corresponde `found`.
    found_for: String,
    searching: bool,
    typed: Instant,
    loaded: bool,
    online: bool,
    checked: Instant,
    catalog: Vec<AppEntry>,
    icons: HashMap<String, Canvas>,
    scaled: HashMap<(String, u32), Canvas>,
    search: String,
    category: &'static str,
    by_name: bool,
    installed_only: bool,
    scroll: f32,
    max_scroll: f32,
    listings: HashMap<String, flathub::Listing>,
    /// Último `__describe`, para rehacer la lista cuando llega el catálogo.
    described: Value,
    /// Todas las apps de Flathub y la carpeta con sus iconos.
    flathub: Vec<Row>,
    index: PathBuf,
    popular: HashMap<String, usize>,
    fetching: bool,
    /// Ya pedido, o pedido sin éxito.
    asked: HashSet<Want>,
    requests: Option<Requests>,
    photos: HashMap<String, Option<Canvas>>,
    picture: usize,
    detail_scroll: f32,
    detail_max: f32,
    widgets: Vec<(Rect, Action)>,
    hover: Option<Action>,
    modal: Option<Modal>,
    /// Contraseña que pide `sudo`: lo escrito y si la anterior falló.
    password: Option<(String, bool)>,
    job: Option<Job>,
    queue: VecDeque<(Task, String)>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    dirty: bool,
    finished: bool,
    publisher: Option<(Details, std::sync::mpsc::SyncSender<()>)>,
    progress_bus: Option<Arc<std::sync::atomic::AtomicI32>>,
    started: Instant,
    /// Apps elegidas al instalar CairnOS que faltan por descargar.
    pending: Vec<crate::pending_apps::Pending>,
    pending_queued: bool,
}

const CARD_H: f32 = 84.;
const GAP: f32 = 12.;

/// ¿Hay una ruta de salida? Basta para saber si la tienda puede descargar.
fn online() -> bool {
    let v4 = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    v4.lines().skip(1).any(|l| l.split_whitespace().nth(1) == Some("00000000"))
        || v6.lines().any(|l| l.starts_with(&format!("{} 00 ", "0".repeat(32))) && !l.trim_end().ends_with(" lo"))
}

fn is_tar(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    name.contains(".tar") || [".tgz", ".txz", ".tbz", ".tbz2", ".tzst"].iter().any(|e| name.ends_with(e))
}

/// Última línea útil de lo que escribió `cairn` al fallar.
fn reason(stderr: &str) -> String {
    let line = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default().trim();
    let line = line.strip_prefix("cairn: ").unwrap_or(line);
    let mut letters = line.chars();
    letters.next().map(|c| c.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

fn json(cairn: &Path, args: &[&str]) -> Result<Value, String> {
    let out = crate::launch::localized(cairn).args(args).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(reason(&String::from_utf8_lossy(&out.stderr)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

impl Store {
    pub fn new(prefs: Desktop, cairn: PathBuf) -> Self {
        let (tx, rx) = channel();
        Self {
            prefs, stamp: crate::preferences::stamp(), cairn, rows: Vec::new(), found: Vec::new(), found_for: String::new(),
            searching: false, typed: Instant::now(), loaded: false, online: true, checked: Instant::now(), catalog: Vec::new(),
            icons: HashMap::new(), scaled: HashMap::new(), search: String::new(), category: "all", by_name: false,
            installed_only: false, scroll: 0., max_scroll: 0., listings: HashMap::new(), described: Value::Null, flathub: Vec::new(), index: PathBuf::new(), popular: HashMap::new(), fetching: false, asked: HashSet::new(), requests: None, photos: HashMap::new(), picture: 0, detail_scroll: 0., detail_max: 0., widgets: Vec::new(), hover: None, modal: None, password: None,
            job: None, queue: VecDeque::new(), tx, rx, dirty: true, finished: false, publisher: None, progress_bus: None, started: Instant::now(), pending: Vec::new(), pending_queued: false,
        }
    }

    /// Lee el catálogo y prepara a quienes traen iconos y fichas.
    pub fn start(&mut self) {
        self.online = online();
        self.pending = crate::pending_apps::load();
        let requests: Requests = Arc::default();
        for _ in 0..4 {
            let (tx, requests) = (self.tx.clone(), requests.clone());
            std::thread::spawn(move || {
                loop {
                    let (want, index) = {
                        let Ok(mut queue) = requests.0.lock() else { return };
                        loop {
                            if let Some(next) = queue.pop_front() { break next; }
                            let Ok(woken) = requests.1.wait(queue) else { return };
                            queue = woken;
                        }
                    };
                    let event = match want {
                        Want::Icon { id, flathub } => Event::Icon(id, flathub::icon(&flathub, &index)),
                        Want::Listing { id, flathub } => Event::Listing(id, flathub::listing(&flathub)),
                    };
                    if tx.send(event).is_err() { return; }
                }
            });
        }
        self.requests = Some(requests);
        self.reload();
        self.fetch();
    }

    /// Pide el catálogo completo de Flathub y el orden de popularidad.
    fn fetch(&mut self) {
        if self.fetching || !self.flathub.is_empty() { return; }
        self.fetching = true;
        let (tx, cairn) = (self.tx.clone(), self.cairn.clone());
        std::thread::spawn(move || tx.send(Event::Catalog(json(&cairn, &["__flathub"]))));
        let tx = self.tx.clone();
        std::thread::spawn(move || tx.send(Event::Popular(flathub::popular())));
    }

    fn ask(&mut self, want: Want) {
        let Some(requests) = self.requests.clone() else { return };
        if !self.asked.insert(want.clone()) { return; }
        if let Ok(mut queue) = requests.0.lock() {
            queue.push_front((want, self.index.clone()));
            // Lo que ya pasó de largo se volverá a pedir si vuelve a verse.
            while queue.len() > 64 {
                if let Some((old, _)) = queue.pop_back() { self.asked.remove(&old); }
            }
        }
        requests.1.notify_one();
    }

    fn need_listing(&mut self, row: &Row) {
        if self.online && !row.flathub.is_empty() && !self.listings.contains_key(&row.id) {
            self.ask(Want::Listing { id: row.id.clone(), flathub: row.flathub.clone() });
        }
    }

    fn reload(&mut self) {
        self.catalog = crate::apps::catalog();
        crate::app_icons::register_catalog(&self.catalog);
        let (tx, cairn) = (self.tx.clone(), self.cairn.clone());
        std::thread::spawn(move || tx.send(Event::Loaded(json(&cairn, &["__describe"]))));
    }

    fn load(&mut self, v: &Value) {
        self.described = v.clone();
        self.loaded = true;
        self.combine();
    }

    /// Une la selección de CairnOS, lo instalado y el catálogo de Flathub, sin repetir.
    fn combine(&mut self) {
        let mut all = rows(&self.described);
        let known: HashMap<String, usize> = all.iter().enumerate().filter(|(_, r)| !r.flathub.is_empty()).map(|(i, r)| (r.flathub.clone(), i)).collect();
        for row in &self.flathub {
            match known.get(&row.flathub) {
                Some(i) if all[*i].category.is_empty() => {
                    all[*i].category = row.category.clone();
                    all[*i].summary = row.summary.clone();
                }
                Some(_) => {}
                None => all.push(row.clone()),
            }
        }
        for row in &mut all {
            if row.key.is_empty() { row.index(); }
            row.rank = self.popular.get(&row.flathub).copied().unwrap_or(usize::MAX);
        }
        self.rows = all;
        self.found.retain(|f| !self.rows.iter().any(|r| r.id == f.id));
    }

    /// Recibe los archivos que se abren con la tienda ya abierta: una sola ventana.
    pub fn listen(&self, listener: std::os::unix::net::UnixListener) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let mut text = String::new();
                let _ = std::io::Read::read_to_string(&mut std::io::Read::take(stream, 8192), &mut text);
                let path = Some(PathBuf::from(text.trim_end_matches('\n'))).filter(|p| p.is_absolute());
                if tx.send(Event::Present(path)).is_err() {
                    break;
                }
            }
        });
    }

    /// Abre la hoja de un archivo descargado.
    pub fn open_file(&mut self, path: PathBuf) {
        self.modal = Some(Modal::Reading(path.clone()));
        self.dirty = true;
        let (tx, cairn) = (self.tx.clone(), self.cairn.clone());
        std::thread::spawn(move || {
            let name = path.to_string_lossy().into_owned();
            let info = json(&cairn, &["inspect", &name]);
            tx.send(Event::Inspected(path, info))
        });
    }

    fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().chain(&self.found).find(|r| r.id == id)
    }

    fn busy(&self, id: &str) -> bool {
        self.job.as_ref().is_some_and(|j| matches!(&j.task, Task::Install { id: i, .. } | Task::Remove { id: i, .. } if i == id))
    }

    fn queued(&self, id: &str) -> bool {
        self.queue.iter().any(|(t, _)| matches!(t, Task::Install { id: i, .. } | Task::Remove { id: i, .. } if i == id))
    }

    /// Pone el trabajo en la cola; empieza ya si no hay otro.
    fn submit(&mut self, task: Task, title: String) {
        if self.job.as_ref().is_some_and(|j| j.task == task) || self.queue.iter().any(|(t, _)| *t == task) {
            return;
        }
        self.queue.push_back((task, title));
        self.next();
    }

    fn next(&mut self) {
        if self.job.is_some() {
            return;
        }
        let Some((task, title)) = self.queue.pop_front() else { return };
        self.dirty = true;
        // Grupo propio: cancelar detiene también la descarga.
        let child = Command::new(&self.cairn)
            .args(task.arguments())
            .env("CAIRN_STORE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => return self.fail(&title, &e.to_string(), None),
        };
        let (out, err) = (child.stdout.take(), child.stderr.take());
        self.job = Some(Job {
            task, title, step: String::new(), progress: None, advance: None, displayed: None, last_frame: Instant::now(), input: child.stdin.take(), pid: child.id(), ready: None, cancelled: false, paused: false,
        });
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let errors = std::thread::spawn(move || err.and_then(|e| std::io::read_to_string(e).ok()).unwrap_or_default());
            for line in out.into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
                if line.starts_with('@') && tx.send(Event::Line(line)).is_err() {
                    break;
                }
            }
            let done = match child.wait() {
                Ok(s) if s.success() => Ok(()),
                _ => Err(reason(&errors.join().unwrap_or_default())),
            };
            let _ = tx.send(Event::Done(done));
        });
    }

    /// Pone en cola las apps elegidas al instalar, en cuanto hay red y catálogo.
    /// Las que ya están instaladas solo se tachan de la lista.
    fn install_pending(&mut self) {
        if self.pending_queued || self.pending.is_empty() || !self.loaded || !self.online {
            return;
        }
        self.pending_queued = true;
        for p in self.pending.clone() {
            let row = self.rows.iter().find(|r| r.flathub == p.id);
            let installed = row.is_some_and(|r| r.source == Source::Flathub && r.version.is_some());
            // Ya instaladas al instalar CairnOS: a las de X11 solo les falta la
            // compatibilidad, que se prepara sin volver a descargar la app.
            if p.x11 && installed {
                let title = row.map_or_else(|| p.id.clone(), |r| r.title.clone());
                self.submit(Task::X11 { program: p.id.clone() }, trf("la compatibilidad con X11 de {}", &[&title]));
                continue;
            }
            if installed {
                self.pending.retain(|q| q.id != p.id);
                self.pending_done(&p.id, p.browser);
                continue;
            }
            let (id, title) = row.map_or_else(|| (format!("flathub:{}", p.id), p.id.clone()), |r| (r.id.clone(), r.title.clone()));
            self.submit(Task::Install { id, program: p.id.clone() }, title);
        }
    }

    /// Una app elegida al instalar ya está: fuera de la lista y, si es el
    /// navegador, queda como predeterminado (el dock lo fija al verlo).
    fn pending_done(&mut self, id: &str, browser: bool) {
        if let Err(e) = crate::pending_apps::done(id) {
            eprintln!("cairn-store: pending-apps: {e}");
        }
        if browser {
            let mut prefs = crate::preferences::load().unwrap_or_default();
            prefs.browser = id.into();
            match crate::preferences::save(&prefs) {
                Ok(()) => self.prefs.browser = id.into(),
                Err(e) => eprintln!("cairn-store: navegador predeterminado: {e}"),
            }
        }
    }

    fn fail(&mut self, title: &str, body: &str, extract: Option<PathBuf>) {
        self.password = None;
        self.modal = Some(Modal::Error { heading: title.to_owned(), body: body.to_owned(), extract });
        self.dirty = true;
    }

    fn line(&mut self, line: &str) {
        let mut words = line.split(' ');
        let Some(job) = &mut self.job else { return };
        match words.next().unwrap_or_default() {
            "@paso" => {
                job.step = words.next().unwrap_or_default().into();
                job.progress = None;
                job.advance = None;
                job.displayed = None;
            }
            "@avance" => job.advance = words.next().and_then(|w| w.parse::<f32>().ok()).map(|v| (v / 1000.).clamp(0., 1.)),
            "@descarga" => {
                let mut number = || words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                job.progress = Some((number(), number()));
            }
            "@clave" => self.password = Some((String::new(), false)),
            "@clave-mal" => self.password = Some((String::new(), true)),
            "@listo" => job.ready = words.next().map(str::to_owned),
            _ => return,
        }
        self.dirty = true;
    }

    /// Entrega la contraseña a `cairn`, o una línea vacía para decir que no.
    fn answer(&mut self, accept: bool) {
        let Some((mut typed, _)) = self.password.take() else { return };
        if let Some(job) = &mut self.job {
            if !accept {
                typed.clear();
                job.cancelled = true;
            }
            typed.push('\n');
            if let Some(input) = &mut job.input {
                let _ = input.write_all(typed.as_bytes()).and_then(|_| input.flush());
            }
        }
        // SAFETY: ceros es UTF-8 válido; así no queda escrita en la memoria.
        unsafe { typed.as_bytes_mut() }.fill(0);
        std::hint::black_box(&typed);
    }

    fn done(&mut self, result: Result<(), String>) {
        let Some(job) = self.job.take() else { return };
        self.password = None;
        match result {
            Ok(()) => {
                if let Task::Install { program, .. } | Task::X11 { program } = &job.task
                    && let Some(i) = self.pending.iter().position(|p| p.id == *program)
                {
                    let p = self.pending.remove(i);
                    self.pending_done(&p.id, p.browser);
                }
                if let (Task::File { files, network, .. }, Some(name)) = (&job.task, &job.ready) {
                    for (what, on) in [("archivos", files), ("internet", network)] {
                        if !on {
                            let _ = Command::new(&self.cairn).args(["permit", name, what, "no"]).status();
                        }
                    }
                    // Si es una app del catálogo, su ficha es la del catálogo.
                    let id = self.rows.iter().find(|r| r.source == Source::Official && r.program == *name).map_or_else(|| format!("app:{name}"), |r| r.id.clone());
                    self.modal = Some(Modal::Detail(id));
                } else if self.modal == Some(Modal::Working) {
                    self.modal = None;
                }
            }
            Err(_) if job.cancelled => {
                if self.modal == Some(Modal::Working) {
                    self.modal = None;
                }
            }
            Err(why) => {
                let extract = match &job.task {
                    Task::File { path, .. } if is_tar(path) => Some(path.clone()),
                    _ => None,
                };
                let heading = match &job.task {
                    Task::Remove { .. } => trf("No se pudo quitar {}", &[&job.title]),
                    Task::Update => tr("No se pudo actualizar").to_owned(),
                    _ => trf("No se pudo instalar {}", &[&job.title]),
                };
                let why = if why.is_empty() { tr("Algo falló. Vuelve a intentarlo.").to_owned() } else { why };
                self.fail(&heading, &why, extract);
            }
        }
        self.dirty = true;
        self.reload();
        self.next();
    }

    fn event(&mut self, event: Event) {
        self.dirty = true;
        match event {
            Event::Loaded(Ok(v)) => self.load(&v),
            Event::Loaded(Err(e)) => {
                self.loaded = true;
                self.fail(tr("No se pudo leer el catálogo"), &e, None);
            }
            Event::Found(query, v) => {
                self.searching = false;
                if query == self.search.trim() {
                    self.found = found_rows(&v, &self.rows);
                }
            }
            Event::Catalog(result) => {
                self.fetching = false;
                match result {
                    Ok(v) => {
                        self.flathub = flathub_rows(&v);
                        self.index = text(&v, "icons").into();
                        // Con el índice en el equipo aparecen iconos que antes faltaban.
                        self.asked.clear();
                        self.combine();
                    }
                    Err(e) => eprintln!("cairn-store: catálogo de Flathub: {e}"),
                }
            }
            Event::Popular(ids) => {
                self.popular = ids.into_iter().enumerate().map(|(i, id)| (id, i)).collect();
                self.combine();
            }
            Event::Icon(id, icon) => {
                if let Some(icon) = icon {
                    self.asked.retain(|w| !matches!(w, Want::Icon { id: i, .. } if *i == id));
                    // Un lienzo de 128 puntos ocupa 256 KB: solo se guardan los recientes.
                    if self.icons.len() >= 96 { self.icons.clear(); }
                    if self.scaled.len() >= 600 { self.scaled.clear(); }
                    self.icons.insert(id, icon);
                }
            }
            Event::Listing(id, listing) => {
                self.listings.insert(id, listing);
            }
            Event::Picture(url, picture) => {
                if picture.is_none() {
                    self.photos.remove(&url);
                    for listing in self.listings.values_mut() {
                        listing.pictures.retain(|src| src != &url);
                    }
                }
                if let Some(slot) = self.photos.get_mut(&url) { *slot = picture; }
            }
            Event::Line(line) => self.line(&line),
            Event::Done(result) => self.done(result),
            Event::Inspected(path, result) => {
                // Si ya cerró la hoja, el resultado no importa.
                if self.modal != Some(Modal::Reading(path.clone())) {
                    return;
                }
                match result {
                    Ok(info) => self.modal = Some(Modal::Review { path, info, files: true, network: true }),
                    Err(e) => {
                        let extract = is_tar(&path).then_some(path);
                        self.fail(tr("No es un programa que se pueda instalar"), &e, extract);
                    }
                }
            }
            Event::Control(pid, command) => {
                match command.as_str() {
                    "pause" | "resume" => {
                        if let Some(job)=self.job.as_mut().filter(|j| j.pid==pid) { job.set_paused(command=="pause"); }
                    }
                    "cancel" => self.act(Action::Cancel(pid)),
                    _ => {}
                }
            }
            Event::Present(path) => {
                self.finished = false;
                if let Some(path) = path {
                    self.open_file(path);
                } else if self.job.is_some() {
                    self.modal = None;
                    self.act(Action::Category("downloads"));
                }
            }
            Event::Picked(path) => {
                if let Some(path) = path {
                    self.open_file(path);
                }
            }
            Event::Extracted(Ok(directory)) => {
                if let Err(e) = crate::launch::open_path(&directory) {
                    self.fail(tr("No se pudo abrir la carpeta"), &e, None);
                }
            }
            Event::Extracted(Err(e)) => self.fail(tr("No se pudo extraer"), &e, None),
        }
    }

    fn pick_file(&self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let filter = format!("{}\t{PACKAGES}", tr("Programas"));
            let out = crate::launch::localized("cairn-dialog")
                .args(["open", "--title", tr("Instalar archivo"), "--accept", tr("Elegir"), "--filter", &filter])
                .stdin(Stdio::null())
                .output();
            let path = out.ok().filter(|o| o.status.success()).and_then(|o| {
                use std::os::unix::ffi::OsStrExt;
                // El primer valor es el filtro activo.
                let value = o.stdout.split(|b| *b == 0).nth(1).filter(|v| !v.is_empty())?;
                Some(PathBuf::from(std::ffi::OsStr::from_bytes(value)))
            });
            tx.send(Event::Picked(path))
        });
    }

    /// Un comprimido normal se abre en una carpeta nueva junto a él.
    fn extract(&self, path: PathBuf) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let stem = name.to_lowercase().find(".t").map_or(name.as_str(), |i| name.get(..i).unwrap_or(&name)).to_owned();
            let parent = path.parent().unwrap_or(Path::new("/")).to_owned();
            let directory = (1..1000)
                .map(|n| parent.join(if n == 1 { stem.clone() } else { format!("{stem} {n}") }))
                .find(|d| std::fs::create_dir(d).is_ok());
            let result = directory.ok_or_else(|| tr("No se puede escribir en esa carpeta").to_owned()).and_then(|d| {
                let out = Command::new("/usr/bin/bsdtar").arg("-xf").arg(&path).arg("-C").arg(&d).output().map_err(|e| e.to_string())?;
                if out.status.success() { Ok(d) } else { Err(reason(&String::from_utf8_lossy(&out.stderr))) }
            });
            tx.send(Event::Extracted(result))
        });
    }

    fn permit(&mut self, which: Permission) {
        match &mut self.modal {
            Some(Modal::Review { files: f, network: n, .. }) => match which {
                Permission::Files => *f = !*f,
                Permission::Network => *n = !*n,
                // Se concede después de instalar, desde su ficha.
                Permission::Development => {}
            },
            Some(Modal::Manage(id)) => {
                let id = id.clone();
                let Some(row) = self.rows.iter_mut().find(|r| r.id == id) else { return };
                let Some(local) = &mut row.local else { return };
                let (what, v) = match which {
                    Permission::Files => ("archivos", &mut local.files),
                    Permission::Network => ("internet", &mut local.network),
                    Permission::Development => ("desarrollo", &mut local.development),
                };
                let on = if *v { "no" } else { "si" };
                if Command::new(&self.cairn).args(["permit", &row.program, what, on]).stdout(Stdio::null()).status().is_ok_and(|s| s.success()) {
                    *v = !*v;
                }
            }
            _ => {}
        }
    }

    fn launch(&mut self, id: &str) {
        let Some(row) = self.row(id) else { return };
        let title = row.title.clone();
        let entry = row.entries.iter().find_map(|e| self.catalog.iter().find(|a| a.desktop_id == *e));
        let result = match entry {
            Some(entry) => crate::launch::launch_entry(entry).map(|_| ()),
            None => Err(tr("No encuentro su acceso directo.").to_owned()),
        };
        if let Err(e) = result {
            self.fail(&trf("No se pudo abrir {}", &[&title]), &e, None);
        }
    }

    fn act(&mut self, action: Action) {
        self.dirty = true;
        match action {
            Action::Search | Action::Nothing => {}
            Action::ClearSearch => self.type_search(String::new()),
            Action::Category(c) => {
                self.category = c;
                self.installed_only = false;
                self.type_search(String::new());
                self.scroll = 0.;
            }
            Action::ByName(v) => { self.by_name = v; self.scroll = 0.; }
            Action::Installed(v) => {
                self.category = "all";
                self.type_search(String::new());
                self.installed_only = v;
                self.scroll = 0.;
            }
            Action::Reset => {
                self.type_search(String::new());
                self.category = "all";
                self.installed_only = false;
            }
            Action::PickFile => self.pick_file(),
            Action::UpdateAll => self.submit(Task::Update, tr("las apps").into()),
            Action::Card(id) => {
                self.detail_scroll = 0.;
                self.picture = 0;
                self.modal = Some(Modal::Detail(id));
            }
            Action::Manage(id) => self.modal = Some(Modal::Manage(id)),
            Action::Picture(i) => self.picture = i,
            Action::Install(id) => {
                if let Some(row) = self.row(&id) {
                    let (program, title) = (row.program.clone(), row.title.clone());
                    self.submit(Task::Install { id, program }, title);
                }
            }
            Action::Open(id) => self.launch(&id),
            Action::ToggleDownload(pid) => {
                if let Some(job) = self.job.as_mut().filter(|j| j.pid == pid) {
                    job.set_paused(!job.paused);
                }
            }
            Action::Dequeue(task) => {
                self.queue.retain(|(pending, _)| *pending != task);
            }
            Action::Cancel(pid) => {
                if let Some(job) = self.job.as_mut().filter(|j| j.pid == pid && j.can_pause()) {
                    job.cancelled = true;
                    job.signal(rustix::process::Signal::TERM);
                    // TERM queda pendiente si el grupo está suspendido.
                    job.set_paused(false);
                }
            }
            Action::AskRemove(id) => self.modal = Some(Modal::Remove { id, data: false }),
            Action::RemoveData => {
                if let Some(Modal::Remove { data, .. }) = &mut self.modal {
                    *data = !*data;
                }
            }
            Action::ConfirmRemove => {
                if let Some(Modal::Remove { id, data }) = self.modal.take()
                    && let Some(row) = self.row(&id)
                {
                    let (program, title) = (row.program.clone(), row.title.clone());
                    self.submit(Task::Remove { id, program, data }, title);
                }
            }
            Action::Files => self.permit(Permission::Files),
            Action::Network => self.permit(Permission::Network),
            Action::Development => self.permit(Permission::Development),
            Action::ConfirmFile => {
                if let Some(Modal::Review { path, info, files, network }) = self.modal.take() {
                    self.submit(Task::File { path, files, network }, text(&info, "title"));
                    self.modal = Some(Modal::Working);
                }
            }
            Action::Extract => {
                if let Some(Modal::Error { extract: Some(path), .. }) = self.modal.take() {
                    self.extract(path);
                }
            }
            Action::Submit => {
                if self.password.as_ref().is_some_and(|p| !p.0.is_empty()) {
                    self.answer(true);
                }
            }
            Action::Deny => self.answer(false),
            Action::Close => {
                // Lo que se instala sigue aunque se cierre la hoja.
                self.modal = None;
            }
        }
    }

    fn type_search(&mut self, text: String) {
        self.search = text;
        self.typed = Instant::now();
        self.scroll = 0.;
        self.found.clear();
        self.found_for.clear();
        self.searching = false;
    }

    /// Índices de las filas que se ven con los filtros actuales, en orden.
    fn visible(&self) -> Vec<usize> {
        let query = normalize(self.search.trim());
        let mut list: Vec<usize> = (0..self.rows.len())
            .filter(|i| {
                let r = &self.rows[*i];
                (self.category == "all" || r.category == self.category)
                    && (!self.installed_only || r.version.is_some())
                    && (self.online || r.version.is_some())
                    && r.key.contains(&query)
            })
            .collect();
        if self.by_name {
            list.sort_by(|a, b| self.rows[*a].key.cmp(&self.rows[*b].key));
        } else {
            // Al buscar, primero las que se llaman así.
            let place = |r: &Row| if query.is_empty() { 0 } else if r.key.starts_with(&query) { 0 } else if normalize(&r.title).contains(&query) { 1 } else { 2 };
            list.sort_by_cached_key(|i| {
                let r = &self.rows[*i];
                (place(r), !r.featured, r.rank, *i)
            });
        }
        list
    }

    fn installed(&self) -> usize {
        self.rows.iter().filter(|r| r.version.is_some()).count()
    }

    fn hit(&self, x: f32, y: f32) -> Option<&Action> {
        self.widgets.iter().rev().find(|(r, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h).map(|(_, a)| a)
    }

    // ── Dibujo ───────────────────────────────────────────────────────────────

    fn icon(&mut self, p: &mut P, r: Rect, row: &Row) {
        let side = r.w as u32;
        let key = (row.id.clone(), side);
        if !self.scaled.contains_key(&key)
            && let Some(icon) = self.icons.get(&row.id)
        {
            self.scaled.insert(key.clone(), crate::app_icons::scale(icon, side as usize, side as usize));
        }
        if let Some(image) = self.scaled.get(&key) {
            return p.c.draw_canvas(image, r.x as i32, r.y as i32);
        }
        if !row.flathub.is_empty() { self.ask(Want::Icon { id: row.id.clone(), flathub: row.flathub.clone() }); }
        let own = row.entries.iter().find_map(|e| self.catalog.iter().find(|a| a.desktop_id == *e)).and_then(|a| crate::app_icons::image(&a.id, side));
        if let Some(image) = own {
            return p.c.draw_canvas(&image, r.x as i32, r.y as i32);
        }
        // Una app sin imagen publicada conserva su nombre sin atribuirle un logo inventado.
        p.c.fill_rounded(r, r.w * 0.23, p.k.track);
    }

    fn navigation(&mut self, p: &mut P, x: f32, height: f32) {
        let k = p.k;
        p.c.fill_rect(Rect::new(x, 0., 192., height), k.side);
        crate::topbar::draw_cairn_mark(p.c, Rect::new(x + 17., 17., 36., 36.), 1.);
        p.text(x + 60., 42., tr("Tienda"), 20., 700., k.fg);
        let mut link = |y: f32, glyph: &str, label: &str, action: Action, selected: bool| {
            let r = Rect::new(x + 10., y, 172., 36.);
            if selected || self.hover.as_ref() == Some(&action) {
                p.c.fill_rounded(r, 11., if selected { k.accent_soft } else { k.hover });
            }
            let ink = if selected { k.accent_text } else { k.fg };
            crate::icon::draw(p.c, glyph, Rect::new(r.x + 11., y + 9., 18., 18.), 1.9, ink);
            let label = ellipsis(p.t, label, 128., 13., 600.);
            p.text(r.x + 38., y + 23., &label, 13., 600., ink);
            self.widgets.push((r, action));
        };
        link(70., "Grid2x2", tr("Explorar"), Action::Category("all"), self.category == "all" && !self.installed_only);
        link(108., "Package", tr("Mis apps"), Action::Installed(true), self.installed_only);
        let count = self.queue.len() + usize::from(self.job.is_some());
        let mut label = tr("Descargas").to_owned();
        if count > 0 { label.push_str(&format!("  ({count})")); }
        link(146., "Download", &label, Action::Category("downloads"), self.category == "downloads");
        let icons = ["Globe", "Briefcase", "PenTool", "Film", "Code", "Settings", "Gamepad2", "BookOpen"];
        for (i, ((id, label), glyph)) in CATEGORIES.into_iter().skip(1).zip(icons).enumerate() {
            link(212. + i as f32 * 37., glyph, tr(label), Action::Category(id), self.category == id);
        }
        link(height - 51., "Package", tr("Instalar archivo…"), Action::PickFile, false);
        p.text(x + 22., 202., tr("Categorías"), 12., 600., k.muted);
    }

    fn downloads(&mut self, p: &mut P, x: f32, w: f32, h: f32) {
        let k = p.k;
        p.text(x, 48., tr("Descargas"), 26., 700., k.fg);
        let mut top = 76.;
        if let Some(job) = &self.job {
            p.c.fill_rounded(Rect::new(x, top, w, 112.), 18., k.card);
            self.draw_progress(p, x + 52., top + 56., 30., job.fraction());
            let name = ellipsis(p.t, &job.title, w - 254., 18., 700.);
            p.text(x + 104., top + 36., &name, 18., 700., k.fg);
            p.text(x + 104., top + 61., job.text(), 13., 500., k.muted);
            let amount = job.amount();
            let pct = job.fraction().map(|f| format!("{} %", (100. * f).floor() as u32));
            let status = match pct {
                Some(v) if !amount.is_empty() && v != amount => format!("{v}  ·  {amount}"),
                Some(v) => v,
                None => tr("Esperando datos de progreso…").into(),
            };
            p.text(x + 104., top + 85., &status, 13., 600., k.accent_text);
            if job.can_pause() {
                self.widgets.push((Rect::new(x + 16., top + 20., 72., 72.), Action::ToggleDownload(job.pid)));
                let r = Rect::new(x + w - 134., top + 38., 114., 36.);
                let action = Action::Cancel(job.pid);
                secondary(p, r, tr("Cancelar"), self.hover.as_ref() == Some(&action));
                self.widgets.push((r, action));
            }
            top += 136.;
        }
        if self.queue.is_empty() {
            self.max_scroll = 0.;
            let label = if self.job.is_some() { tr("La cola está vacía") } else { tr("No hay descargas pendientes") };
            p.text_c(x + w / 2., top + 66., label, 15., 500., k.muted);
            return;
        }
        p.text(x, top + 18., &format!("{}  ({})", tr("En cola"), self.queue.len()), 16., 600., k.fg);
        top += 36.;
        let height = (h - top - 12.).max(1.);
        self.max_scroll = (self.queue.len() as f32 * 68. - height).max(0.);
        let mut view = Canvas::new(w as usize, height as usize);
        let mut q = P { c: &mut view, t: p.t, k };
        for (i, (task, title)) in self.queue.iter().enumerate() {
            let y = i as f32 * 68. - self.scroll.min(self.max_scroll);
            if y + 60. <= 0. || y >= height { continue; }
            q.c.fill_rounded(Rect::new(0., y, w, 60.), 12., k.card);
            q.text_c(28., y + 35., &(i + 1).to_string(), 14., 600., k.muted);
            let name = ellipsis(q.t, title, w - 206., 15., 600.);
            q.text(56., y + 35., &name, 15., 600., k.fg);
            let action = Action::Dequeue(task.clone());
            let r = Rect::new(w - 134., y + 12., 114., 36.);
            secondary(&mut q, r, tr("Cancelar"), self.hover.as_ref() == Some(&action));
            let start = r.y.max(0.);
            let end = (r.y + r.h).min(height);
            if end > start { self.widgets.push((Rect::new(x + r.x, top + start, r.w, end - start), action)); }
        }
        p.c.draw_canvas(&view, x as i32, top as i32);
        if self.max_scroll > 0. {
            let thumb = (height * height / (height + self.max_scroll)).max(28.);
            let y = top + (height - thumb) * self.scroll.min(self.max_scroll) / self.max_scroll;
            p.c.fill_rounded(Rect::new(x + w + 7., y, 4., thumb), 2., k.line_strong);
        }
    }

    fn header(&mut self, p: &mut P, x: f32, w: f32) {
        let k = p.k;
        let mut search = Rect::new(x, 18., w, 40.);
        if let Some(job) = self.job.as_ref().filter(|j| j.can_pause()) {
            search.w -= 188.;
            let r = Rect::new(x + w - 178., 18., 178., 40.);
            let action = Action::ToggleDownload(job.pid);
            let hover = self.hover.as_ref() == Some(&action);
            p.c.fill_rounded(r, 12., if hover { k.accent_soft } else { k.card });
            self.draw_progress(p, r.x + 21., 38., 13., job.fraction());
            let title = ellipsis(p.t, &job.title, 126., 12., 600.);
            p.text(r.x + 43., 34., &title, 12., 600., k.fg);
            let label = if !hover { job.text() } else if job.paused { tr("Reanudar") } else { tr("Pausar") };
            let status = job.fraction().map_or_else(|| label.to_owned(), |f| format!("{label}  {} %", (100. * f).floor() as u32));
            let status = ellipsis(p.t, &status, 126., 11., 500.);
            p.text(r.x + 43., 49., &status, 11., 500., k.accent_text);
            self.widgets.push((r, action));
        }
        field(p, search, "Search", &self.search, tr("Buscar aplicaciones"), self.modal.is_none() && self.password.is_none());
        self.widgets.push((search, Action::Search));
        if !self.search.is_empty() {
            let r = Rect::new(x + search.w - 38., 22., 32., 32.);
            crate::icon::draw(p.c, "X", Rect::new(r.x + 8., r.y + 8., 16., 16.), 2., k.muted);
            self.widgets.push((r, Action::ClearSearch));
        }
        let title = if self.installed_only { tr("Mis apps") }
            else if self.category == "all" { tr("Explorar") }
            else { tr(CATEGORIES.iter().find(|c| c.0 == self.category).unwrap().1) };
        let end = p.text(x, 99., title, 24., 700., k.fg);
        if self.loaded && self.search.is_empty() {
            let count = if self.fetching { tr("Cargando Flathub…").to_owned() }
                else { trf("{} apps", &[&self.visible().len()]) };
            p.text(end + 12., 98., &count, 13., 500., k.muted);
        }
        if self.installed_only && self.installed() > 0 && self.online {
            let busy = self.job.as_ref().is_some_and(|j| j.task == Task::Update) || self.queue.iter().any(|q| q.0 == Task::Update);
            let label = if busy { tr("Actualizando…") } else { tr("Actualizar todo") };
            let uw = p.t.measure(label, style(13.5, 600., k.fg)) + 32.;
            let r = Rect::new(x + w - uw, 72., uw, 36.);
            secondary(p, r, label, !busy && self.hover == Some(Action::UpdateAll));
            if let Some(job) = self.job.as_ref().filter(|j| j.task == Task::Update && !j.can_pause()) {
                self.draw_progress(p, r.x - 23., 90., 12., job.fraction());
            }
            if !busy { self.widgets.push((r, Action::UpdateAll)); }
        } else if !self.installed_only {
            self.segments(p, x + w, 72., &[(tr("Destacadas"), Action::ByName(false), !self.by_name), (tr("A–Z"), Action::ByName(true), self.by_name)], true);
        }
    }

    fn spotlight(&mut self, p: &mut P, r: Rect, row: &Row, hits: &mut Vec<(Rect, Action)>) {
        let action = Action::Card(row.id.clone());
        let hue = Color::hex(row.hue);
        let night = Color::from(cairn_theme::colors::BRAND.night);
        let tint = if self.hover.as_ref() == Some(&action) { 0.62 } else { 0.5 };
        p.c.fill_rounded_with(r, 20., |t| night.mix(hue, tint - t * 0.25));
        hits.push((r, action));
        self.need_listing(row);
        let url = self.listings.get(&row.id).and_then(|l| l.pictures.first()).cloned();
        if let Some(url) = &url { self.request_photo(url); }
        let photo = url.as_ref().and_then(|url| self.photos.get(url)).and_then(Option::as_ref);
        if let Some(photo) = photo {
            let ratio = ((r.w - 48.) / photo.width as f32).min(154. / photo.height as f32);
            let (w, h) = (ratio * photo.width as f32, ratio * photo.height as f32);
            let frame = Rect::new(r.x+(r.w-w)/2., r.y+14.+(154.-h)/2., w, h);
            p.c.draw_canvas_scaled(photo, frame, 1.);
        } else {
            self.icon(p, Rect::new(r.x + (r.w - 104.)/2., r.y + 39., 104., 104.), row);
        }
        let by = r.y + 180.;
        p.c.fill_rounded(Rect::new(r.x + 8., by, r.w - 16., 64.), 14., night.with_alpha(0.72));
        self.icon(p, Rect::new(r.x + 20., by + 10., 44., 44.), row);
        let title = ellipsis(p.t, &row.title, r.w - 130., 17., 700.);
        p.text(r.x + 76., by + 27., &title, 17., 700., Color::WHITE);
        let summary = ellipsis(p.t, tr(&row.summary), r.w - 130., 12.5, 500.);
        p.text(r.x + 76., by + 46., &summary, 12.5, 500., Color::WHITE.with_alpha(0.83));
        crate::icon::draw(p.c, "ChevronRight", Rect::new(r.x+r.w-43., by+22., 20., 20.), 2., Color::WHITE);
    }

    fn segments(&mut self, p: &mut P, x: f32, y: f32, options: &[(&str, Action, bool)], right: bool) {
        let k = p.k;
        let widths: Vec<f32> = options.iter().map(|o| p.t.measure(o.0, style(13., 600., k.fg)) + 28.).collect();
        let w = widths.iter().sum::<f32>() + 6.;
        let r = Rect::new(if right { x - w } else { x }, y, w, 34.);
        p.c.fill_rounded(r, 11., k.track);
        let mut cx = r.x + 3.;
        for ((label, action, on), w) in options.iter().zip(widths) {
            let s = Rect::new(cx, r.y + 3., w, 28.);
            if *on {
                p.c.fill_rounded(s, 9., k.card_solid);
            }
            p.text_c(s.x + w / 2., s.y + 19., label, 13., 600., if *on { k.fg } else { k.muted });
            self.widgets.push((s, action.clone()));
            cx += w;
        }
    }

    fn draw_progress(&self, p: &mut P, x: f32, y: f32, radius: f32, f: Option<f32>) {
        let paused = self.job.as_ref().is_some_and(|j| j.paused);
        let t = if paused || self.prefs.reduced_motion { 0. } else { self.started.elapsed().as_secs_f32() };
        let arc = if self.prefs.reduced_motion { f } else {
            self.job.as_ref().and_then(|j| j.displayed).or(f)
        };
        p.ring(x, y, radius, arc, t);
        if let Some(job) = self.job.as_ref().filter(|j| j.can_pause()) {
            let side = radius * 1.07;
            let rect = Rect::new(x - side / 2., y - side / 2., side, side);
            crate::icon::draw(p.c, if job.paused { "Play" } else { "Pause" }, rect, 2.7, p.k.accent_text);
        }
    }

    /// Botón de una fila: instalar, avance, abrir o instalado. Devuelve su ancho.
    fn pill(&mut self, p: &mut P, right: f32, cy: f32, row: &Row, clickable: &mut Vec<(Rect, Action)>) -> f32 {
        let k = p.k;
        let (label, action, strong) = if self.busy(&row.id) {
            let f = self.job.as_ref().and_then(Job::fraction);
            self.draw_progress(p, right - 18., cy, 13., f);
            if let Some(job) = self.job.as_ref().filter(|j| j.can_pause()) {
                clickable.push((Rect::new(right - 36., cy - 18., 36., 36.), Action::ToggleDownload(job.pid)));
            }
            if let Some(v) = f {
                p.text_r(right - 42., cy + 4., &format!("{} %", (v * 100.).floor() as u32), 12., 600., k.muted);
            }
            return 88.;
        } else if self.queued(&row.id) {
            (tr("En cola"), None, false)
        } else if row.version.is_none() {
            (tr("Instalar"), Some(Action::Install(row.id.clone())), true)
        } else if row.entries.is_empty() {
            (tr("Instalado"), None, false)
        } else {
            (tr("Abrir"), Some(Action::Open(row.id.clone())), false)
        };
        let w = p.t.measure(label, style(12.5, 600., k.fg)) + 28.;
        let r = Rect::new(right - w, cy - 15., w, 30.);
        let hover = action.is_some() && self.hover == action;
        let (fill, color) = match (strong, action.is_some()) {
            (true, _) => (if hover { k.accent } else { k.accent_soft }, if hover { Color::WHITE } else { k.accent_text }),
            (_, true) => (if hover { k.line_strong } else { k.track }, k.fg),
            _ => (Color::WHITE.with_alpha(0.), k.muted),
        };
        p.c.fill_rounded(r, 15., fill);
        p.text_c(r.x + w / 2., r.y + 20., label, 12.5, 600., color);
        if let Some(action) = action {
            clickable.push((r, action));
        }
        w
    }

    fn card(&mut self, p: &mut P, r: Rect, row: &Row, clickable: &mut Vec<(Rect, Action)>) {
        let k = p.k;
        let action = Action::Card(row.id.clone());
        if self.hover.as_ref() == Some(&action) { p.c.fill_rounded(r, 14., k.card_hover); }
        p.c.fill_rect(Rect::new(r.x + 76., r.y + r.h - 1., r.w - 90., 1.), k.line);
        clickable.push((r, action));
        let pill = self.pill(p, r.x + r.w - 14., r.y + r.h / 2., row, clickable);
        self.icon(p, Rect::new((r.x + 14.).round(), (r.y + 18.).round(), 48., 48.), row);
        let tx = r.x + 76.;
        let max = r.w - 76. - pill - 26.;
        let title = ellipsis(p.t, &row.title, max, 15., 650.);
        p.text(tx, r.y + 36., &title, 15., 650., k.fg);
        let summary = ellipsis(p.t, tr(&row.summary), max, 12.5, 400.);
        p.text(tx, r.y + 56., &summary, 12.5, 400., k.muted);
    }

    fn list(&mut self, p: &mut P, area: Rect) {
        let k = p.k;
        let mut view = Canvas::new(area.w as usize, area.h as usize);
        let mut q = P { c: &mut view, t: p.t, k };
        let mut clickable = Vec::new();
        let columns = if area.w >= 1080. { 3 } else if area.w >= 704. { 2 } else { 1 };
        let cw = ((area.w - GAP * (columns - 1) as f32) / columns as f32).floor();
        let mut y = -self.scroll;
        if !self.online {
            let r = Rect::new(0., y, area.w, 76.);
            q.c.fill_rounded(r, 18., k.card);
            crate::icon::draw(q.c, "WifiOff", Rect::new(22., y + 25., 26., 26.), 2., k.muted);
            q.text(66., y + 33., tr("Sin conexión a internet"), 14.5, 700., k.fg);
            let body = ellipsis(q.t, tr("Conéctate a una red para descargar apps. Las que ya tienes siguen aquí."), area.w - 90., 12.5, 400.);
            q.text(66., y + 53., &body, 12.5, 400., k.muted);
            y += 76. + GAP;
        }
        if !self.loaded {
            for i in 0..8 {
                let r = Rect::new((i % columns) as f32 * (cw + GAP), y + (i / columns) as f32 * (CARD_H + GAP), cw, CARD_H);
                q.c.fill_rounded(r, 18., k.card);
            }
        } else {
            // Posiciones en `rows` y, tras ellas, en `found`: solo se copia lo que se dibuja.
            let total = self.rows.len();
            let more = if self.installed_only || self.category != "all" { 0 } else { self.found.len() };
            let groups: [Vec<usize>; 2] = [self.visible(), (total..total + more).collect()];
            let pick = |s: &Self, i: usize| if i < total { s.rows[i].clone() } else { s.found[i - total].clone() };
            let nothing = groups.iter().all(Vec::is_empty);
            for (n, group) in groups.into_iter().enumerate() {
                if group.is_empty() {
                    continue;
                }
                if n == 1 {
                    q.text(2., y + 22., tr("Más programas"), 14., 700., k.fg);
                    q.text_r(area.w - 2., y + 22., tr("Colección de Nixpkgs"), 12., 500., k.muted);
                    y += 36.;
                }
                let mut group = group.as_slice();
                if n == 0 && !self.installed_only && !self.by_name && self.category == "all"
                    && self.search.is_empty() && group.len() > 2 && self.rows[group[1]].featured {
                    let count = columns.min(2);
                    let width = (area.w - GAP * (count - 1) as f32) / count as f32;
                    if y + 252. > 0. {
                        for (i, at) in group[..count].iter().enumerate() {
                            let row = pick(self, *at);
                            self.spotlight(&mut q, Rect::new(i as f32 * (width + GAP), y, width, 252.), &row, &mut clickable);
                        }
                    }
                    group = &group[count..];
                    y += 252.;
                    q.text(2., y + 32., tr("Más para explorar"), 17., 700., k.fg);
                    y += 46.;
                }
                let lines = group.len().div_ceil(columns);
                for (i, at) in group.iter().enumerate() {
                    let r = Rect::new((i % columns) as f32 * (cw + GAP), y + (i / columns) as f32 * (CARD_H + GAP), cw, CARD_H);
                    if r.y + r.h > 0. && r.y < area.h {
                        let row = pick(self, *at);
                        self.card(&mut q, r, &row, &mut clickable);
                    }
                }
                y += lines as f32 * (CARD_H + GAP);
            }
            if self.searching {
                q.text_c(area.w / 2., y + 24., tr("Buscando más programas…"), 13., 500., k.muted);
                y += 40.;
            } else if nothing && self.online {
                let r = Rect::new(0., y, area.w, 150.);
                q.c.fill_rounded(r, 18., k.card);
                q.text_c(area.w / 2., y + 46., tr("No hay apps que coincidan"), 15., 600., k.fg);
                q.text_c(area.w / 2., y + 68., tr("Prueba con otra búsqueda o quita los filtros."), 13., 400., k.muted);
                let b = Rect::new(area.w / 2. - 75., y + 90., 150., 36.);
                secondary(&mut q, b, tr("Borrar filtros"), self.hover == Some(Action::Reset));
                clickable.push((b, Action::Reset));
                y += 150.;
            }
        }
        let total = y + self.scroll;
        self.max_scroll = (total - area.h).max(0.);
        p.c.draw_canvas(&view, area.x as i32, area.y as i32);
        for (r, a) in clickable {
            let (y0, y1) = (r.y.max(0.), (r.y + r.h).min(area.h));
            if y1 > y0 {
                self.widgets.push((Rect::new(area.x + r.x, area.y + y0, r.w, y1 - y0), a));
            }
        }
        if self.max_scroll > 0. {
            let bar = (area.h * area.h / total).max(32.);
            let y = area.y + (area.h - bar) * self.scroll / self.max_scroll;
            p.c.fill_rounded(Rect::new(area.x + area.w + 8., y, 4., bar), 2., k.line_strong);
        }
    }

    /// Velo y hoja centrada; devuelve su esquina.
    fn sheet(&mut self, p: &mut P, window: (f32, f32), w: f32, h: f32, close: Action) -> Rect {
        let k = p.k;
        p.c.fill_rect(Rect::new(0., 0., window.0, window.1), Color::hex(0x05060f).with_alpha(0.55));
        self.widgets.clear();
        self.widgets.push((Rect::new(0., 0., window.0, window.1), close));
        let r = Rect::new(((window.0 - w) / 2.).round(), ((window.1 - h) / 2.).max(8.).round(), w, h);
        p.c.drop_shadow(r, 22., Shadow { offset_x: 0., offset_y: 18., blur: 46., spread: -8., color: Color::BLACK.with_alpha(0.55) });
        p.c.fill_rounded(r, 22., k.menu);
        p.c.stroke_rounded(r, 22., 1., k.line_strong);
        self.widgets.push((r, Action::Nothing));
        r
    }

    fn pair(&mut self, p: &mut P, r: Rect, left: (&str, Action), right: (&str, Action), enabled: bool, danger: bool) {
        let half = (r.w - 58.) / 2.;
        let a = Rect::new(r.x + 24., r.y + r.h - 62., half, 38.);
        secondary(p, a, left.0, self.hover.as_ref() == Some(&left.1));
        self.widgets.push((a, left.1));
        let b = Rect::new(a.x + half + 10., a.y, half, 38.);
        if danger {
            p.c.fill_rounded(b, 11., Color::hex(if self.hover.as_ref() == Some(&right.1) { 0xee6b74 } else { 0xe5565f }));
            p.text_c(b.x + half / 2., b.y + 24., right.0, 13.5, 600., Color::WHITE);
        } else {
            primary(p, b, right.0, None, enabled, self.hover.as_ref() == Some(&right.1));
        }
        if enabled {
            self.widgets.push((b, right.1));
        }
    }

    /// Interruptor con título y explicación; devuelve dónde sigue.
    #[allow(clippy::too_many_arguments)]
    fn switch(&mut self, p: &mut P, x: f32, y: f32, w: f32, icon: &str, title: &str, detail: &str, on: bool, action: Action) -> f32 {
        let k = p.k;
        let r = Rect::new(x, y, w, 56.);
        p.c.fill_rounded(r, 14., k.card);
        crate::icon::draw(p.c, icon, Rect::new(x + 15., y + 18., 20., 20.), 2., k.accent_text);
        p.text(x + 48., y + 24., title, 13.5, 600., k.fg);
        let detail = ellipsis(p.t, detail, w - 116., 12., 400.);
        p.text(x + 48., y + 42., &detail, 12., 400., k.muted);
        toggle(p.c, Rect::new(x + w - 56., y + 16., 42., 24.), on, k);
        self.widgets.push((r, action));
        y + 62.
    }

    fn permissions(&mut self, p: &mut P, x: f32, y: f32, w: f32, files: bool, network: bool) -> f32 {
        let y = self.switch(p, x, y, w, "Folder", tr("Tus carpetas"), tr("Documentos, Descargas, Imágenes y las demás"), files, Action::Files);
        self.switch(p, x, y, w, "Globe", tr("Internet"), tr("Conectarse a la red"), network, Action::Network)
    }

    fn facts(&self, p: &mut P, x: f32, mut y: f32, w: f32, rows: &[(&str, String)]) -> f32 {
        let k = p.k;
        for (i, (key, value)) in rows.iter().enumerate() {
            if i > 0 {
                p.c.fill_rect(Rect::new(x, y, w, 1.), k.line);
            }
            p.text(x, y + 21., key, 13., 400., k.muted);
            let max = w - p.t.measure(key, style(13., 400., k.muted)) - 20.;
            let value = ellipsis(p.t, value, max, 13., 600.);
            p.text_r(x + w, y + 21., &value, 13., 600., k.fg);
            y += 32.;
        }
        y
    }

    fn request_photo(&mut self, url: &str) {
        if self.photos.contains_key(url) { return; }
        if self.photos.len() >= 8 {
            let Some(old) = self.photos.iter().find_map(|(k, v)| v.is_some().then(|| k.clone())) else { return };
            self.photos.remove(&old);
        }
        self.photos.insert(url.to_owned(), None);
        let (tx, url) = (self.tx.clone(), url.to_owned());
        std::thread::spawn(move || {
            let image = flathub::screenshot(&url);
            let _ = tx.send(Event::Picture(url, image));
        });
    }

    fn app_page(&mut self, p: &mut P, window: (f32, f32), id: &str) {
        let Some(row) = self.row(id).cloned() else { self.modal = None; return };
        self.need_listing(&row);
        let k = p.k;
        self.widgets.clear();
        p.c.fill_rect(Rect::new(0., 0., window.0, window.1), k.bg);
        let width = (window.0 - 80.).min(960.);
        let x = (window.0 - width) / 2.;
        let back = Rect::new(x, 14., 112., 34.);
        secondary(p, back, tr("Volver"), self.hover == Some(Action::Close));
        self.widgets.push((back, Action::Close));
        self.icon(p, Rect::new(x, 64., 92., 92.), &row);
        let title = ellipsis(p.t, &row.title, width - 390., 26., 700.);
        p.text(x + 112., 95., &title, 26., 700., k.fg);
        let summary = ellipsis(p.t, tr(&row.summary), width - 390., 14., 500.);
        p.text(x + 112., 119., &summary, 14., 500., k.muted);
        let developer = self.listings.get(id).map(|a| a.developer.as_str()).unwrap_or("");
        let label = ellipsis(p.t, developer, width - 390., 13., 500.);
        p.text(x + 112., 143., &label, 13., 500., k.accent_text);
        let mut buttons = Vec::new();
        self.pill(p, x + width, 102., &row, &mut buttons);
        self.widgets.extend(buttons);
        if row.version.is_some() || self.busy(id) {
            let manage = Rect::new(x + width - 250., 85., 134., 34.);
            let action = Action::Manage(id.to_owned());
            secondary(p, manage, tr("Gestionar"), self.hover == Some(action.clone()));
            self.widgets.push((manage, action));
        }
        if self.busy(id) && let Some(job) = &self.job {
            let status = if job.fraction().is_none() && job.can_pause() && !job.paused {
                tr("Esperando datos de progreso…")
            } else { job.text() };
            p.text_r(x + width, 146., status, 12., 500., k.muted);
        }
        let urls = self.listings.get(id).map(|a| a.pictures.clone()).unwrap_or_default();
        let top = 180.;
        let mut y = -self.detail_scroll;
        let mut pane = Canvas::new(width as usize, (window.1 - top) as usize);
        let mut q = P { c: &mut pane, t: p.t, k };

        if self.picture >= urls.len() { self.picture = 0; }
        if let Some(url) = urls.get(self.picture) {
            self.request_photo(url);
            let height = (window.1 - 330.).clamp(200., 380.);
            q.c.fill_rounded(Rect::new(0., y, width, height), 18., k.track);
            if let Some(Some(image)) = self.photos.get(url) {
                let ratio = ((width - 104.) / image.width as f32).min((height - 16.) / image.height as f32);
                let (w, h) = (ratio * image.width as f32, ratio * image.height as f32);
                q.c.draw_canvas_scaled(image, Rect::new((width - w)/2., y + (height - h)/2., w, h), 1.);
            }
            if urls.len() > 1 {
                for (left, glyph, next) in [(8., "ChevronLeft", (self.picture + urls.len()-1)%urls.len()),
                    (width-48., "ChevronRight", (self.picture+1)%urls.len())] {
                    let cy = y + height/2.;
                    if cy >= 20. && cy + 20. <= window.1 - top {
                        q.c.fill_circle(left+20., cy, 18., k.card_solid);
                        crate::icon::draw(q.c, glyph, Rect::new(left+10., cy-10., 20., 20.), 2., k.fg);
                        self.widgets.push((Rect::new(x+left, top+cy-20., 40., 40.), Action::Picture(next)));
                    }
                }
                q.text_c(width/2., y + height + 18., &format!("{} / {}", self.picture+1, urls.len()), 12., 600., k.muted);
                y += 24.;
            }
            y += height + 14.;
        }
        let mut facts = vec![(tr("Origen"), tr(origin(&row)).to_owned())];
        if let Some(v) = &row.version { facts.push((tr("Versión"), v.clone())); }
        if let Some(info) = self.listings.get(id) {
            if row.source == Source::Flathub {
                if info.size > 0 { facts.push((tr("Descarga"), fmt_bytes(info.size))); }
                if !info.permissions.is_empty() {
                    facts.push((tr("Podrá usar"), info.permissions.iter().map(|t| tr(t)).collect::<Vec<_>>().join(", ")));
                }
            }
            if !info.license.is_empty() { facts.push((tr("Licencia en Flathub"), info.license.clone())); }
            if !info.description.is_empty() {
                q.text(0., y + 22., tr("Descripción de Flathub"), 17., 700., k.fg);
                y = q.wrap(0., y + 48., width, &info.description, 14., k.fg, 21.) + 12.;
            }
        }
        y = self.facts(&mut q, 0., y, width, &facts);
        self.detail_max = (y + 30. + self.detail_scroll - (window.1-top)).max(0.);
        if self.detail_scroll > self.detail_max {
            self.detail_scroll = self.detail_max;
            self.dirty = true;
        }
        p.c.draw_canvas(&pane, x as i32, top as i32);
        if self.detail_max > 0. {
            let h = window.1 - top;
            let bar = h*h/(h+self.detail_max);
            p.c.fill_rounded(Rect::new(window.0-10., top+(h-bar)*self.detail_scroll/self.detail_max, 4., bar), 2., k.line_strong);
        }
    }

    fn paint_detail(&mut self, p: &mut P, window: (f32, f32), id: &str) {
        let Some(row) = self.row(id).cloned() else { return };
        let k = p.k;
        let busy = self.busy(id);
        let mut facts = vec![(tr("Origen"), tr(origin(&row)).to_owned())];
        if let Some(v) = row.version.clone().filter(|v| !v.is_empty()) {
            facts.push((tr("Versión"), v));
        }
        if let Some(l) = &row.local {
            facts.push((tr("Ocupa"), fmt_bytes(l.size)));
        }
        let w = 480.;
        let extra = if row.local.is_some() { 214. } else { 44. };
        let h = 118. + facts.len() as f32 * 32. + extra + if busy { 46. } else { 0. } + 80.;
        let r = self.sheet(p, window, w, h, Action::Close);
        let x = r.x + 24.;
        self.icon(p, Rect::new(x, r.y + 24., 72., 72.), &row);
        let title = ellipsis(p.t, &row.title, w - if row.version.is_some() { 230. } else { 144. }, 20., 700.);
        p.text(x + 90., r.y + 52., &title, 20., 700., k.fg);
        p.wrap(x + 90., r.y + 74., w - 138., &clip(tr(&row.summary), 110), 13., k.muted, 18.);
        let mut y = self.facts(p, x, r.y + 112., w - 48., &facts);
        if let Some(l) = row.local.clone() {
            p.text(x, y + 20., tr("Permisos"), 12.5, 600., k.muted);
            y = self.permissions(p, x, y + 28., w - 48., l.files, l.network);
            y = self.switch(p, x, y, w - 48., "Code", tr("Herramienta de desarrollo"), tr("Tu carpeta personal entera y tus órdenes: git, node, agentes"), l.development, Action::Development);
        } else {
            let note = match (row.source, row.version.is_some()) {
                (Source::Flathub, _) => tr("Viene de Flathub y se abre aislada, con los permisos que indica su ficha."),
                (Source::Nix, _) => tr("Programa libre, compilado y firmado por Nixpkgs."),
                _ => tr("Se descarga de la página de su fabricante y se abre aislada del sistema."),
            };
            p.wrap(x, y + 22., w - 48., note, 12.5, k.muted, 17.);
            y += 44.;
        }
        if busy && let Some(job) = &self.job {
            self.draw_progress(p, x + 16., y + 15., 13., job.fraction());
            if job.can_pause() {
                self.widgets.push((Rect::new(x - 2., y - 3., 36., 36.), Action::ToggleDownload(job.pid)));
            }
            p.text(x + 44., y + 13., job.text(), 12.5, 500., k.fg);
            p.text(x + 44., y + 30., &job.amount(), 12., 500., k.muted);
        }
        let close = (tr("Cerrar"), Action::Close);
        if busy {
            // Lo que ya se está guardando se termina; la descarga se puede dejar.
            let stop = self.job.as_ref().is_some_and(Job::can_pause);
            self.pair(p, r, close, (tr("Cancelar"), Action::Cancel(self.job.as_ref().unwrap().pid)), stop, false);
        } else if self.queued(id) {
            self.pair(p, r, close, (tr("En cola"), Action::Nothing), false, false);
        } else if row.version.is_none() {
            self.pair(p, r, close, (tr("Instalar"), Action::Install(row.id)), true, false);
        } else {
            // Quitar no es lo habitual: va aparte, arriba a la derecha.
            let label = tr("Quitar…");
            let lw = p.t.measure(label, style(12.5, 600., k.fg)) + 20.;
            let link = Rect::new(r.x + r.w - 16. - lw, r.y + 14., lw, 28.);
            let hover = self.hover.as_ref().is_some_and(|h| *h == Action::AskRemove(row.id.clone()));
            if hover {
                p.c.fill_rounded(link, 9., Color::hex(0xe5565f).with_alpha(0.15));
            }
            p.text_c(link.x + lw / 2., link.y + 19., label, 12.5, 600., Color::hex(0xe5565f));
            self.widgets.push((link, Action::AskRemove(row.id.clone())));
            if row.entries.is_empty() {
                let b = Rect::new(r.x + r.w - 154., r.y + r.h - 62., 130., 38.);
                secondary(p, b, tr("Cerrar"), self.hover == Some(Action::Close));
                self.widgets.push((b, Action::Close));
            } else {
                self.pair(p, r, close, (tr("Abrir"), Action::Open(row.id)), true, false);
            }
        }
    }

    fn paint_modal(&mut self, p: &mut P, window: (f32, f32), modal: Modal) {
        let k = p.k;
        match modal {
            Modal::Detail(id) => self.app_page(p, window, &id),
            Modal::Manage(id) => self.paint_detail(p, window, &id),
            Modal::Working => {
                let r = self.sheet(p, window, 440., 196., Action::Nothing);
                let x = r.x + 24.;
                let Some(job) = &self.job else { return };
                self.draw_progress(p, x + 34., r.y + 68., 28., job.fraction());
                if job.can_pause() {
                    self.widgets.push((Rect::new(x + 2., r.y + 36., 64., 64.), Action::ToggleDownload(job.pid)));
                } else if let Some(f) = job.fraction() {
                    p.text_c(x + 34., r.y + 73., &format!("{}%", (f * 100.).floor() as u32), 12., 700., k.fg);
                }
                let title = ellipsis(p.t, &trf("Instalando {}", &[&job.title]), 310., 17., 700.);
                p.text(x + 82., r.y + 48., &title, 17., 700., k.fg);
                p.text(x + 82., r.y + 74., job.text(), 13., 500., k.muted);
                if job.can_pause() || job.progress.is_some_and(|(_, total)| total > 0) {
                    p.text(x + 82., r.y + 96., &job.amount(), 12.5, 500., k.muted);
                }
                let b = Rect::new(r.x + r.w - 154., r.y + r.h - 62., 130., 38.);
                secondary(p, b, tr("Ocultar"), self.hover == Some(Action::Close));
                self.widgets.push((b, Action::Close));
            }
            Modal::Reading(path) => {
                let r = self.sheet(p, window, 420., 120., Action::Close);
                let name = ellipsis(p.t, &path.file_name().unwrap_or_default().to_string_lossy(), 372., 15., 700.);
                p.text(r.x + 24., r.y + 52., &name, 15., 700., k.fg);
                p.text(r.x + 24., r.y + 76., tr("Mirando qué hay dentro…"), 13., 400., k.muted);
            }
            Modal::Review { path, info, files, network } => {
                let w = 480.;
                let mut facts = vec![(tr("Tipo"), tr(kind_name(&text(&info, "kind"))).to_owned())];
                let version = text(&info, "version");
                if !version.is_empty() {
                    facts.push((tr("Versión"), version));
                }
                if let Some(old) = info["installed"].as_str() {
                    facts.push((tr("Reemplaza a"), old.to_owned()));
                }
                if let Some(n) = info["size"].as_u64().filter(|n| *n > 0) {
                    facts.push((tr("Tamaño"), fmt_bytes(n)));
                }
                let h = 112. + facts.len() as f32 * 32. + 152. + 62. + 76.;
                let r = self.sheet(p, window, w, h, Action::Nothing);
                let x = r.x + 24.;
                tile(p, Rect::new(x, r.y + 24., 60., 60.), 0x4a86f5, "Package");
                let title = ellipsis(p.t, &trf("¿Instalar {}?", &[&text(&info, "title")]), w - 126., 18., 700.);
                p.text(x + 78., r.y + 49., &title, 18., 700., k.fg);
                let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let file = ellipsis(p.t, &file, w - 126., 12.5, 400.);
                p.text(x + 78., r.y + 71., &file, 12.5, 400., k.muted);
                let y = self.facts(p, x, r.y + 100., w - 48., &facts);
                p.text(x, y + 20., tr("Podrá usar"), 12.5, 600., k.muted);
                let y = self.permissions(p, x, y + 28., w - 48., files, network);
                p.wrap(x, y + 18., w - 48., tr("Se instala aislada, solo para tu cuenta y sin tocar el sistema. Aun así, instala solo archivos de sitios en los que confíes."), 12.5, k.muted, 17.);
                self.pair(p, r, (tr("Cancelar"), Action::Close), (tr("Instalar"), Action::ConfirmFile), true, false);
            }
            Modal::Remove { id, data } => {
                let Some(row) = self.row(&id).cloned() else { return };
                // Las aisladas guardan sus datos aparte y se pueden borrar con ellas.
                let local = row.local.is_some() || row.source == Source::Flathub;
                let r = self.sheet(p, window, 440., if local { 262. } else { 190. }, Action::Nothing);
                let x = r.x + 24.;
                self.icon(p, Rect::new(x, r.y + 24., 48., 48.), &row);
                let y = p.wrap_bold(x + 64., r.y + 44., 328., &trf("¿Quitar {}?", &[&row.title]));
                p.wrap(x + 64., y, 328., tr("Puedes volver a instalarla cuando quieras."), 13., k.muted, 18.);
                if local {
                    self.switch(p, x, r.y + 112., 392., "Trash2", tr("Borrar también sus datos"), tr("Ajustes, sesiones y archivos que guardó la app"), data, Action::RemoveData);
                }
                self.pair(p, r, (tr("Cancelar"), Action::Close), (tr("Quitar"), Action::ConfirmRemove), true, true);
            }
            Modal::Error { heading, body, extract } => {
                let body = clip(&body, 260);
                let lines = wrapped(p, &body, 372., 13.) + wrapped(p, &heading, 310., 17.);
                let r = self.sheet(p, window, 440., 150. + lines as f32 * 20., Action::Close);
                let x = r.x + 24.;
                crate::icon::draw(p.c, "Info", Rect::new(x, r.y + 30., 26., 26.), 2., Color::hex(0xe5565f));
                let y = p.wrap_bold(x + 42., r.y + 48., 340., &heading);
                p.wrap(x, y + 14., 392., &body, 13., k.muted, 19.);
                if extract.is_some() {
                    self.pair(p, r, (tr("Cerrar"), Action::Close), (tr("Extraer aquí"), Action::Extract), true, false);
                } else {
                    let b = Rect::new(r.x + r.w - 154., r.y + r.h - 62., 130., 38.);
                    primary(p, b, tr("Entendido"), None, true, self.hover == Some(Action::Close));
                    self.widgets.push((b, Action::Close));
                }
            }
        }
    }

    fn paint_password(&mut self, p: &mut P, window: (f32, f32)) {
        let k = p.k;
        let Some((typed, wrong)) = self.password.clone() else { return };
        let r = self.sheet(p, window, 420., 300., Action::Nothing);
        let cx = r.x + r.w / 2.;
        p.c.fill_circle(cx, r.y + 52., 26., k.accent_soft);
        crate::icon::draw(p.c, "Lock", Rect::new(cx - 12., r.y + 40., 24., 24.), 2., k.accent_text);
        p.text_c(cx, r.y + 106., tr("Escribe tu contraseña"), 18., 700., k.fg);
        let body = match &self.job {
            Some(Job { task: Task::Update, .. }) => tr("CairnOS la necesita para actualizar las apps").to_owned(),
            Some(job) => trf("CairnOS la necesita para guardar {}", &[&job.title]),
            None => String::new(),
        };
        let body = ellipsis(p.t, &body, 372., 13., 400.);
        p.text_c(cx, r.y + 128., &body, 13., 400., k.muted);
        let dots = "•".repeat(typed.chars().count());
        field(p, Rect::new(r.x + 24., r.y + 148., r.w - 48., 44.), "Lock", &dots, tr("Contraseña"), true);
        if wrong {
            p.text_c(cx, r.y + 214., tr("Esa no es. Prueba otra vez."), 12.5, 600., Color::hex(0xe5565f));
        }
        self.pair(p, r, (tr("Cancelar"), Action::Deny), (tr("Continuar"), Action::Submit), !typed.is_empty(), false);
    }
}

fn origin(row: &Row) -> &'static str {
    match (row.source, &row.local) {
        (Source::Flathub, _) => "Flathub",
        (Source::Nix, _) => "Colección de Nixpkgs",
        (Source::Official, _) => "Página del fabricante",
        (Source::File, Some(l)) => kind_name(&l.kind),
        (Source::File, None) => "Archivo descargado",
    }
}

/// Nombre de cada tipo de paquete para quien no los conoce.
fn kind_name(kind: &str) -> &'static str {
    match kind {
        "deb" => "Paquete de Ubuntu y Debian (.deb)",
        "rpm" => "Paquete de Fedora (.rpm)",
        "appimage" => "AppImage",
        "tar" => "Programa comprimido (.tar)",
        _ => "Archivo descargado",
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_owned() } else { s.chars().take(max - 1).collect::<String>() + "…" }
}

/// Líneas que ocupará un texto.
fn wrapped(p: &mut P, s: &str, width: f32, size: f32) -> usize {
    let st = style(size, 500., p.k.fg);
    let (mut lines, mut x) = (1, 0.);
    for word in s.split_whitespace() {
        let w = p.t.measure(word, st) + size * 0.28;
        if x + w > width && x > 0. {
            lines += 1;
            x = 0.;
        }
        x += w;
    }
    lines
}

/// Mosaico de color con glifo, como el de las apps del sistema.
fn tile(p: &mut P, r: Rect, hue: u32, glyph: &str) {
    let hue = Color::hex(hue);
    let light = hue.mix(Color::WHITE, 0.66);
    p.c.fill_rounded_with(r, r.w * 0.24, |t| light.mix(hue, 1. - t));
    let g = r.w * 0.5;
    let inner = Rect::new(r.x + (r.w - g) / 2., r.y + (r.h - g) / 2., g, g);
    if !crate::icon::draw(p.c, glyph, inner, 2., Color::WHITE) {
        crate::icon::draw(p.c, "Package", inner, 2., Color::WHITE);
    }
}

impl AppUi for Store {
    fn title(&self) -> String {
        tr("Tienda").into()
    }
    fn app_id(&self) -> &str {
        "org.cairnos.Store"
    }
    fn size(&self) -> (u32, u32) {
        (1080, 700)
    }
    fn min_size(&self) -> (u32, u32) {
        (820, 560)
    }
    fn paint(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let theme = crate::preferences::theme(&self.prefs);
        let k = Kit::new(&theme);
        let (wf, hf) = (w as f32, h as f32);
        let mut c = Canvas::new(w as usize, h as usize);
        self.widgets.clear();
        let mut p = P { c: &mut c, t: text, k: &k };
        p.c.fill_rect(Rect::new(0., 0., wf, hf), k.bg);
        self.navigation(&mut p, 0., hf);
        let width = (wf - 240.).min(1240.);
        let x = 192. + ((wf - 192. - width) / 2.).floor();
        if self.category == "downloads" {
            self.downloads(&mut p, x, width, hf);
        } else {
            self.header(&mut p, x, width);
            let area = Rect::new(x, 122., width, (hf - 136.).max(1.));
            self.list(&mut p, area);
        }
        if self.scroll > self.max_scroll {
            self.scroll = self.max_scroll;
            self.dirty = true;
        }
        if let Some(modal) = self.modal.clone() {
            self.paint_modal(&mut p, (wf, hf), modal);
        }
        self.paint_password(&mut p, (wf, hf));
        c
    }
    fn pointer(&mut self, x: f32, y: f32) -> Cursor {
        let hover = self.hit(x, y).cloned();
        if hover != self.hover {
            self.hover = hover;
            self.dirty = true;
        }
        match &self.hover {
            Some(Action::Search) => Cursor::Text,
            // El velo que cierra la hoja no es un botón.
            None | Some(Action::Nothing) => Cursor::Default,
            Some(_) => Cursor::Pointer,
        }
    }
    fn press(&mut self, x: f32, y: f32, _: bool, _: bool) {
        if let Some(action) = self.hit(x, y).cloned() {
            self.act(action);
        }
    }
    fn scroll(&mut self, dy: f32) {
        if matches!(self.modal, Some(Modal::Detail(_))) && self.password.is_none() {
            self.detail_scroll = (self.detail_scroll + dy).clamp(0., self.detail_max);
            self.dirty = true;
        } else if self.modal.is_none() && self.password.is_none() {
            let next = (self.scroll + dy).clamp(0., self.max_scroll);
            if next != self.scroll {
                self.scroll = next;
                self.dirty = true;
            }
        }
    }
    fn key(&mut self, key: Key) {
        self.dirty = true;
        if let Some((typed, _)) = &mut self.password {
            match key {
                Key::Text(t) if typed.len() < 500 => typed.push_str(&t),
                Key::Backspace => {
                    typed.pop();
                }
                Key::Enter => self.act(Action::Submit),
                Key::Escape => self.act(Action::Deny),
                _ => {}
            }
            return;
        }
        if self.modal.is_some() {
            if key == Key::Escape {
                self.modal = None;
            }
            return;
        }
        match key {
            Key::Escape if self.category == "downloads" => self.act(Action::Category("all")),
            Key::Text(_) | Key::Backspace if self.category == "downloads" => {}
            Key::Text(t) => self.type_search(format!("{}{t}", self.search)),
            Key::Backspace => {
                let mut text = self.search.clone();
                text.pop();
                self.type_search(text);
            }
            Key::Escape => self.type_search(String::new()),
            Key::Down => self.scroll(CARD_H + GAP),
            Key::Up => self.scroll(-CARD_H - GAP),
            Key::PageDown => self.scroll(400.),
            Key::PageUp => self.scroll(-400.),
            Key::Home => self.scroll(f32::MIN),
            Key::End => self.scroll(f32::MAX),
            _ => {}
        }
    }
    fn animating(&self) -> bool {
        !self.prefs.reduced_motion && self.job.as_ref().is_some_and(|j| !j.paused && (j.fraction().is_none() || j.displayed != j.fraction()))
    }

    fn tick(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            self.event(event);
        }
        if let Some(bus) = &self.progress_bus {
            let value = match &self.job {
                None => -3,
                Some(j) if j.paused => -2,
                Some(j) => j.fraction().map_or(-1, |f| (f * 100.) as i32),
            };
            bus.store(value, std::sync::atomic::Ordering::Relaxed);
            if let Some((details, wake)) = &self.publisher {
                let snapshot = self.job.as_ref().map(|j| serde_json::json!({
                    "pid":j.pid,"controllable":j.can_pause(),"paused":j.paused,"progress": value, "title": j.title, "step": j.text(),
                    "percent": j.fraction().map(|f| (f*100.) as u32),
                    "bytes": j.progress.filter(|(_,total)| *total > 0).map(|_| j.amount()),
                    "queue": self.queue.len(), "next": self.queue.front().map(|v| &v.1)
                }).to_string()).unwrap_or_default();
                let mut old = details.lock().unwrap();
                if *old != snapshot {
                    *old = snapshot;
                    let _ = wake.try_send(());
                }
            }
        }
        let query = self.search.trim();
        if query.chars().count() > 1 && query != self.found_for && self.online && self.typed.elapsed() > Duration::from_millis(350) {
            self.found_for = query.to_owned();
            self.searching = true;
            self.dirty = true;
            let (tx, cairn, query) = (self.tx.clone(), self.cairn.clone(), query.to_owned());
            std::thread::spawn(move || {
                let found = json(&cairn, &["__find", &query]).unwrap_or(Value::Null);
                tx.send(Event::Found(query, found))
            });
        }
        if self.animating() {
            // Suaviza los saltos entre informes sin adelantar el porcentaje real.
            if let Some(job) = &mut self.job {
                let dt = job.last_frame.elapsed().as_secs_f32().min(0.05);
                job.last_frame = Instant::now();
                job.displayed = job.fraction().map(|target| {
                    let from = job.displayed.unwrap_or(0.);
                    if target - from < 0.002 { target } else { target - (target - from) * (-18. * dt).exp() }
                });
            }
            self.dirty = true;
        }
        self.install_pending();
        if self.checked.elapsed() > Duration::from_secs(2) {
            self.checked = Instant::now();
            let online = online();
            if online != self.online {
                self.online = online;
                self.dirty = true;
                // Los iconos que faltaban se piden al volver la red.
                if online {
                    self.photos.clear();
                    self.asked.clear();
                    self.fetch();
                    self.loaded = false;
                    self.reload();
                }
            }
            if crate::preferences::stamp() != self.stamp {
                self.stamp = crate::preferences::stamp();
                if let Some(prefs) = crate::preferences::load() {
                    self.prefs = prefs;
                    self.dirty = true;
                }
            }
        }
    }
    fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
    fn finished(&self) -> bool {
        self.finished
    }
    fn close(&mut self) {
        // Con la ventana cerrada nadie puede dar la contraseña; `cairn` sigue si no la necesita.
        if self.password.is_some() {
            self.answer(false);
        }
        self.modal = None;
        self.finished = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    #[test]
    fn browse_catalog() {
        let mut s = store("/nonexistent");
        let items: Vec<_> = include_str!("../../cairn-programs/data/store.tsv").lines()
            .filter(|l| !l.starts_with('#')).map(|line| {
                let f: Vec<_> = line.split('\t').collect();
                serde_json::json!({"id":f[0],"title":f[1],"source":"official","program":"","category":f[3],
                    "flathub":f[4],"hue":f[5],"glyph":f[6],"featured":f[7]=="1","summary":f[8]})
            }).collect();
        s.load(&serde_json::json!({"items":items,"programs":[],"apps":[]}));
        if let Ok(path) = std::env::var("CAIRN_STORE_PREVIEW") {
            if std::env::var_os("CAIRN_LIVE_LISTINGS").is_some() {
                for batch in s.rows.clone().chunks(4) {
                    let workers: Vec<_> = batch.iter().cloned().map(|row| std::thread::spawn(move || {
                        let listing = (flathub::listing(&row.flathub), flathub::icon(&row.flathub, Path::new("/nonexistent")));
                        (row, listing)
                    })).collect();
                    for worker in workers {
                    let (row, (info, icon)) = worker.join().unwrap();
                    if matches!(row.id.as_str(), "firefox" | "discord") && let Some(url) = info.pictures.first() {
                        s.photos.insert(url.clone(), flathub::screenshot(url));
                    }
                    s.event(Event::Listing(row.id.clone(), info));
                    s.event(Event::Icon(row.id, icon));
                }
                }
                eprintln!("apps={} icons={} descriptions={} galleries={}", s.rows.len(), s.icons.len(),
                    s.listings.values().filter(|v| !v.description.is_empty()).count(),
                    s.listings.values().filter(|v| !v.pictures.is_empty()).count());
                for row in &s.rows {
                    if !s.icons.contains_key(&row.id) { eprintln!("missing {}", row.flathub); }
                }
                assert_eq!(s.icons.len(), s.rows.len());
                assert!(!s.listings["firefox"].developer.is_empty());
                assert!(s.photos[&s.listings["firefox"].pictures[0]].is_some());
            }
            let mut fonts = crate::text::FontText::new().unwrap();
            let canvas = s.paint(1080, 700, &mut fonts);
            std::fs::write(&path, canvas.to_ppm()).unwrap();
            s.act(Action::Card("firefox".into()));
            std::fs::write(format!("{path}.detail"), s.paint(1080, 700, &mut fonts).to_ppm()).unwrap();
            s.act(Action::Close);
        }
        s.paint(820, 560, &mut NoText);
        for (id, _) in CATEGORIES {
            assert!(s.widgets.iter().any(|(_, a)| *a == Action::Category(id)));
        }
        click(&mut s, Action::Card("firefox".into()));
        assert!(matches!(s.modal, Some(Modal::Detail(_))));
    }

    fn sample() -> Value {
        serde_json::json!({
            "items": [
                {"id": "discord", "title": "Discord", "source": "official", "program": "", "category": "internet", "flathub": "", "hue": "5865f2", "glyph": "Send", "featured": true, "summary": "Chat"},
                {"id": "gimp", "title": "GIMP", "source": "nix", "program": "gimp", "category": "create", "flathub": "", "hue": "8a7a6a", "glyph": "Image", "featured": false, "summary": "Retoque"}],
            "programs": [{"name": "gimp", "version": "3.0", "window": true, "entries": ["gimp"]}, {"name": "git", "version": "2.5", "window": false, "entries": []}],
            "apps": [{"name": "demo", "title": "Demo", "version": "1", "entry": "cairn-demo", "kind": "tar", "size": 10, "files": true, "network": false, "summary": ""}]})
    }

    fn store(cairn: &str) -> Store {
        let mut s = Store::new(Desktop::default(), cairn.into());
        s.load(&sample());
        s
    }

    fn click(s: &mut Store, a: Action) {
        s.paint(980, 660, &mut NoText);
        let r = s.widgets.iter().find(|(_, x)| *x == a).unwrap_or_else(|| panic!("falta {a:?}")).0;
        let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
        assert_eq!(s.hit(x, y), Some(&a), "tapado");
        s.press(x, y, false, false);
    }

    fn settle(s: &mut Store, until: impl Fn(&Store) -> bool) {
        let limit = Instant::now() + Duration::from_secs(10);
        while !until(s) {
            assert!(Instant::now() < limit, "no llegó a tiempo: {:?}", s.modal);
            s.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// `cairn` de mentira: pide la contraseña dos veces e instala.
    fn fake(body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("cairn-store-{}-{n}", std::process::id()));
        std::fs::write(&path, format!("#!/bin/sh\ncase \"$1\" in __describe) echo '{}';; __find) echo '[]';; *) {body};; esac\n", sample())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn catalog_and_own_installs_are_listed_once() {
        let s = store("/nonexistent");
        let of = |id: &str| s.row(id).unwrap();
        assert_eq!(s.rows.len(), 4);
        assert!(of("discord").version.is_none());
        assert_eq!(of("gimp").version.as_deref(), Some("3.0"));
        assert_eq!(of("app:demo").local.as_ref().map(|l| (l.files, l.network)), Some((true, false)));
        assert!(of("nix:git").entries.is_empty());
        assert_eq!(s.installed(), 3);
        let found = serde_json::json!([{"name": "gimp"}, {"name": "jq", "summary": "JSON"}]);
        assert_eq!(found_rows(&found, &s.rows).len(), 1);
    }

    /// El catálogo completo no pesa. Capturas con el catálogo real: `CAIRN_FLATHUB` es la salida de `cairn __flathub`.
    #[test]
    fn whole_catalog_stays_light() {
        let mut s = store("/nonexistent");
        let real = std::env::var("CAIRN_FLATHUB").ok().map(|p| serde_json::from_slice::<Value>(&std::fs::read(p).unwrap()).unwrap());
        let shots = real.is_some();
        s.requests = Some(Requests::default());
        if shots {
            let items: Vec<_> = include_str!("../../cairn-programs/data/store.tsv").lines().filter(|l| !l.starts_with('#')).map(|line| {
                let f: Vec<_> = line.split('\t').collect();
                serde_json::json!({"id": f[0], "title": f[1], "source": "official", "category": f[3], "flathub": f[4], "flatpak": f[0] != "ghostty",
                    "hue": f[5], "glyph": f[6], "featured": f[7] == "1", "summary": f[8]})
            }).collect();
            s.load(&serde_json::json!({"items": items}));
            s.event(Event::Popular(flathub::popular()));
        }
        let apps = real.unwrap_or_else(|| {
            let apps: Vec<_> = (0..3500).map(|i| serde_json::json!({"id": format!("org.test.App{i}"), "title": format!("App {i}"), "summary": "Una app de prueba", "category": "games"})).collect();
            serde_json::json!({"icons": "/x", "apps": apps})
        });
        s.event(Event::Catalog(Ok(apps)));
        assert!(s.rows.len() > 3000);
        let mut fonts = crate::text::FontText::new();
        let mut shot = |s: &mut Store, name: &str| {
            let Some(fonts) = fonts.as_mut().ok().filter(|_| shots) else { return s.paint(1080, 700, &mut NoText).width };
            s.paint(1080, 700, fonts);
            let wanted: Vec<Want> = s.asked.drain().collect();
            for want in wanted {
                let event = match want {
                    Want::Icon { id, flathub } => Event::Icon(id, flathub::icon(&flathub, &s.index)),
                    Want::Listing { id, flathub } => Event::Listing(id, flathub::listing(&flathub)),
                };
                s.event(event);
            }
            let urls: Vec<String> = s.listings.values().filter_map(|l| l.pictures.first().cloned()).take(3).collect();
            for url in urls { s.photos.insert(url.clone(), flathub::screenshot(&url)); }
            let started = Instant::now();
            let canvas = s.paint(1080, 700, fonts);
            eprintln!("{name}: {:?}", started.elapsed());
            std::fs::write(format!("/tmp/tienda-{name}.ppm"), canvas.to_ppm()).unwrap();
            canvas.width
        };
        shot(&mut s, "inicio");
        s.act(Action::Category("games"));
        shot(&mut s, "juegos");
        s.scroll(9000.);
        shot(&mut s, "juegos-abajo");
        assert!(s.max_scroll > 10000.);
        s.act(Action::Category("all"));
        s.key(Key::Text("ajedrez".into()));
        shot(&mut s, "busqueda");
        let card = s.rows.iter().rfind(|r| r.category == "games").unwrap().id.clone();
        s.act(Action::Card(if shots { "flathub:com.valvesoftware.Steam".into() } else { card }));
        shot(&mut s, "ficha");
        assert!(matches!(s.modal, Some(Modal::Detail(_))));
    }

    #[test]
    fn pending_x11_apps_are_prepared_not_reinstalled() {
        let cairn = fake("sleep 2");
        let mut s = store(cairn.to_str().unwrap());
        s.load(&serde_json::json!({"items": [],
            "flatpaks": [{"id": "com.brave.Browser", "title": "Brave", "summary": "", "version": "1", "entries": []}]}));
        s.online = true;
        s.pending = vec![
            crate::pending_apps::Pending { id: "com.brave.Browser".into(), browser: false, x11: true },
            crate::pending_apps::Pending { id: "org.test.Missing".into(), browser: false, x11: false },
        ];
        s.install_pending();
        // La de X11 ya instalada solo prepara la compatibilidad; la que falta se instala.
        assert_eq!(s.job.as_ref().map(|j| &j.task), Some(&Task::X11 { program: "com.brave.Browser".into() }));
        assert_eq!(s.job.as_ref().unwrap().title, "la compatibilidad con X11 de Brave");
        let queued: Vec<&Task> = s.queue.iter().map(|(t, _)| t).collect();
        assert_eq!(queued, [&Task::Install { id: "flathub:org.test.Missing".into(), program: "org.test.Missing".into() }]);
        assert_eq!(Task::X11 { program: "com.brave.Browser".into() }.arguments(), ["x11"]);
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn flathub_fills_the_store_without_repeating_apps() {
        let mut s = store("/nonexistent");
        s.load(&serde_json::json!({
            "items": [{"id": "gimp", "title": "GIMP", "source": "nix", "program": "gimp", "category": "create", "flathub": "org.gimp.GIMP", "flatpak": true, "featured": true, "summary": "Retoque"}],
            "flatpaks": [{"id": "org.test.Mine", "title": "Mine", "summary": "", "version": "2", "entries": ["org.test.Mine"]}]}));
        s.event(Event::Catalog(Ok(serde_json::json!({"icons": "/x", "apps": [
            {"id": "org.gimp.GIMP", "title": "GNU Image", "summary": "Edit", "category": "create"},
            {"id": "org.test.Mine", "title": "Mine", "summary": "Own", "category": "util"},
            {"id": "org.test.Rare", "title": "Rare", "summary": "Chess", "category": "games"},
            {"id": "org.test.Known", "title": "Known", "summary": "Chess", "category": "games"}]}))));
        s.event(Event::Popular(vec!["org.test.Known".into()]));
        assert_eq!(s.rows.len(), 4);
        // La selección de CairnOS conserva sus textos, pero se instala desde Flathub.
        let gimp = s.row("gimp").unwrap();
        assert_eq!((gimp.title.as_str(), gimp.program.as_str(), gimp.source), ("GIMP", "org.gimp.GIMP", Source::Flathub));
        let mine = s.row("flathub:org.test.Mine").unwrap();
        assert_eq!((mine.version.as_deref(), mine.category.as_str()), (Some("2"), "util"));
        click(&mut s, Action::Category("games"));
        let order: Vec<_> = s.visible().into_iter().map(|i| s.rows[i].title.clone()).collect();
        assert_eq!(order, ["Known", "Rare"], "primero la más instalada");
        // Al recargar tras instalar, el catálogo sigue ahí.
        let described = s.described.clone();
        s.load(&described);
        assert_eq!(s.rows.len(), 4);
    }

    #[test]
    #[ignore = "requiere dbus-run-session"]
    fn downloads_indicator_opens_store() {
        let mut s = store("/nonexistent");
        let progress = Arc::new(std::sync::atomic::AtomicI32::new(47));
        let details = Details::default();
        let service = DownloadBus { details: details.clone(), progress: progress.clone(), tx: s.tx.clone() };
        let _bus = zbus::block_on(zbus::connection::Builder::session().name("org.cairnos.Downloads")
            .serve_at("/org/cairnos/Downloads", service).build()).unwrap();
        let mut monitor = crate::indicators::Monitor::spawn();
        let until = Instant::now() + Duration::from_secs(8);
        while !monitor.poll() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(monitor.items.len(), 1);
        *details.lock().unwrap() = serde_json::json!({"title":"Steam","percent":47,"queue":2,"next":"GIMP"}).to_string();
        let start = Instant::now();
        zbus::block_on(async {
            let p = zbus::Proxy::new(&_bus,"org.cairnos.Indicators","/org/cairnos/Indicators","org.cairnos.Indicators").await.unwrap();
            p.call::<_,_,()>("Refresh",&()).await.unwrap();
        });
        let wake = monitor.wake.as_ref().unwrap();
        let mut fds = [rustix::event::PollFd::new(wake,rustix::event::PollFlags::IN)];
        let wait = rustix::event::Timespec { tv_sec: 0, tv_nsec: 700_000_000 };
        assert_eq!(rustix::event::poll(&mut fds, Some(&wait)).unwrap(), 1);
        assert!(monitor.poll());
        eprintln!("indicator_refresh_ms={}",start.elapsed().as_millis());
        assert_eq!(monitor.items[0].details["title"],"Steam");
        let mut canvas = Canvas::new(1280,236);
        monitor.preview.hover(Some(0),true);
        monitor.preview(&mut canvas,&[Rect::new(1100.,8.,32.,26.)], &mut NoText,&crate::preferences::theme(&s.prefs),true);
        assert!(canvas.data.iter().any(|p|p[3]>0.9));
        s.close();
        monitor.activate(0, 20., 20.);
        settle(&mut s, |s| !s.finished());
        progress.store(-3, std::sync::atomic::Ordering::Relaxed);
        while !monitor.poll() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(monitor.items.is_empty());
    }

    #[test]
    fn background_queue_survives_window_close() {
        let cairn = fake("echo '@paso descargar'; echo '@avance 450'; sleep 0.5");
        let mut s = store(cairn.to_str().unwrap());
        s.progress_bus = Some(Arc::new(std::sync::atomic::AtomicI32::new(-3)));
        click(&mut s, Action::Install("discord".into()));
        s.submit(Task::Update, "Update".into());
        s.close();
        assert!(s.finished());
        settle(&mut s, |s| s.job.as_ref().is_some_and(|j| j.task == Task::Update && j.fraction().is_some()));
        assert_eq!(s.progress_bus.as_ref().unwrap().load(std::sync::atomic::Ordering::Relaxed), 45);
        s.event(Event::Present(None));
        assert!(!s.finished());
        assert_eq!(s.category, "downloads");
        settle(&mut s, |s| s.job.is_none());
        assert!(s.queue.is_empty());
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn downloads_cancel_only_the_selected_pending_task() {
        let cairn = fake("echo '@paso descargar'; sleep 15");
        let mut s = store(cairn.to_str().unwrap());
        click(&mut s, Action::Install("discord".into()));
        settle(&mut s, |s| s.job.as_ref().is_some_and(Job::can_pause));
        let pid = s.job.as_ref().unwrap().pid;
        let task = Task::Install { id: "demo2".into(), program: "demo2".into() };
        s.submit(task.clone(), "Demo".into());
        s.submit(Task::Update, "Update".into());
        click(&mut s, Action::Category("downloads"));
        click(&mut s, Action::Dequeue(task));
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue.front().unwrap().0, Task::Update);
        click(&mut s, Action::Dequeue(Task::Update));
        assert!(s.queue.is_empty());
        click(&mut s, Action::Cancel(pid));
        settle(&mut s, |s| s.job.is_none());
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn pause_and_resume_the_same_download() {
        let cairn = fake("echo '@paso descargar'; echo '@avance 420'; sleep 0.6; echo '@paso comprobar'; sleep 0.5");
        let mut s = store(cairn.to_str().unwrap());
        click(&mut s, Action::Install("discord".into()));
        settle(&mut s, |s| s.job.as_ref().is_some_and(|j| j.fraction() == Some(0.42)));
        let pid = s.job.as_ref().unwrap().pid;
        s.modal = Some(Modal::Detail("discord".into()));
        click(&mut s, Action::ToggleDownload(pid));
        std::thread::sleep(Duration::from_millis(750));
        s.tick();
        assert!(s.job.as_ref().unwrap().paused);
        assert!(!s.animating());
        assert_eq!(s.job.as_ref().unwrap().fraction(), Some(0.42));
        s.modal = None;
        click(&mut s, Action::ToggleDownload(pid));
        settle(&mut s, |s| s.job.as_ref().is_some_and(|j| j.step == "comprobar"));
        s.act(Action::ToggleDownload(pid));
        assert!(!s.job.as_ref().unwrap().paused);
        settle(&mut s, |s| s.job.is_none());
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn cancel_while_paused() {
        let cairn = fake("echo '@paso descargar'; sleep 15");
        let mut s = store(cairn.to_str().unwrap());
        click(&mut s, Action::Install("discord".into()));
        settle(&mut s, |s| s.job.as_ref().is_some_and(Job::can_pause));
        let pid = s.job.as_ref().unwrap().pid;
        s.close();
        s.event(Event::Control(pid+1,"pause".into()));
        assert!(!s.job.as_ref().unwrap().paused);
        s.event(Event::Control(pid,"pause".into()));
        assert!(s.finished());
        s.event(Event::Control(pid,"resume".into()));
        assert!(!s.job.as_ref().unwrap().paused);
        s.event(Event::Control(pid,"pause".into()));
        assert!(s.job.as_ref().unwrap().paused);
        s.event(Event::Control(pid,"cancel".into()));
        assert!(s.finished());
        settle(&mut s, |s| s.job.is_none());
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn flatpak_progress_updates_the_ring() {
        let cairn = fake("echo '@paso descargar'; echo '@avance 420'; sleep 1");
        let mut s = store(cairn.to_str().unwrap());
        click(&mut s, Action::Install("discord".into()));
        settle(&mut s, |s| s.job.as_ref().is_some_and(|j| j.fraction() == Some(0.42)));
        settle(&mut s, |s| s.job.is_none());
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn filters_and_search() {
        let mut s = store("/nonexistent");
        click(&mut s, Action::Category("create"));
        assert_eq!(s.visible().len(), 1);
        click(&mut s, Action::Category("all"));
        click(&mut s, Action::Installed(true));
        assert_eq!(s.visible().len(), 3);
        s.key(Key::Text("zzz".into()));
        assert!(s.visible().is_empty());
        s.paint(980, 660, &mut NoText);
        click(&mut s, Action::Reset);
        assert_eq!(s.rows[s.visible()[0]].id, "discord");
    }

    #[test]
    fn password_is_asked_in_the_window() {
        let cairn = fake("echo '@paso descargar'; echo '@descarga 5 10'; echo @clave; read a; echo @clave-mal; read b; [ \"$a$b\" = malabuena ] || { echo 'cairn: clave distinta' >&2; exit 1; }");
        let mut s = store(cairn.to_str().unwrap());
        click(&mut s, Action::Install("discord".into()));
        settle(&mut s, |s| s.password.is_some());
        assert_eq!(s.job.as_ref().unwrap().fraction(), Some(0.5));
        s.key(Key::Enter);
        assert!(s.password.is_some(), "sin escribir nada no continúa");
        s.key(Key::Text("mala".into()));
        s.paint(980, 660, &mut NoText);
        assert!(!s.widgets.iter().any(|w| matches!(w.1, Action::Card(_))), "lo de atrás no recibe clics");
        click(&mut s, Action::Submit);
        settle(&mut s, |s| s.password.as_ref().is_some_and(|p| p.1));
        s.key(Key::Text("buena".into()));
        s.key(Key::Enter);
        settle(&mut s, |s| s.job.is_none());
        assert_eq!(s.modal, None);
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn saying_no_to_the_password_is_not_an_error() {
        let cairn = fake("echo @clave; read a; [ -n \"$a\" ] || exit 1");
        let mut s = store(cairn.to_str().unwrap());
        click(&mut s, Action::Install("discord".into()));
        settle(&mut s, |s| s.password.is_some());
        click(&mut s, Action::Deny);
        settle(&mut s, |s| s.job.is_none());
        assert_eq!(s.modal, None);
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn a_failed_tar_offers_to_extract_it() {
        let cairn = fake("if [ \"$1\" = inspect ]; then echo '{\"kind\":\"tar\",\"name\":\"fotos\",\"title\":\"Fotos\",\"version\":\"\",\"size\":5}'; else echo 'cairn: no hay programa' >&2; exit 1; fi");
        let mut s = store(cairn.to_str().unwrap());
        s.open_file("/tmp/fotos.tar.gz".into());
        settle(&mut s, |s| matches!(s.modal, Some(Modal::Review { .. })));
        click(&mut s, Action::Network);
        click(&mut s, Action::ConfirmFile);
        settle(&mut s, |s| matches!(&s.modal, Some(Modal::Error { body, extract: Some(_), .. }) if body == "No hay programa"));
        std::fs::remove_file(cairn).unwrap();
    }

    #[test]
    fn every_sheet_fits_the_smallest_window() {
        let mut s = store("/nonexistent");
        let info = serde_json::json!({"kind": "deb", "title": "Demo", "version": "1", "installed": "0.9", "size": 5000});
        for modal in [
            Modal::Detail("app:demo".into()),
            Modal::Detail("gimp".into()),
            Modal::Manage("app:demo".into()),
            Modal::Working,
            Modal::Remove { id: "app:demo".into(), data: false },
            Modal::Review { path: "/tmp/demo.deb".into(), info, files: true, network: true },
            Modal::Error { heading: "No se pudo".into(), body: "motivo ".repeat(60), extract: Some("/tmp/a.tar".into()) },
        ] {
            s.modal = Some(modal.clone());
            let (w, h) = s.min_size();
            s.paint(w, h, &mut NoText);
            for (r, a) in &s.widgets {
                assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= w as f32 && r.y + r.h <= h as f32, "{modal:?}: {a:?} {r:?}");
            }
        }
    }

    /// Los textos del catálogo también se traducen.
    #[test]
    fn store_texts_are_translated() {
        let map = crate::i18n::keys();
        let table = include_str!("../../cairn-programs/data/store.tsv");
        let summaries = table.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.rsplit('\t').next());
        let kinds = ["deb", "rpm", "appimage", "tar", ""].map(kind_name);
        let missing: Vec<&str> = summaries
            .chain(CATEGORIES.iter().map(|c| c.1))
            .chain(kinds)
            .chain(["Colección de Nixpkgs", "Página del fabricante", "Internet", "Todos tus archivos", "Algunas carpetas", "Cámara y mandos", "Sonido"])
            .filter(|t| !map.contains(t))
            .collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
