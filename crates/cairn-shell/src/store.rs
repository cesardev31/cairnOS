//! Tienda e instalador de archivos. Todo lo hace `cairn`: aquí solo se muestra el
//! catálogo, se sigue su avance (líneas `@…`) y se le pasa la contraseña.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::app_window::{AppUi, Cursor, Key};
use crate::apps::{AppEntry, normalize};
use crate::desktop_render::TextPainter;
use crate::file_dialog::{primary, secondary};
use crate::i18n::{tr, trf};
use crate::paint::{Canvas, Color, Rect, Shadow};
use crate::preferences::Desktop;
use crate::settings::{Kit, P, ellipsis, field, fmt_bytes, style, toggle};

/// Categorías de `data/store.tsv`, con su nombre visible.
pub const CATEGORIES: [(&str, &str); 8] = [
    ("all", "Todas"),
    ("internet", "Internet"),
    ("office", "Oficina"),
    ("create", "Creación"),
    ("media", "Multimedia"),
    ("dev", "Desarrollo"),
    ("util", "Utilidades"),
    ("games", "Juegos"),
];

/// Extensiones que se ofrecen en «Instalar archivo».
const PACKAGES: &str = "glob:*.deb\tglob:*.rpm\tglob:*.AppImage\tglob:*.appimage\tglob:*.tar\tglob:*.tar.*\tglob:*.tgz\tglob:*.txz\tglob:*.tbz\tglob:*.tbz2\tglob:*.tzst";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Nix,
    Official,
    File,
}

/// App aislada que se instaló de un paquete: lo que guarda `cairn` de ella.
#[derive(Debug, Clone, PartialEq)]
struct Local {
    kind: String,
    size: u64,
    files: bool,
    network: bool,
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
            };
            if let Some(a) = list("apps").find(|a| !nix && a["name"] == row.program.as_str()) {
                row.version = Some(text(a, "version"));
                row.entries = vec![text(a, "entry")];
                row.local = Some(local(a));
            } else if let Some(p) = list("programs").find(|p| nix && p["name"] == row.program.as_str()) {
                row.version = Some(text(p, "version"));
                row.entries = entries(p);
            }
            row
        })
        .collect();
    let extra = |id: String, title: String, summary: String, source, program: String| Row {
        id, title, summary, source, program,
        category: String::new(), hue: 0x7d83a8, glyph: "Package".into(), flathub: String::new(), featured: false,
        version: None, entries: Vec::new(), local: None,
    };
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

/// Programas de `cairn __find` que la tienda no lista ya.
fn found_rows(v: &Value, known: &[Row]) -> Vec<Row> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = text(p, "name");
            (!name.is_empty() && !known.iter().any(|r| r.source == Source::Nix && r.program == name)).then(|| Row {
                id: format!("nix:{name}"), title: name.clone(), summary: text(p, "summary"), category: String::new(),
                hue: 0x7d83a8, glyph: "Package".into(), flathub: String::new(), featured: false, source: Source::Nix,
                program: name, version: None, entries: Vec::new(), local: None,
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
        }
    }
}

enum Event {
    Loaded(Result<Value, String>),
    Found(String, Value),
    Icon(String, Option<Canvas>),
    Line(String),
    Done(Result<(), String>),
    Inspected(PathBuf, Result<Value, String>),
    Picked(Option<PathBuf>),
    Extracted(Result<PathBuf, String>),
}

/// Trabajo en marcha: `cairn` hace uno a la vez.
struct Job {
    task: Task,
    title: String,
    step: String,
    progress: Option<(u64, u64)>,
    input: Option<ChildStdin>,
    pid: u32,
    /// Nombre de lo instalado, cuando `cairn` lo dice.
    ready: Option<String>,
    cancelled: bool,
}

impl Job {
    fn text(&self) -> &'static str {
        match self.step.as_str() {
            "descargar" => tr("Descargando…"),
            "comprobar" => tr("Comprobando firmas…"),
            "bibliotecas" => tr("Preparando las bibliotecas comunes…"),
            "organizar" => tr("Organizando la app…"),
            _ if matches!(self.task, Task::Remove { .. }) => tr("Quitando…"),
            _ => tr("Preparando…"),
        }
    }
    fn fraction(&self) -> Option<f32> {
        self.progress.filter(|p| p.1 > 0).map(|(done, total)| (done as f32 / total as f32).clamp(0., 1.))
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Modal {
    Detail(String),
    Reading(PathBuf),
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
    Install(String),
    Open(String),
    Cancel,
    AskRemove(String),
    RemoveData,
    ConfirmRemove,
    Files,
    Network,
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
    let out = Command::new(cairn).args(args).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(reason(&String::from_utf8_lossy(&out.stderr)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

/// Icono publicado en Flathub; se guarda para no pedirlo dos veces.
fn fetch_icon(id: &str) -> Option<Canvas> {
    let directory = PathBuf::from(std::env::var_os("HOME")?).join(".cache/cairn/tienda");
    let path = directory.join(format!("{id}.png"));
    if let Some(icon) = std::fs::read(&path).ok().and_then(|b| crate::app_icons::decode_png(&b)) {
        return Some(icon);
    }
    let out = Command::new("/usr/bin/curl")
        .args(["--silent", "--fail", "--location", "--proto", "=https", "--max-time", "20", "--max-filesize", "1048576", "--url"])
        .arg(format!("https://dl.flathub.org/repo/appstream/x86_64/icons/128x128/{id}.png"))
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let icon = crate::app_icons::decode_png(&out.stdout)?;
    let temporary = directory.join(format!(".{id}.{}", std::process::id()));
    let _ = std::fs::create_dir_all(&directory)
        .and_then(|_| std::fs::write(&temporary, &out.stdout))
        .and_then(|_| std::fs::rename(&temporary, path));
    Some(icon)
}

impl Store {
    pub fn new(prefs: Desktop, cairn: PathBuf) -> Self {
        let (tx, rx) = channel();
        Self {
            prefs, stamp: crate::preferences::stamp(), cairn, rows: Vec::new(), found: Vec::new(), found_for: String::new(),
            searching: false, typed: Instant::now(), loaded: false, online: true, checked: Instant::now(), catalog: Vec::new(),
            icons: HashMap::new(), scaled: HashMap::new(), search: String::new(), category: "all", by_name: false,
            installed_only: false, scroll: 0., max_scroll: 0., widgets: Vec::new(), hover: None, modal: None, password: None,
            job: None, queue: VecDeque::new(), tx, rx, dirty: true, finished: false,
        }
    }

    /// Lee el catálogo y empieza a traer los iconos.
    pub fn start(&mut self) {
        self.online = online();
        self.reload();
    }

    fn reload(&mut self) {
        self.catalog = crate::apps::catalog();
        crate::app_icons::register_catalog(&self.catalog);
        let (tx, cairn) = (self.tx.clone(), self.cairn.clone());
        std::thread::spawn(move || tx.send(Event::Loaded(json(&cairn, &["__describe"]))));
    }

    fn load(&mut self, v: &Value) {
        let first = !self.loaded;
        self.rows = rows(v);
        self.found.retain(|f| !self.rows.iter().any(|r| r.id == f.id));
        self.loaded = true;
        if !first {
            return;
        }
        let mut wanted: Vec<(bool, String, String)> =
            self.rows.iter().filter(|r| !r.flathub.is_empty()).map(|r| (!r.featured, r.id.clone(), r.flathub.clone())).collect();
        wanted.sort();
        let wanted = std::sync::Arc::new(std::sync::Mutex::new(VecDeque::from(wanted)));
        for _ in 0..4 {
            let (tx, wanted) = (self.tx.clone(), wanted.clone());
            std::thread::spawn(move || {
                while let Some((_, id, flathub)) = wanted.lock().ok().and_then(|mut w| w.pop_front()) {
                    if tx.send(Event::Icon(id, fetch_icon(&flathub))).is_err() {
                        break;
                    }
                }
            });
        }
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
            task, title, step: String::new(), progress: None, input: child.stdin.take(), pid: child.id(), ready: None, cancelled: false,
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
            }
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
                if let (Task::File { files, network, .. }, Some(name)) = (&job.task, &job.ready) {
                    for (what, on) in [("archivos", files), ("internet", network)] {
                        if !on {
                            let _ = Command::new(&self.cairn).args(["permit", name, what, "no"]).status();
                        }
                    }
                    self.modal = Some(Modal::Detail(format!("app:{name}")));
                }
            }
            Err(_) if job.cancelled => {}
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
            Event::Icon(id, Some(icon)) => {
                self.icons.insert(id, icon);
            }
            Event::Icon(_, None) => {}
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

    fn permit(&mut self, files: bool) {
        match &mut self.modal {
            Some(Modal::Review { files: f, network: n, .. }) => {
                let v = if files { f } else { n };
                *v = !*v;
            }
            Some(Modal::Detail(id)) => {
                let id = id.clone();
                let Some(row) = self.rows.iter_mut().find(|r| r.id == id) else { return };
                let Some(local) = &mut row.local else { return };
                let (what, v) = if files { ("archivos", &mut local.files) } else { ("internet", &mut local.network) };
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
            Action::Card(id) => self.modal = Some(Modal::Detail(id)),
            Action::Install(id) => {
                if let Some(row) = self.row(&id) {
                    let (program, title) = (row.program.clone(), row.title.clone());
                    self.submit(Task::Install { id, program }, title);
                }
            }
            Action::Open(id) => self.launch(&id),
            Action::Cancel => {
                if let Some(job) = &mut self.job {
                    job.cancelled = true;
                    if let Some(group) = rustix::process::Pid::from_raw(job.pid as i32) {
                        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::TERM);
                    }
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
            Action::Files => self.permit(true),
            Action::Network => self.permit(false),
            Action::ConfirmFile => {
                if let Some(Modal::Review { path, info, files, network }) = self.modal.take() {
                    self.submit(Task::File { path, files, network }, text(&info, "title"));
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
            Action::Close => self.modal = None,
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

    /// Índices de las filas que se ven con los filtros actuales.
    fn visible(&self) -> Vec<&Row> {
        let query = normalize(self.search.trim());
        let mut list: Vec<&Row> = self
            .rows
            .iter()
            .filter(|r| self.category == "all" || r.category == self.category)
            .filter(|r| !self.installed_only || r.version.is_some())
            .filter(|r| self.online || r.version.is_some())
            .filter(|r| normalize(&format!("{} {} {}", r.title, tr(&r.summary), r.program)).contains(&query))
            .collect();
        if self.by_name {
            list.sort_by_key(|r| normalize(&r.title));
        } else {
            list.sort_by_key(|r| !r.featured);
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
        // La app instalada lleva el suyo; si no, el publicado.
        let side = r.w as u32;
        let own = row.entries.iter().find_map(|e| self.catalog.iter().find(|a| a.desktop_id == *e)).and_then(|a| crate::app_icons::image(&a.id, side));
        if let Some(image) = own.filter(|_| !self.icons.contains_key(&row.id)) {
            return p.c.draw_canvas(&image, r.x as i32, r.y as i32);
        }
        let key = (row.id.clone(), side);
        if !self.scaled.contains_key(&key)
            && let Some(icon) = self.icons.get(&row.id)
        {
            self.scaled.insert(key.clone(), crate::app_icons::scale(icon, side as usize, side as usize));
        }
        if let Some(image) = self.scaled.get(&key) {
            return p.c.draw_canvas(image, r.x as i32, r.y as i32);
        }
        tile(p, r, row.hue, &row.glyph);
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
        link(110., "Download", tr("Mis apps"), Action::Installed(true), self.installed_only);
        let icons = ["Globe", "Briefcase", "PenTool", "Film", "Code", "Settings", "Gamepad2"];
        for (i, ((id, label), glyph)) in CATEGORIES.into_iter().skip(1).zip(icons).enumerate() {
            link(186. + i as f32 * 39., glyph, tr(label), Action::Category(id), self.category == id);
        }
        link(height - 51., "Package", tr("Instalar archivo…"), Action::PickFile, false);
        p.text(x + 22., 174., tr("Categorías"), 12., 600., k.muted);
    }

    fn header(&mut self, p: &mut P, x: f32, w: f32) {
        let k = p.k;
        let search = Rect::new(x, 18., w, 40.);
        field(p, search, "Search", &self.search, tr("Buscar aplicaciones"), self.modal.is_none() && self.password.is_none());
        self.widgets.push((search, Action::Search));
        if !self.search.is_empty() {
            let r = Rect::new(x + w - 38., 22., 32., 32.);
            crate::icon::draw(p.c, "X", Rect::new(r.x + 8., r.y + 8., 16., 16.), 2., k.muted);
            self.widgets.push((r, Action::ClearSearch));
        }
        let title = if self.installed_only { tr("Mis apps") }
            else if self.category == "all" { tr("Explorar") }
            else { tr(CATEGORIES.iter().find(|c| c.0 == self.category).unwrap().1) };
        p.text(x, 99., title, 24., 700., k.fg);
        if self.installed_only && self.installed() > 0 && self.online {
            let busy = self.job.as_ref().is_some_and(|j| j.task == Task::Update) || self.queue.iter().any(|q| q.0 == Task::Update);
            let label = if busy { tr("Actualizando…") } else { tr("Actualizar todo") };
            let uw = p.t.measure(label, style(13.5, 600., k.fg)) + 32.;
            let r = Rect::new(x + w - uw, 72., uw, 36.);
            secondary(p, r, label, !busy && self.hover == Some(Action::UpdateAll));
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
        self.icon(p, Rect::new(r.x + r.w - 87., r.y + 19., 68., 68.), row);
        let title = ellipsis(p.t, &row.title, r.w - 119., 20., 700.);
        p.text(r.x + 18., r.y + 37., &title, 20., 700., Color::WHITE);
        let summary = ellipsis(p.t, tr(&row.summary), r.w - 119., 13., 500.);
        p.text(r.x + 18., r.y + 60., &summary, 13., 500., Color::WHITE.with_alpha(0.87));
        let label = tr("Ver detalles");
        let width = p.t.measure(label, style(12., 600., Color::WHITE)) + 28.;
        p.c.fill_rounded(Rect::new(r.x + 18., r.y + 81., width, 30.), 15., Color::WHITE.with_alpha(0.18));
        p.text(r.x + 32., r.y + 101., label, 12., 600., Color::WHITE);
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

    /// Botón de una fila: instalar, avance, abrir o instalado. Devuelve su ancho.
    fn pill(&mut self, p: &mut P, right: f32, cy: f32, row: &Row, clickable: &mut Vec<(Rect, Action)>) -> f32 {
        let k = p.k;
        let (label, action, strong) = if self.busy(&row.id) {
            let job = self.job.as_ref().and_then(Job::fraction);
            let r = Rect::new(right - 84., cy - 15., 84., 30.);
            p.c.fill_rounded(r, 15., k.track);
            if let Some(f) = job {
                p.c.fill_rounded(Rect::new(r.x, r.y, (r.w * f).max(r.h), r.h), 15., k.accent.with_alpha(0.45));
            }
            let label = job.map_or_else(|| "···".to_owned(), |f| format!("{:.0} %", f * 100.));
            p.text_c(r.x + r.w / 2., r.y + 20., &label, 12.5, 600., k.fg);
            return r.w;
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
        p.c.fill_rounded(r, 18., if self.hover.as_ref() == Some(&action) { k.card_hover } else { k.card });
        p.c.stroke_rounded(r, 18., 1., k.line);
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
            let groups: [Vec<Row>; 2] = [
                self.visible().into_iter().cloned().collect(),
                if self.installed_only || self.category != "all" { Vec::new() } else { self.found.clone() },
            ];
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
                    && self.search.is_empty() && group.len() > 2 && group[1].featured {
                    let count = columns.min(2);
                    let width = (area.w - GAP * (count - 1) as f32) / count as f32;
                    if y + 130. > 0. {
                        for (i, row) in group[..count].iter().enumerate() {
                            self.spotlight(&mut q, Rect::new(i as f32 * (width + GAP), y, width, 130.), row, &mut clickable);
                        }
                    }
                    group = &group[count..];
                    y += 130.;
                    q.text(2., y + 32., tr("Más para explorar"), 17., 700., k.fg);
                    y += 46.;
                }
                let lines = group.len().div_ceil(columns);
                for (i, row) in group.iter().enumerate() {
                    let r = Rect::new((i % columns) as f32 * (cw + GAP), y + (i / columns) as f32 * (CARD_H + GAP), cw, CARD_H);
                    if r.y + r.h > 0. && r.y < area.h {
                        self.card(&mut q, r, row, &mut clickable);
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
        let extra = if row.local.is_some() { 152. } else { 44. };
        let h = 118. + facts.len() as f32 * 32. + extra + if busy { 46. } else { 0. } + 80.;
        let r = self.sheet(p, window, w, h, Action::Close);
        let x = r.x + 24.;
        self.icon(p, Rect::new(x, r.y + 24., 72., 72.), &row);
        let title = ellipsis(p.t, &row.title, w - 144., 20., 700.);
        p.text(x + 90., r.y + 52., &title, 20., 700., k.fg);
        p.wrap(x + 90., r.y + 74., w - 138., &clip(tr(&row.summary), 110), 13., k.muted, 18.);
        let mut y = self.facts(p, x, r.y + 112., w - 48., &facts);
        if let Some(l) = row.local.clone() {
            p.text(x, y + 20., tr("Permisos"), 12.5, 600., k.muted);
            y = self.permissions(p, x, y + 28., w - 48., l.files, l.network);
        } else {
            let note = match (row.source, row.version.is_some()) {
                (Source::Nix, _) => tr("Programa libre, compilado y firmado por Nixpkgs."),
                _ => tr("Se descarga de la página de su fabricante y se abre aislada del sistema."),
            };
            p.wrap(x, y + 22., w - 48., note, 12.5, k.muted, 17.);
            y += 44.;
        }
        if busy && let Some(job) = &self.job {
            p.text(x, y + 14., job.text(), 12.5, 500., k.fg);
            if let Some((done, total)) = job.progress.filter(|p| p.1 > 0) {
                p.text_r(x + w - 48., y + 14., &trf("{} de {}", &[&fmt_bytes(done), &fmt_bytes(total)]), 12.5, 500., k.muted);
            }
            let bar = Rect::new(x, y + 24., w - 48., 6.);
            p.c.fill_rounded(bar, 3., k.track);
            if let Some(f) = job.fraction() {
                p.c.fill_rounded(Rect::new(bar.x, bar.y, (bar.w * f).max(6.), 6.), 3., k.accent);
            }
        }
        let close = (tr("Cerrar"), Action::Close);
        if busy {
            // Lo que ya se está guardando se termina; la descarga se puede dejar.
            let stop = self.job.as_ref().is_some_and(|j| j.step == "descargar");
            self.pair(p, r, close, (tr("Cancelar"), Action::Cancel), stop, false);
        } else if self.queued(id) {
            self.pair(p, r, close, (tr("En cola"), Action::Nothing), false, false);
        } else if row.version.is_none() {
            self.pair(p, r, close, (tr("Instalar"), Action::Install(row.id)), true, false);
        } else {
            let remove = (tr("Quitar…"), Action::AskRemove(row.id.clone()));
            if row.entries.is_empty() {
                self.pair(p, r, remove, close, true, false);
            } else {
                self.pair(p, r, remove, (tr("Abrir"), Action::Open(row.id)), true, false);
            }
        }
    }

    fn paint_modal(&mut self, p: &mut P, window: (f32, f32), modal: Modal) {
        let k = p.k;
        match modal {
            Modal::Detail(id) => self.paint_detail(p, window, &id),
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
                let local = row.local.is_some();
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
        self.navigation(&mut p, 0., hf);
        let width = (wf - 240.).min(1240.);
        let x = 192. + ((wf - 192. - width) / 2.).floor();
        self.header(&mut p, x, width);
        let area = Rect::new(x, 122., width, (hf - 136.).max(1.));
        self.list(&mut p, area);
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
        if self.modal.is_none() && self.password.is_none() {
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
    fn tick(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            self.event(event);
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
        if self.checked.elapsed() > Duration::from_secs(2) {
            self.checked = Instant::now();
            let online = online();
            if online != self.online {
                self.online = online;
                self.dirty = true;
                // Los iconos que faltaban se piden al volver la red.
                if online && self.icons.is_empty() {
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
            let mut fonts = crate::text::FontText::new().unwrap();
            let canvas = s.paint(1080, 700, &mut fonts);
            std::fs::write(path, canvas.to_ppm()).unwrap();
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
        assert_eq!(s.visible()[0].id, "discord");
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
            .chain(["Colección de Nixpkgs", "Página del fabricante"])
            .filter(|t| !map.contains(t))
            .collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
