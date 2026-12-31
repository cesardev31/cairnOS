//! Archivos: el explorador de CairnOS (`cairn-files`).
//!
//! Este módulo es el estado y el comportamiento; `draw` lo dibuja, `ops` toca
//! los archivos y `workers` hace lo lento.

pub mod bus;
mod draw;
pub mod list;
pub mod open;
pub mod ops;
pub mod trash;
pub mod workers;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub(crate) use draw::when;
use crate::app_window::{AppUi, Cursor, Key};
use crate::desktop_render::TextPainter;
use crate::i18n::{tr, trf};
use crate::paint::{Canvas, Rect};
use crate::preferences::Desktop;
use crate::text_edit::Editor;
use list::{Disk, Entry, Look, Settings, Sort, View};
use ops::{Answer, Job, Step, Task};
use trash::Trashed;
use workers::{Preview, Search, Sizes, Thumbs};

pub const APP_ID: &str = "org.cairnos.Files";
/// La papelera se recorre como una carpeta más, con esta ruta que no existe.
const TRASH: &str = "trash:";

static ARCHIVER: std::sync::LazyLock<PathBuf> = std::sync::LazyLock::new(|| {
    std::env::var_os("CAIRN_ARCHIVER").map_or_else(|| "/usr/lib/cairn/cairn-archive".into(), PathBuf::from)
});
/// Apps que se ven a la vez en «Abrir con».
const APPS_SHOWN: usize = 6;

fn is_trash(dir: &Path) -> bool {
    dir == Path::new(TRASH)
}

#[derive(Debug, Clone, Default)]
struct Tab {
    dir: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    selected: BTreeSet<PathBuf>,
    /// Con el foco del teclado, y el otro extremo al ampliar con Mayús.
    current: Option<PathBuf>,
    anchor: Option<PathBuf>,
    scroll: f32,
    query: String,
    results: Vec<Entry>,
}

/// Lo leído de una carpeta, o por qué no se pudo.
type Listing = Result<Vec<Entry>, String>;

struct Place {
    icon: &'static str,
    label: String,
    path: PathBuf,
    pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    List,
    Search,
    Path,
    Rename,
}

/// Orden que se da desde un menú, un botón o el teclado.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    Open,
    OpenWith,
    OpenTab,
    Quick,
    Cut,
    Copy,
    Paste,
    CopyPath,
    Rename,
    Duplicate,
    Compress,
    Extract,
    Wallpaper,
    Pin,
    Unpin(PathBuf),
    Trash,
    Delete,
    Restore,
    EmptyTrash,
    Info,
    NewFolder,
    FolderWithSelection,
    NewFile,
    Terminal,
    SelectAll,
    SortBy(Sort),
    Reverse,
    OnlyHere,
    Hidden,
    NewWindow,
    CloseTab(usize),
    Go(PathBuf),
    GoTab(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
struct Item {
    label: String,
    keys: &'static str,
    act: Act,
    on: bool,
    checked: bool,
}

#[derive(Debug, Clone)]
struct Menu {
    x: f32,
    y: f32,
    items: Vec<Option<Item>>,
}

#[derive(Debug, Clone, PartialEq)]
enum Hit {
    /// Recoge el clic sin hacer nada.
    Block,
    Place(PathBuf),
    Crumb(PathBuf),
    PathBar,
    Search,
    ClearSearch,
    Back,
    Forward,
    Up,
    View(View),
    More,
    New,
    Entry(PathBuf),
    Header(Sort),
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Menu(usize),
    Pause(usize),
    CancelJob(usize),
    Undo,
    EmptyTrash,
    Field,
    // Ventanas de aviso.
    Dismiss,
    Confirm,
    Answer(Answer),
    SameForAll,
    App(usize),
    Always,
    Executable,
    QuickOpen,
}

/// Qué se confirma en un aviso con dos botones.
#[derive(Debug, Clone, PartialEq)]
enum Confirm {
    Delete(Vec<PathBuf>),
    Purge(Vec<Trashed>),
    /// Cerrar con copias en marcha.
    Close,
}

enum Modal {
    Confirm(Confirm),
    Notice { title: String, lines: Vec<String> },
    OpenWith { files: Vec<PathBuf>, kind: &'static str, apps: Vec<open::App>, chosen: usize, top: usize, always: bool },
    Info { entry: Entry, owner: String, items: usize },
}

struct Quick {
    entry: Entry,
    content: Option<Preview>,
    waiting: Option<Receiver<Preview>>,
    scroll: f32,
}

struct Toast {
    text: String,
    undo: bool,
    until: Instant,
}

/// Qué empezó al pulsar el botón.
#[derive(Debug, Clone, PartialEq)]
enum Press {
    Nothing,
    Entry { at: (f32, f32), path: PathBuf, plain: bool },
    /// Rectángulo de selección, desde un punto del contenido.
    Band { from: (f32, f32), keep: BTreeSet<PathBuf> },
    Field,
}

struct Running {
    job: Job,
    /// Al terminar, selecciona lo que apareció en esta carpeta.
    show: Option<PathBuf>,
    /// Es deshacer (`false`) o rehacer (`true`).
    history: Option<bool>,
    /// Bytes por segundo, suavizados, y la última medida.
    speed: f32,
    sample: (Instant, u64),
}

pub struct Explorer {
    home: PathBuf,
    prefs: Desktop,
    prefs_stamp: Option<std::time::SystemTime>,
    conf: Settings,
    conf_path: PathBuf,
    places: Vec<Place>,
    disks: Vec<Disk>,
    space: HashMap<PathBuf, (u64, u64)>,
    mounts: String,
    trash: Vec<Trashed>,
    tabs: Vec<Tab>,
    tab: usize,
    lists: HashMap<PathBuf, Listing>,
    loading: HashMap<PathBuf, Receiver<Listing>>,
    /// Lo visible en la pestaña: filtrado y en orden.
    shown: Vec<Entry>,
    thumbs: Thumbs,
    sizes: Sizes,
    search: Search,
    search_at: Option<Instant>,
    watch: Option<Watch>,
    reload_at: Option<Instant>,
    checked: Instant,
    jobs: Vec<Running>,
    undo: Vec<Vec<Step>>,
    redo: Vec<Vec<Step>>,
    focus: Focus,
    editor: Editor,
    renaming: Option<PathBuf>,
    menu: Option<Menu>,
    modal: Option<Modal>,
    all_clashes: bool,
    quick: Option<Quick>,
    toast: Option<Toast>,
    /// Compresiones y extracciones en marcha: lo creado y los fallos.
    archives: Vec<(&'static str, Receiver<(Vec<PathBuf>, Vec<String>)>)>,
    typed: (String, Option<Instant>),
    cut: HashSet<PathBuf>,
    outgoing: Option<(Vec<PathBuf>, bool)>,
    paste_request: bool,
    /// Lo que se acaba de crear y hay que seleccionar en cuanto aparezca.
    reveal: Vec<PathBuf>,
    rename_next: bool,
    press: Press,
    band: Option<Rect>,
    drop: Option<(PathBuf, bool)>,
    dragging: Vec<PathBuf>,
    mouse: (f32, f32),
    shift: bool,
    widgets: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    /// Zona del contenido y lo que mide, según el último dibujo.
    area: Rect,
    content_h: f32,
    columns: usize,
    layout: draw::Layout,
    side_scroll: f32,
    side_h: f32,
    field_x: f32,
    field_chars: Vec<(usize, f32)>,
    folder_art: Option<Canvas>,
    file_art: HashMap<&'static str, Canvas>,
    ensure: bool,
    dirty: bool,
    finished: bool,
}

/// Avisos del kernel cuando cambia una carpeta a la vista.
struct Watch {
    fd: std::os::fd::OwnedFd,
    dirs: HashMap<PathBuf, i32>,
}

impl Watch {
    fn new() -> Option<Self> {
        use rustix::fs::inotify::{CreateFlags, init};
        Some(Self { fd: init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).ok()?, dirs: HashMap::new() })
    }

    fn follow(&mut self, dirs: &[PathBuf]) {
        use rustix::fs::inotify::{WatchFlags as W, add_watch, remove_watch};
        let fd = &self.fd;
        self.dirs.retain(|dir, id| {
            let keep = dirs.contains(dir);
            if !keep {
                // Si ya no existe, el kernel la olvidó solo.
                let _ = remove_watch(fd, *id);
            }
            keep
        });
        for dir in dirs {
            if !self.dirs.contains_key(dir)
                && let Ok(id) = add_watch(&self.fd, dir, W::CREATE | W::DELETE | W::MOVE | W::CLOSE_WRITE | W::ATTRIB | W::DELETE_SELF | W::MOVE_SELF | W::ONLYDIR)
            {
                self.dirs.insert(dir.clone(), id);
            }
        }
    }

    fn changed(&self) -> bool {
        let mut buffer = [0u8; 4096];
        let mut any = false;
        while rustix::io::read(&self.fd, &mut buffer).is_ok_and(|n| n > 0) {
            any = true;
        }
        any
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| tr("Disco de Cairn").into(), |n| n.to_string_lossy().into_owned())
}

/// Carpetas de `gtk-3.0/bookmarks`: una URI por línea y, a veces, un nombre.
fn bookmarks(text: &str) -> Vec<PathBuf> {
    text.lines().filter_map(|l| crate::thumbnails::uri_path(l.split(' ').next()?)).collect()
}

/// Bytes para una persona.
pub fn bytes(b: u64) -> String {
    match b {
        1 => tr("1 byte").into(),
        0..1000 => trf("{} bytes", &[&b]),
        _ => crate::settings::fmt_bytes(b),
    }
}

pub fn count(n: usize) -> String {
    if n == 1 { tr("1 elemento").into() } else { trf("{} elementos", &[&n]) }
}

impl Explorer {
    pub fn new(prefs: Desktop, home: PathBuf, dirs: &[PathBuf]) -> Self {
        let conf_path = Settings::path(&home);
        let mut tabs: Vec<Tab> = dirs.iter().map(|d| Tab { dir: d.clone(), ..Tab::default() }).collect();
        if tabs.is_empty() {
            tabs.push(Tab { dir: home.clone(), ..Tab::default() });
        }
        let mut conf = Settings::load(&conf_path);
        if !conf_path.exists() {
            // La primera vez se traen las carpetas fijadas en el explorador anterior.
            conf.pinned = bookmarks(&std::fs::read_to_string(home.join(".config/gtk-3.0/bookmarks")).unwrap_or_default());
            let own = crate::user_dirs::list(&home);
            conf.pinned.retain(|p| !own.iter().any(|(_, _, dir)| dir == p));
        }
        let mut e = Self {
            conf,
            conf_path,
            home,
            prefs,
            prefs_stamp: crate::preferences::stamp(),
            places: Vec::new(),
            disks: Vec::new(),
            space: HashMap::new(),
            mounts: String::new(),
            trash: Vec::new(),
            tabs,
            tab: 0,
            lists: HashMap::new(),
            loading: HashMap::new(),
            shown: Vec::new(),
            thumbs: Thumbs::new(),
            sizes: Sizes::new(),
            search: Search::default(),
            search_at: None,
            watch: Watch::new(),
            reload_at: None,
            checked: Instant::now(),
            jobs: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            focus: Focus::List,
            editor: Editor::default(),
            renaming: None,
            menu: None,
            modal: None,
            all_clashes: false,
            quick: None,
            toast: None,
            archives: Vec::new(),
            typed: (String::new(), None),
            cut: HashSet::new(),
            outgoing: None,
            paste_request: false,
            reveal: Vec::new(),
            rename_next: false,
            press: Press::Nothing,
            band: None,
            drop: None,
            dragging: Vec::new(),
            mouse: (-1., -1.),
            shift: false,
            widgets: Vec::new(),
            hover: None,
            area: Rect::new(0., 0., 1., 1.),
            content_h: 0.,
            columns: 1,
            layout: draw::Layout::default(),
            side_scroll: 0.,
            side_h: 0.,
            field_x: 0.,
            field_chars: Vec::new(),
            folder_art: None,
            file_art: HashMap::new(),
            ensure: false,
            dirty: true,
            finished: false,
        };
        e.refresh_places();
        e.load();
        e
    }

    /// Al terminar de cargar, selecciona estos (lo pide «Mostrar en la carpeta»).
    pub fn select_paths(&mut self, paths: Vec<PathBuf>) {
        self.reveal = paths;
        self.rebuild();
    }

    fn t(&self) -> &Tab {
        &self.tabs[self.tab]
    }

    fn tm(&mut self) -> &mut Tab {
        self.dirty = true;
        &mut self.tabs[self.tab]
    }

    fn dir(&self) -> &Path {
        &self.t().dir
    }

    fn in_trash(&self) -> bool {
        is_trash(self.dir())
    }

    fn look(&self) -> Look {
        let look = self.conf.look_for(self.dir());
        // Los resultados vienen de muchas carpetas: solo la lista dice de cuál.
        if self.searching() { Look { view: View::List, ..look } } else { look }
    }

    fn set_look(&mut self, look: Look) {
        let dir = self.dir().to_path_buf();
        match self.conf.special.get_mut(&dir) {
            Some(own) => *own = look,
            None => self.conf.look = look,
        }
        self.save_conf();
        self.rebuild();
        self.ensure = true;
    }

    fn save_conf(&self) {
        if let Err(e) = self.conf.save(&self.conf_path) {
            eprintln!("cairn-files: {}: {e}", self.conf_path.display());
        }
    }

    fn searching(&self) -> bool {
        !self.t().query.trim().is_empty()
    }

    fn label(&self, dir: &Path) -> String {
        if dir == self.home {
            tr("Inicio").into()
        } else if is_trash(dir) {
            tr("Papelera").into()
        } else {
            self.disks.iter().find(|d| d.path == dir).map_or_else(|| name_of(dir), |d| d.label.clone())
        }
    }

    fn refresh_places(&mut self) {
        self.places = vec![Place { icon: "Home", label: tr("Inicio").into(), path: self.home.clone(), pinned: false }];
        for (_, icon, path) in crate::user_dirs::list(&self.home) {
            self.places.push(Place { icon, label: name_of(&path), path, pinned: false });
        }
        for path in self.conf.pinned.clone() {
            if path.is_dir() && !self.places.iter().any(|p| p.path == path) {
                self.places.push(Place { icon: "Folder", label: name_of(&path), path, pinned: true });
            }
        }
        self.mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        self.disks = vec![Disk { path: "/".into(), label: tr("Disco de Cairn").into(), removable: false }];
        self.disks.extend(list::disks(&self.mounts));
        self.space = self.disks.iter().filter_map(|d| Some((d.path.clone(), list::space(&d.path)?))).collect();
        self.refresh_trash();
    }

    fn refresh_trash(&mut self) {
        let mounts: Vec<PathBuf> = self.disks.iter().map(|d| d.path.clone()).collect();
        self.trash = trash::list(&self.home, &mounts);
    }

    // ── Carpetas ─────────────────────────────────────────────────────────────

    /// Carpetas a la vista: la actual y, en columnas, las que la contienen.
    fn visible_dirs(&self) -> Vec<PathBuf> {
        let mut out = vec![self.dir().to_path_buf()];
        if self.look().view == View::Columns && !self.in_trash() {
            out.extend(self.dir().ancestors().skip(1).take(5).map(Path::to_path_buf));
            out.extend(self.peek());
        }
        out
    }

    /// En columnas, la carpeta seleccionada se asoma en la siguiente.
    fn peek(&self) -> Option<PathBuf> {
        let only = self.only()?;
        (only.is_dir && self.look().view == View::Columns && !self.in_trash()).then(|| only.path.clone())
    }

    fn read_trash(&self) -> Vec<Entry> {
        self.trash
            .iter()
            .filter_map(|t| {
                let mut e = Entry::read(t.file.clone())?;
                e.name = name_of(&t.original);
                // Su fecha aquí es la de borrado: la ficha se escribe entonces.
                e.modified = std::fs::metadata(&t.info).and_then(|m| m.modified()).ok();
                Some(e)
            })
            .collect()
    }

    /// Lee una carpeta en otro hilo; si responde enseguida, ni se nota.
    fn fetch(&mut self, dir: &Path) {
        if is_trash(dir) {
            self.refresh_trash();
            let entries = self.read_trash();
            self.lists.insert(dir.into(), Ok(entries));
            return;
        }
        let (send, found) = channel();
        let target = dir.to_path_buf();
        std::thread::spawn(move || {
            let _ = send.send(list::read(&target).map_err(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied => tr("No tienes permiso para ver esta carpeta.").into(),
                std::io::ErrorKind::NotFound => tr("Esta carpeta ya no existe.").into(),
                _ => tr("No se pudo abrir esta carpeta.").to_string(),
            }));
        });
        match found.recv_timeout(Duration::from_millis(60)) {
            Ok(listing) => {
                self.lists.insert(dir.into(), listing);
            }
            Err(_) => {
                self.loading.insert(dir.into(), found);
            }
        }
    }

    /// Relee lo que está a la vista.
    fn load(&mut self) {
        let dirs = self.visible_dirs();
        self.lists.retain(|d, _| dirs.contains(d));
        self.loading.retain(|d, _| dirs.contains(d));
        for dir in &dirs {
            self.fetch(dir);
        }
        self.follow();
        self.rebuild();
    }

    /// Lee solo las que falten: al recorrer columnas o seleccionar.
    fn load_missing(&mut self) {
        for dir in self.visible_dirs() {
            if !self.lists.contains_key(&dir) && !self.loading.contains_key(&dir) {
                self.fetch(&dir);
            }
        }
        self.follow();
    }

    fn follow(&mut self) {
        let mut dirs: Vec<PathBuf> = self.visible_dirs().into_iter().filter(|d| !is_trash(d)).collect();
        dirs.push(trash::home_trash(&self.home).join("info"));
        if let Some(w) = &mut self.watch {
            w.follow(&dirs);
        }
    }

    fn visible_name(&self, name: &str) -> bool {
        (self.conf.hidden || !name.starts_with('.')) && !name.starts_with(".cairn-copia-")
    }

    fn sorted(&self, entries: &[Entry], dir: &Path) -> Vec<Entry> {
        // En la papelera un archivo oculto también se ve: si no, no se podría recuperar.
        let mut out: Vec<Entry> = entries.iter().filter(|e| is_trash(dir) || self.visible_name(&e.name)).cloned().collect();
        list::sort(&mut out, self.conf.look_for(dir), &self.sizes.known);
        out
    }

    /// Rehace la lista visible sin perder la selección ni el sitio.
    fn rebuild(&mut self) {
        let dir = self.dir().to_path_buf();
        self.shown = if self.searching() {
            self.sorted(&self.t().results, &dir)
        } else {
            match self.lists.get(&dir) {
                Some(Ok(entries)) => self.sorted(entries, &dir),
                _ => Vec::new(),
            }
        };
        let there: HashSet<&PathBuf> = self.shown.iter().map(|e| &e.path).collect();
        let (missing, found): (Vec<_>, Vec<_>) = std::mem::take(&mut self.reveal).into_iter().partition(|p| !there.contains(p));
        let gone = |p: &PathBuf| !there.contains(p);
        let tab = &mut self.tabs[self.tab];
        if !self.loading.contains_key(&dir) {
            tab.selected.retain(|p| !gone(p));
            tab.current = tab.current.take().filter(|p| !gone(p));
            tab.anchor = tab.anchor.take().filter(|p| !gone(p));
        }
        self.reveal = missing;
        if let Some(first) = found.first().cloned() {
            tab.selected = found.into_iter().collect();
            tab.current = Some(first.clone());
            tab.anchor = Some(first);
            self.ensure = true;
            if std::mem::take(&mut self.rename_next) {
                self.start_rename();
            }
        }
        self.load_missing();
        self.dirty = true;
    }

    fn enter(&mut self, dir: PathBuf) {
        self.stop_edit();
        self.search.stop();
        self.search_at = None;
        self.sizes.restart();
        self.reveal.clear();
        let tab = &mut self.tabs[self.tab];
        tab.dir = dir;
        tab.selected.clear();
        (tab.current, tab.anchor, tab.scroll) = (None, None, 0.);
        tab.query.clear();
        tab.results.clear();
        self.load();
    }

    fn go(&mut self, dir: PathBuf) {
        if dir == self.dir() {
            if self.searching() {
                self.enter(dir);
            }
            return;
        }
        let here = self.dir().to_path_buf();
        let tab = &mut self.tabs[self.tab];
        tab.back.push(here);
        tab.forward.clear();
        self.enter(dir);
    }

    /// Va a la carpeta de `path` y lo selecciona.
    fn show(&mut self, path: PathBuf) {
        if let Some(parent) = path.parent().map(Path::to_path_buf) {
            self.go(parent);
            self.reveal = vec![path];
            self.rebuild();
        }
    }

    fn step(&mut self, forward: bool) {
        let here = self.dir().to_path_buf();
        let tab = &mut self.tabs[self.tab];
        let next = loop {
            // Las que ya no existen se saltan.
            match if forward { tab.forward.pop() } else { tab.back.pop() } {
                Some(d) if is_trash(&d) || d.is_dir() => break d,
                Some(_) => {}
                None => return,
            }
        };
        if forward { tab.back.push(here.clone()) } else { tab.forward.push(here.clone()) }
        self.enter(next);
        // Al volver, queda marcada la carpeta de la que se viene.
        self.reveal = vec![here];
        self.rebuild();
        self.reveal.clear();
    }

    fn up(&mut self) {
        let here = self.dir().to_path_buf();
        if let Some(parent) = here.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf) {
            self.go(parent);
            self.reveal = vec![here];
            self.rebuild();
            self.reveal.clear();
        }
    }

    fn open_tab(&mut self, dir: PathBuf) {
        self.stop_edit();
        self.tabs.insert(self.tab + 1, Tab { dir, ..Tab::default() });
        self.switch(self.tab + 1);
    }

    fn switch(&mut self, tab: usize) {
        self.stop_edit();
        self.search.stop();
        self.sizes.restart();
        self.tab = tab.min(self.tabs.len() - 1);
        self.load();
        if self.searching() {
            self.search_at = Some(Instant::now());
        }
    }

    fn close_tab(&mut self, tab: usize) {
        if self.tabs.len() == 1 {
            return self.close();
        }
        if tab < self.tabs.len() {
            self.tabs.remove(tab);
            let now = if tab < self.tab { self.tab - 1 } else { self.tab };
            self.switch(now);
        }
    }

    // ── Selección ────────────────────────────────────────────────────────────

    fn index(&self, path: &Path) -> Option<usize> {
        self.shown.iter().position(|e| e.path == path)
    }

    /// Lo seleccionado, en el orden en que se ve.
    fn chosen(&self) -> Vec<Entry> {
        self.shown.iter().filter(|e| self.t().selected.contains(&e.path)).cloned().collect()
    }

    fn chosen_paths(&self) -> Vec<PathBuf> {
        self.chosen().into_iter().map(|e| e.path).collect()
    }

    /// El único seleccionado.
    fn only(&self) -> Option<&Entry> {
        if self.t().selected.len() != 1 {
            return None;
        }
        self.t().selected.first().and_then(|p| self.shown.iter().find(|e| e.path == *p))
    }

    fn select_only(&mut self, path: PathBuf) {
        let tab = self.tm();
        tab.selected = BTreeSet::from([path.clone()]);
        tab.current = Some(path.clone());
        tab.anchor = Some(path);
        self.load_missing();
    }

    fn select_range(&mut self, to: PathBuf) {
        let from = self.t().anchor.as_ref().and_then(|a| self.index(a)).unwrap_or(0);
        let Some(end) = self.index(&to) else { return };
        let range: BTreeSet<PathBuf> = self.shown[from.min(end)..=from.max(end)].iter().map(|e| e.path.clone()).collect();
        let tab = self.tm();
        tab.selected = range;
        tab.current = Some(to);
    }

    fn toggle(&mut self, path: PathBuf) {
        let tab = self.tm();
        if !tab.selected.remove(&path) {
            tab.selected.insert(path.clone());
        }
        tab.current = Some(path.clone());
        tab.anchor = Some(path);
    }

    fn move_current(&mut self, step: isize) {
        if self.shown.is_empty() {
            return;
        }
        let last = self.shown.len() as isize - 1;
        let now = self.t().current.as_ref().and_then(|c| self.index(c));
        let next = now.map_or(if step < 0 { last } else { 0 }, |c| (c as isize).saturating_add(step).clamp(0, last)) as usize;
        let path = self.shown[next].path.clone();
        if self.shift { self.select_range(path) } else { self.select_only(path) }
        self.ensure = true;
        if self.quick.is_some() {
            self.quick_look();
        }
    }

    /// Escribir salta al primer nombre que empiece así.
    fn type_ahead(&mut self, text: &str) {
        let fresh = self.typed.1.is_none_or(|t| t.elapsed() > Duration::from_millis(900));
        if fresh {
            self.typed.0.clear();
        }
        self.typed.0.push_str(&crate::apps::normalize(text));
        self.typed.1 = Some(Instant::now());
        // La misma letra repetida recorre los que empiezan por ella.
        let first = self.typed.0.chars().next();
        let cycling = self.typed.0.chars().count() > 1 && self.typed.0.chars().all(|c| Some(c) == first);
        let prefix = if cycling { first.map(String::from).unwrap_or_default() } else { self.typed.0.clone() };
        let start = self.t().current.as_ref().and_then(|c| self.index(c)).map_or(0, |i| i + usize::from(cycling || fresh));
        let n = self.shown.len();
        let found = (0..n).map(|i| (start + i) % n).find(|i| crate::apps::normalize(&self.shown[*i].name).starts_with(&prefix));
        if let Some(i) = found {
            self.select_only(self.shown[i].path.clone());
            self.ensure = true;
        }
    }

    // ── Órdenes ──────────────────────────────────────────────────────────────

    fn notice(&mut self, title: impl Into<String>, lines: Vec<String>) {
        self.modal = Some(Modal::Notice { title: title.into(), lines });
        self.dirty = true;
    }

    fn toast(&mut self, text: String, undo: bool) {
        self.toast = Some(Toast { text, undo, until: Instant::now() + Duration::from_secs(if undo { 7 } else { 4 }) });
        self.dirty = true;
    }

    fn start(&mut self, task: Task, show: Option<PathBuf>, history: Option<bool>) {
        let job = Job::start(task, &self.home);
        self.jobs.push(Running { job, show, history, speed: 0., sample: (Instant::now(), 0) });
        self.dirty = true;
    }

    /// Guarda lo hecho para deshacerlo; algo nuevo borra lo que se podía rehacer.
    fn remember(&mut self, steps: Vec<Step>) {
        if !steps.is_empty() {
            self.undo.push(steps);
            self.redo.clear();
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
        }
    }

    fn undo(&mut self, redo: bool) {
        let steps = if redo { self.redo.pop() } else { self.undo.pop() };
        match steps {
            Some(steps) => {
                self.toast = None;
                self.start(Task::Undo(steps), Some(self.dir().to_path_buf()), Some(redo));
            }
            None => self.toast(tr(if redo { "No hay nada que rehacer." } else { "No hay nada que deshacer." }).into(), false),
        }
    }

    /// Lleva `files` a `to`: mueve en el mismo disco y copia entre discos, salvo
    /// que se pida otra cosa.
    fn deliver(&mut self, files: Vec<PathBuf>, to: PathBuf, moving: bool) {
        if files.is_empty() {
            return;
        }
        let show = Some(to.clone());
        if is_trash(&to) {
            self.start(Task::Trash(files), None, None);
        } else if moving {
            self.start(Task::Move { from: files, to }, show, None);
        } else {
            self.start(Task::Copy { from: files, to }, show, None);
        }
    }

    fn apps(&self) -> Vec<open::App> {
        open::installed()
    }

    fn open_files(&mut self, files: Vec<PathBuf>) {
        let mut groups: Vec<(&'static str, Vec<PathBuf>)> = Vec::new();
        for f in files {
            let kind = open::kind(&f);
            // Un comprimido se extrae al lado: nadie quiere «abrirlo».
            if crate::mime::glyph(&name_of(&f)) == "FileArchive" {
                self.archive("extract", vec![f]);
                continue;
            }
            match groups.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, list)) => list.push(f),
                None => groups.push((kind, vec![f])),
            }
        }
        if groups.is_empty() {
            return;
        }
        let apps = self.apps();
        for (kind, files) in groups {
            match open::choose(&apps, kind, crate::mime::default_app(kind).as_deref()) {
                Some(app) => {
                    if let Err(e) = open::run(app, &files) {
                        self.notice(trf("No se pudo abrir con {}", &[&app.name]), vec![e]);
                    }
                }
                // Una imagen o un texto sin app se ven aquí mismo.
                None if files.len() == 1 && self.previewable(&files[0]) => {
                    self.select_only(files[0].clone());
                    self.quick_look();
                }
                None => self.ask_app(files, kind),
            }
        }
    }

    fn previewable(&self, path: &Path) -> bool {
        self.index(path).is_some() && (crate::thumbnails::MIME_TYPES.contains(&crate::mime::of(&name_of(path))) || workers::text_lines(path).is_some())
    }

    fn ask_app(&mut self, files: Vec<PathBuf>, kind: &'static str) {
        let all = self.apps();
        let fits: Vec<open::App> = open::for_kind(&all, kind).into_iter().cloned().collect();
        // Sin candidatas se ofrecen todas: quizá alguna lo entienda.
        let apps = if fits.is_empty() { all } else { fits };
        if apps.is_empty() {
            return self.notice(tr("Ninguna app abre este archivo"), vec![tr("Busca una en la Tienda.").into()]);
        }
        let current = crate::mime::default_app(kind);
        let chosen = apps.iter().position(|a| Some(&a.desktop_id) == current.as_ref()).unwrap_or(0);
        self.modal = Some(Modal::OpenWith { files, kind, apps, top: chosen.saturating_sub(APPS_SHOWN - 1), chosen, always: false });
        self.dirty = true;
    }

    fn open_chosen(&mut self) {
        let chosen = self.chosen();
        if self.in_trash() {
            return self.act(Act::Info);
        }
        let (dirs, files): (Vec<Entry>, Vec<Entry>) = chosen.into_iter().partition(|e| e.is_dir);
        if dirs.len() == 1 && files.is_empty() {
            return self.go(dirs[0].path.clone());
        }
        for d in dirs {
            self.open_tab(d.path);
        }
        self.open_files(files.into_iter().map(|e| e.path).collect());
    }

    /// Comprime o extrae con el programa del sistema, en segundo plano.
    fn archive(&mut self, order: &'static str, args: Vec<PathBuf>) {
        let mut command = std::process::Command::new(ARCHIVER.as_path());
        command.env("CAIRN_QUIET", "1").env("CAIRN_ZIP_NAME", tr("Archivo comprimido")).arg(order).args(args).stdin(std::process::Stdio::null());
        let (send, done) = channel();
        std::thread::spawn(move || {
            let result = command.output().map(|out| {
                let lines = |b: &[u8]| String::from_utf8_lossy(b).lines().filter(|l| !l.trim().is_empty()).map(String::from).collect::<Vec<_>>();
                let mut errors = lines(&out.stderr);
                if errors.is_empty() && !out.status.success() {
                    errors.push(out.status.to_string());
                }
                (lines(&out.stdout).into_iter().map(PathBuf::from).collect(), errors)
            });
            let _ = send.send(result.unwrap_or_else(|e| (Vec::new(), vec![e.to_string()])));
        });
        self.archives.push((order, done));
        self.dirty = true;
    }

    fn finish_archives(&mut self) {
        let mut i = 0;
        while i < self.archives.len() {
            let Ok((made, errors)) = self.archives[i].1.try_recv() else {
                i += 1;
                continue;
            };
            let (order, _) = self.archives.remove(i);
            let made: Vec<PathBuf> = made.into_iter().filter(|p| p.exists()).collect();
            if !made.is_empty() {
                let text = trf(if order == "compress" { "Comprimido en «{}»" } else { "Extraído en «{}»" }, &[&name_of(&made[0])]);
                self.remember(made.iter().cloned().map(Step::Created).collect());
                if made[0].parent() == Some(self.dir()) && self.renaming.is_none() {
                    self.reveal = made;
                }
                self.load();
                self.toast(text, true);
            }
            if !errors.is_empty() {
                self.notice(tr(if order == "compress" { "No se pudo comprimir" } else { "No se pudo extraer" }), errors.into_iter().take(6).collect());
            }
            self.dirty = true;
        }
    }

    fn create(&mut self, folder: bool) {
        let dir = self.dir().to_path_buf();
        let path = ops::free_path(&dir.join(if folder { tr("Carpeta nueva") } else { tr("Archivo nuevo.txt") }));
        let made = if folder { std::fs::create_dir(&path) } else { std::fs::File::create_new(&path).map(|_| ()) };
        match made {
            Ok(()) => {
                self.remember(vec![Step::Created(path.clone())]);
                self.reveal = vec![path];
                self.rename_next = true;
                self.load();
            }
            Err(e) => self.notice(tr("No se pudo crear"), vec![ops::reason(&e)]),
        }
    }

    fn start_rename(&mut self) {
        let Some(e) = self.only().cloned() else { return };
        self.editor = Editor::new(e.name.clone());
        // Queda marcado el nombre y no la extensión.
        self.editor.anchor = Some(0);
        self.editor.cursor = if e.is_dir { e.name.len() } else { ops::split_name(&e.name).0.len() };
        self.renaming = Some(e.path);
        self.focus = Focus::Rename;
        self.ensure = true;
        self.dirty = true;
    }

    fn finish_rename(&mut self) {
        let Some(from) = self.renaming.take() else { return };
        self.focus = Focus::List;
        self.dirty = true;
        let name = self.editor.text.trim().to_string();
        if name.is_empty() || name == name_of(&from) {
            return;
        }
        if name.contains('/') || name == "." || name == ".." {
            return self.notice(tr("Ese nombre no vale"), vec![tr("Un nombre no puede llevar «/».").into()]);
        }
        let to = from.with_file_name(&name);
        // Cambiar solo mayúsculas en un USB: para el disco es el mismo archivo.
        let same = std::fs::symlink_metadata(&to).is_ok_and(|a| {
            use std::os::unix::fs::MetadataExt;
            name.to_lowercase() == name_of(&from).to_lowercase() && std::fs::symlink_metadata(&from).is_ok_and(|b| (a.dev(), a.ino()) == (b.dev(), b.ino()))
        });
        let done = if same { std::fs::rename(&from, &to) } else { ops::rename_new(&from, &to) };
        match done {
            Ok(()) => {
                self.remember(vec![Step::Moved { from, to: to.clone() }]);
                self.reveal = vec![to];
                self.load();
            }
            Err(e) => self.notice(trf("No se pudo cambiar el nombre a «{}»", &[&name]), vec![ops::reason(&e)]),
        }
    }

    fn stop_edit(&mut self) {
        self.renaming = None;
        self.rename_next = false;
        if self.focus != Focus::List {
            self.focus = Focus::List;
            self.dirty = true;
        }
    }

    fn edit_path(&mut self) {
        if self.in_trash() {
            return;
        }
        self.editor = Editor::new(self.dir().to_string_lossy());
        self.editor.select_all();
        self.focus = Focus::Path;
        self.dirty = true;
    }

    fn typed_path(&self) -> PathBuf {
        let text = self.editor.text.trim();
        match text.strip_prefix('~') {
            Some(rest) => self.home.join(rest.trim_start_matches('/')),
            None if text.starts_with('/') => text.into(),
            None => self.dir().join(text),
        }
    }

    fn finish_path(&mut self) {
        let path = self.typed_path();
        if path.is_dir() {
            self.stop_edit();
            // Sin «..» ni barras de más en la ruta que se ve.
            self.go(std::path::absolute(&path).ok().filter(|p| !p.components().any(|c| c == std::path::Component::ParentDir)).or_else(|| path.canonicalize().ok()).unwrap_or(path));
        } else if path.exists() {
            self.stop_edit();
            self.show(path);
        } else {
            self.toast(trf("No existe «{}»", &[&self.editor.text.trim()]), false);
        }
    }

    /// Tab completa la carpeta que se está escribiendo.
    fn complete_path(&mut self) {
        let path = self.typed_path();
        let (dir, start) = if self.editor.text.ends_with('/') { (path, String::new()) } else { (path.parent().unwrap_or(&path).to_path_buf(), name_of(&path)) };
        let start = crate::apps::normalize(&start);
        let names: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| crate::apps::normalize(n).starts_with(&start) && (start.starts_with('.') || !n.starts_with('.')))
            .collect();
        let Some(first) = names.first() else { return };
        // Hasta donde coinciden todas las candidatas.
        let shared: String = first.chars().enumerate().take_while(|(i, c)| names.iter().all(|n| n.chars().nth(*i) == Some(*c))).map(|(_, c)| c).collect();
        if shared.chars().count() < start.chars().count() {
            return;
        }
        let base = self.editor.text.rfind('/').map_or(0, |i| i + 1);
        let tail = if names.len() == 1 { "/" } else { "" };
        let text = format!("{}{shared}{tail}", &self.editor.text[..base]);
        self.editor = Editor::new(text.clone());
        self.editor.cursor = text.len();
        self.dirty = true;
    }

    fn start_search(&mut self) {
        self.editor = Editor::new(self.t().query.clone());
        self.editor.select_all();
        self.focus = Focus::Search;
        self.dirty = true;
    }

    fn clear_search(&mut self) {
        self.search.stop();
        self.search_at = None;
        let tab = self.tm();
        tab.query.clear();
        tab.results.clear();
        tab.scroll = 0.;
        self.stop_edit();
        self.rebuild();
    }

    /// Lo escrito en un campo cambió.
    fn edited(&mut self) {
        self.dirty = true;
        if self.focus == Focus::Search {
            let text = self.editor.text.clone();
            if text != self.t().query {
                let tab = self.tm();
                tab.query = text;
                tab.results.clear();
                tab.scroll = 0.;
                self.search.stop();
                // Se espera a que deje de escribir para no recorrer el disco por letra.
                self.search_at = Some(Instant::now() + Duration::from_millis(120));
                self.rebuild();
            }
        }
    }

    fn quick_look(&mut self) {
        let Some(entry) = self.only().cloned().or_else(|| self.chosen().first().cloned()) else { return };
        if self.quick.as_ref().is_some_and(|q| q.entry == entry) {
            return;
        }
        let (send, waiting) = channel();
        let e = entry.clone();
        std::thread::spawn(move || {
            let _ = send.send(workers::preview(&e));
        });
        self.quick = Some(Quick { entry, content: None, waiting: Some(waiting), scroll: 0. });
        self.dirty = true;
    }

    /// Papelera: fichas de lo seleccionado.
    fn trashed(&self) -> Vec<Trashed> {
        self.trash.iter().filter(|t| self.t().selected.contains(&t.file)).cloned().collect()
    }

    fn act(&mut self, act: Act) {
        self.menu = None;
        self.dirty = true;
        let chosen = self.chosen_paths();
        let writable = !self.in_trash() && !self.searching();
        match act {
            Act::Open => self.open_chosen(),
            Act::OpenWith => {
                let files: Vec<PathBuf> = self.chosen().into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
                if let Some(first) = files.first() {
                    let kind = open::kind(first);
                    self.ask_app(files, kind);
                }
            }
            Act::OpenTab => {
                for e in self.chosen().into_iter().filter(|e| e.is_dir) {
                    self.open_tab(e.path);
                }
            }
            Act::Quick => self.quick_look(),
            Act::Cut | Act::Copy if !chosen.is_empty() && !self.in_trash() => {
                let cut = act == Act::Cut;
                self.cut = if cut { chosen.iter().cloned().collect() } else { HashSet::new() };
                self.outgoing = Some((chosen, cut));
            }
            Act::Paste if writable => self.paste_request = true,
            Act::CopyPath => {
                let paths = if chosen.is_empty() { vec![self.dir().to_path_buf()] } else { chosen };
                let text = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n");
                crate::clipboard::request_set(&text);
            }
            Act::Rename if !self.in_trash() => self.start_rename(),
            Act::Duplicate if !chosen.is_empty() && writable => {
                let dir = self.dir().to_path_buf();
                self.deliver(chosen, dir, false);
            }
            Act::Compress if !chosen.is_empty() && writable => {
                let mut args = vec![self.dir().to_path_buf()];
                args.extend(chosen.iter().filter_map(|p| p.file_name()).map(PathBuf::from));
                self.archive("compress", args);
            }
            Act::Extract => self.archive("extract", chosen),
            Act::Wallpaper => {
                if let Some(path) = chosen.first()
                    && let Err(e) = crate::wallpaper::set_from_file(path.clone())
                {
                    self.notice(tr("No se pudo"), vec![e.to_string()]);
                }
            }
            Act::Pin => {
                for e in self.chosen().into_iter().filter(|e| e.is_dir) {
                    if !self.places.iter().any(|p| p.path == e.path) {
                        self.conf.pinned.push(e.path);
                    }
                }
                self.save_conf();
                self.refresh_places();
            }
            Act::Unpin(path) => {
                self.conf.pinned.retain(|p| *p != path);
                self.save_conf();
                self.refresh_places();
            }
            Act::Trash if self.in_trash() => self.act(Act::Delete),
            Act::Trash if !chosen.is_empty() => self.start(Task::Trash(chosen), None, None),
            Act::Delete if self.in_trash() && !chosen.is_empty() => self.modal = Some(Modal::Confirm(Confirm::Purge(self.trashed()))),
            Act::Delete if !chosen.is_empty() => self.modal = Some(Modal::Confirm(Confirm::Delete(chosen))),
            Act::Restore => {
                let items = self.trashed();
                if !items.is_empty() {
                    self.start(Task::Restore(items), None, None);
                }
            }
            Act::EmptyTrash if !self.trash.is_empty() => self.modal = Some(Modal::Confirm(Confirm::Purge(self.trash.clone()))),
            Act::Info => {
                let entry = self.only().cloned().or_else(|| if self.in_trash() { None } else { Entry::read(self.dir().to_path_buf()) });
                if let Some(entry) = entry {
                    if entry.is_dir {
                        self.sizes.ask(&entry.path);
                    }
                    let items = std::fs::read_dir(&entry.path).map_or(0, Iterator::count);
                    let owner = list::owner(&entry.path).unwrap_or_default();
                    self.modal = Some(Modal::Info { entry, owner, items });
                }
            }
            Act::NewFolder if writable => self.create(true),
            Act::NewFile if writable => self.create(false),
            Act::FolderWithSelection if writable && !chosen.is_empty() => {
                let path = ops::free_path(&self.dir().join(tr("Carpeta nueva")));
                match std::fs::create_dir(&path) {
                    Ok(()) => {
                        self.remember(vec![Step::Created(path.clone())]);
                        self.start(Task::Move { from: chosen, to: path.clone() }, None, None);
                        self.reveal = vec![path];
                        self.rename_next = true;
                        self.load();
                    }
                    Err(e) => self.notice(tr("No se pudo crear"), vec![ops::reason(&e)]),
                }
            }
            Act::Terminal => {
                let dir = self.only().filter(|e| e.is_dir).map_or_else(|| self.dir().to_path_buf(), |e| e.path.clone());
                if let Err(e) = crate::launch::launch_terminal(&dir) {
                    self.notice(tr("No se pudo"), vec![e]);
                }
            }
            Act::SelectAll => {
                let all = self.shown.iter().map(|e| e.path.clone()).collect();
                self.tm().selected = all;
            }
            Act::SortBy(sort) => {
                let look = self.conf.look_for(self.dir());
                // Fecha y tamaño interesan de mayor a menor; repetir le da la vuelta.
                let descending = if look.sort == sort { !look.descending } else { matches!(sort, Sort::Modified | Sort::Size) };
                self.set_look(Look { sort, descending, ..look });
            }
            Act::Reverse => {
                let look = self.conf.look_for(self.dir());
                self.set_look(Look { descending: !look.descending, ..look });
            }
            Act::OnlyHere => {
                let dir = self.dir().to_path_buf();
                if self.conf.special.remove(&dir).is_none() {
                    self.conf.special.insert(dir, self.conf.look);
                }
                self.save_conf();
                self.rebuild();
            }
            Act::Hidden => {
                self.conf.hidden = !self.conf.hidden;
                self.save_conf();
                if self.searching() {
                    self.tm().results.clear();
                    self.search_at = Some(Instant::now());
                }
                self.rebuild();
            }
            Act::NewWindow => {
                let program = std::env::current_exe().unwrap_or_else(|_| "cairn-files".into());
                if let Err(e) = crate::launch::run_args("archivos", &[program.into(), self.dir().into()]) {
                    self.notice(tr("No se pudo"), vec![e]);
                }
            }
            Act::CloseTab(i) => self.close_tab(i),
            Act::Go(dir) => self.go(dir),
            Act::GoTab(dir) => self.open_tab(dir),
            _ => {}
        }
    }

    fn confirm(&mut self) {
        self.dirty = true;
        match self.modal.take() {
            Some(Modal::Confirm(Confirm::Delete(paths))) => self.start(Task::Delete(paths), None, None),
            Some(Modal::Confirm(Confirm::Purge(items))) => self.start(Task::Purge(items), None, None),
            Some(Modal::Confirm(Confirm::Close)) => {
                for r in &self.jobs {
                    r.job.cancel();
                }
                self.finished = true;
            }
            Some(Modal::OpenWith { files, kind, apps, chosen, always, .. }) => {
                let app = &apps[chosen];
                if always {
                    let list = Settings::path(&self.home).parent().and_then(Path::parent).map(|c| c.join("mimeapps.list"));
                    if let Some(Err(e)) = list.map(|l| crate::mime::set_default(&l, kind, &app.desktop_id)) {
                        eprintln!("cairn-files: mimeapps.list: {e}");
                    }
                }
                if let Err(e) = open::run(app, &files) {
                    self.notice(trf("No se pudo abrir con {}", &[&app.name]), vec![e]);
                }
            }
            _ => {}
        }
    }

    // ── Menús ────────────────────────────────────────────────────────────────

    fn item(label: &str, keys: &'static str, act: Act) -> Option<Item> {
        Some(Item { label: tr(label).into(), keys, act, on: true, checked: false })
    }

    fn entry_menu(&self) -> Vec<Option<Item>> {
        let item = Self::item;
        let chosen = self.chosen();
        if self.in_trash() {
            return vec![item("Recuperar", "", Act::Restore), item("Vista rápida", "Espacio", Act::Quick), None, item("Eliminar para siempre", "Supr", Act::Delete)];
        }
        let one = chosen.len() == 1;
        let dirs = chosen.iter().filter(|e| e.is_dir).count();
        let glyph = |e: &Entry| crate::mime::glyph(&e.name);
        let mut m = vec![item("Abrir", "Intro", Act::Open)];
        if dirs == 0 {
            m.push(item("Abrir con…", "", Act::OpenWith));
        }
        if dirs > 0 {
            m.push(item("Abrir en pestaña nueva", "", Act::OpenTab));
        }
        if one {
            m.push(item("Vista rápida", "Espacio", Act::Quick));
            if dirs == 1 {
                m.push(item("Abrir Terminal aquí", "", Act::Terminal));
            }
        }
        m.extend([None, item("Cortar", "Ctrl+X", Act::Cut), item("Copiar", "Ctrl+C", Act::Copy), item("Copiar ruta", "", Act::CopyPath)]);
        m.push(None);
        if one {
            m.push(item("Cambiar nombre", "F2", Act::Rename));
        }
        if !self.searching() {
            m.push(item("Duplicar", "Ctrl+D", Act::Duplicate));
            if !one {
                m.push(item("Carpeta nueva con la selección", "", Act::FolderWithSelection));
            }
            m.push(item("Comprimir en ZIP", "", Act::Compress));
        }
        if chosen.iter().all(|e| !e.is_dir && glyph(e) == "FileArchive") {
            m.push(item("Extraer aquí", "", Act::Extract));
        }
        if one && crate::thumbnails::MIME_TYPES.contains(&chosen[0].kind()) {
            m.push(item("Usar como fondo de pantalla", "", Act::Wallpaper));
        }
        if dirs == chosen.len() && !chosen.iter().all(|e| self.places.iter().any(|p| p.path == e.path)) {
            m.push(item("Fijar en la barra lateral", "", Act::Pin));
        }
        m.extend([None, item("Mover a la papelera", "Supr", Act::Trash)]);
        if one {
            m.push(item("Información", "Ctrl+I", Act::Info));
        }
        m
    }

    fn folder_menu(&self) -> Vec<Option<Item>> {
        let item = Self::item;
        if self.in_trash() {
            let mut empty = item("Vaciar la papelera", "", Act::EmptyTrash);
            if let Some(i) = &mut empty {
                i.on = !self.trash.is_empty();
            }
            return vec![empty];
        }
        let mut m = Vec::new();
        if !self.searching() {
            m.extend([
                item("Carpeta nueva", "Ctrl+Mayús+N", Act::NewFolder),
                item("Archivo nuevo", "", Act::NewFile),
                item("Pegar", "Ctrl+V", Act::Paste),
                None,
            ]);
        }
        m.extend([item("Seleccionar todo", "Ctrl+A", Act::SelectAll), item("Abrir Terminal aquí", "", Act::Terminal), None]);
        m.extend(self.view_menu());
        m.extend([None, item("Información", "Ctrl+I", Act::Info)]);
        m
    }

    fn view_menu(&self) -> Vec<Option<Item>> {
        let look = self.look();
        let check = |label: &str, keys: &'static str, act: Act, checked: bool| Some(Item { label: tr(label).into(), keys, act, on: true, checked });
        vec![
            check("Ordenar por nombre", "", Act::SortBy(Sort::Name), look.sort == Sort::Name),
            check("Ordenar por fecha", "", Act::SortBy(Sort::Modified), look.sort == Sort::Modified),
            check("Ordenar por tamaño", "", Act::SortBy(Sort::Size), look.sort == Sort::Size),
            check("Ordenar por tipo", "", Act::SortBy(Sort::Kind), look.sort == Sort::Kind),
            check("Orden inverso", "", Act::Reverse, look.descending),
            None,
            check("Vista propia para esta carpeta", "", Act::OnlyHere, self.conf.special.contains_key(self.dir())),
            check("Mostrar archivos ocultos", "Ctrl+H", Act::Hidden, self.conf.hidden),
        ]
    }

    fn open_menu(&mut self, x: f32, y: f32, items: Vec<Option<Item>>) {
        self.menu = Some(Menu { x, y, items });
        self.dirty = true;
    }

    // ── Ratón ────────────────────────────────────────────────────────────────

    fn hit(&self, x: f32, y: f32) -> Option<&Hit> {
        self.widgets.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a)
    }

    fn entry_at(&self, path: &Path) -> Option<Entry> {
        self.shown.iter().find(|e| e.path == path).cloned().or_else(|| {
            // En columnas también están las de las carpetas de al lado.
            self.lists.values().filter_map(|l| l.as_ref().ok()).flatten().find(|e| e.path == path).cloned()
        })
    }

    /// Clic en una columna que no es la actual: esa pasa a serlo.
    fn focus_column(&mut self, path: &Path) {
        if self.index(path).is_none()
            && let Some(parent) = path.parent().map(Path::to_path_buf)
        {
            let selected = path.to_path_buf();
            self.go(parent);
            self.select_only(selected);
        }
    }

    fn click(&mut self, hit: Hit, x: f32, y: f32, double: bool, ctrl: bool) {
        self.dirty = true;
        if self.focus == Focus::Rename && hit != Hit::Field {
            self.finish_rename();
            if self.modal.is_some() {
                return;
            }
        } else if self.focus == Focus::Path && hit != Hit::Field {
            self.stop_edit();
        }
        match hit {
            Hit::Block => {}
            Hit::Place(p) | Hit::Crumb(p) => {
                if ctrl { self.open_tab(p) } else { self.go(p) }
            }
            Hit::PathBar => self.edit_path(),
            Hit::Search => self.start_search(),
            Hit::ClearSearch => self.clear_search(),
            Hit::Back => self.step(false),
            Hit::Forward => self.step(true),
            Hit::Up => self.up(),
            Hit::View(view) => {
                let look = self.conf.look_for(self.dir());
                self.set_look(Look { view, ..look });
                self.load();
            }
            Hit::More => {
                let items = self.view_menu();
                self.open_menu(x, y + 14., items);
            }
            Hit::New => {
                let item = Self::item;
                let items = vec![
                    item("Carpeta nueva", "Ctrl+Mayús+N", Act::NewFolder),
                    item("Archivo nuevo", "", Act::NewFile),
                    None,
                    item("Pestaña nueva", "Ctrl+T", Act::GoTab(self.dir().into())),
                    item("Ventana nueva", "Ctrl+N", Act::NewWindow),
                ];
                self.open_menu(x, y + 14., items);
            }
            Hit::Entry(path) => {
                self.stop_edit();
                self.focus_column(&path);
                if double {
                    self.select_only(path);
                    return self.open_chosen();
                }
                let already = self.t().selected.contains(&path);
                if ctrl {
                    self.toggle(path.clone());
                } else if self.shift {
                    self.select_range(path.clone());
                } else if !already {
                    self.select_only(path.clone());
                }
                self.press = Press::Entry { at: (x, y), path, plain: already && !ctrl && !self.shift };
            }
            Hit::Header(sort) => self.act(Act::SortBy(sort)),
            Hit::Tab(i) => {
                if i != self.tab {
                    self.switch(i);
                }
            }
            Hit::CloseTab(i) => self.close_tab(i),
            Hit::NewTab => self.open_tab(self.dir().to_path_buf()),
            Hit::Menu(_) => {}
            Hit::Pause(i) => {
                if let Some(r) = self.jobs.get(i) {
                    r.job.toggle_pause();
                }
            }
            Hit::CancelJob(i) => {
                if let Some(r) = self.jobs.get(i) {
                    r.job.cancel();
                }
            }
            Hit::Undo => self.undo(false),
            Hit::EmptyTrash => self.act(Act::EmptyTrash),
            Hit::Field => {
                let pos = self.field_at(x);
                if double {
                    self.editor.select_word(pos);
                } else {
                    self.editor.move_to(pos, self.shift);
                }
                self.press = Press::Field;
            }
            Hit::Dismiss => self.dismiss(),
            Hit::Confirm => self.confirm(),
            Hit::Answer(answer) => {
                let all = std::mem::take(&mut self.all_clashes);
                if let Some(r) = self.jobs.iter().find(|r| r.job.progress().clash.is_some()) {
                    r.job.answer(answer, all);
                }
            }
            Hit::SameForAll => self.all_clashes = !self.all_clashes,
            Hit::App(i) => {
                if let Some(Modal::OpenWith { chosen, .. }) = &mut self.modal {
                    *chosen = i;
                    if double {
                        self.confirm();
                    }
                }
            }
            Hit::Always => {
                if let Some(Modal::OpenWith { always, .. }) = &mut self.modal {
                    *always = !*always;
                }
            }
            Hit::Executable => self.toggle_executable(),
            Hit::QuickOpen => {
                self.quick = None;
                self.open_chosen();
            }
        }
    }

    fn toggle_executable(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let Some(Modal::Info { entry, .. }) = &mut self.modal else { return };
        // Quien puede leerlo, puede ejecutarlo: como `chmod +x`.
        let mode = if entry.mode & 0o111 == 0 { entry.mode | (entry.mode & 0o444) >> 2 } else { entry.mode & !0o111 };
        match std::fs::set_permissions(&entry.path, std::fs::Permissions::from_mode(mode & 0o7777)) {
            Ok(()) => entry.mode = mode,
            Err(e) => self.notice(tr("No se pudo"), vec![ops::reason(&e)]),
        }
    }

    fn dismiss(&mut self) {
        self.dirty = true;
        if self.modal.take().is_none() {
            self.quick = None;
        }
    }

    /// Letra del campo activo más cercana a `x`.
    fn field_at(&self, x: f32) -> usize {
        self.field_chars.iter().min_by(|a, b| (a.1 + self.field_x - x).abs().total_cmp(&(b.1 + self.field_x - x).abs())).map_or(0, |c| c.0)
    }

    /// A dónde irían unos archivos soltados en este punto, y si se moverían.
    fn drop_target(&self, x: f32, y: f32, ctrl: bool) -> Option<(PathBuf, bool)> {
        let dir = match self.hit(x, y) {
            Some(Hit::Entry(p)) if self.entry_at(p).is_some_and(|e| e.is_dir) && !self.in_trash() => p.clone(),
            Some(Hit::Place(p) | Hit::Crumb(p)) => p.clone(),
            Some(Hit::Tab(i)) => self.tabs[*i].dir.clone(),
            _ if self.area.contains(x, y) && !self.searching() => self.dir().to_path_buf(),
            _ => return None,
        };
        let dragged = &self.dragging;
        if is_trash(&dir) {
            return (!self.in_trash()).then_some((dir, true));
        }
        // Sobre sí misma o donde ya está, soltar no hace nada.
        if dragged.contains(&dir) || !ctrl && !dragged.is_empty() && dragged.iter().all(|f| f.parent() == Some(&dir)) {
            return None;
        }
        let dev = |p: &Path| {
            use std::os::unix::fs::MetadataExt;
            std::fs::symlink_metadata(p).map_or(0, |m| m.dev())
        };
        let same_disk = dragged.first().is_some_and(|f| dev(f) == dev(&dir));
        Some((dir, !ctrl && same_disk))
    }

    // ── Fondo ────────────────────────────────────────────────────────────────

    fn finish_jobs(&mut self) {
        let mut i = 0;
        while i < self.jobs.len() {
            let p = self.jobs[i].job.progress();
            if !p.done {
                let r = &mut self.jobs[i];
                let took = r.sample.0.elapsed();
                if p.paused {
                    r.sample = (Instant::now(), p.bytes);
                } else if took > Duration::from_millis(500) {
                    let now = p.bytes.saturating_sub(r.sample.1) as f32 / took.as_secs_f32();
                    r.speed = if r.speed == 0. { now } else { r.speed * 0.7 + now * 0.3 };
                    r.sample = (Instant::now(), p.bytes);
                }
                i += 1;
                continue;
            }
            let r = self.jobs.remove(i);
            self.dirty = true;
            self.sizes.restart();
            // Lo que apareció aquí queda seleccionado.
            if r.show.as_deref() == Some(self.dir()) && self.renaming.is_none() {
                let new: Vec<PathBuf> = p.steps.iter().filter_map(|s| match s {
                    Step::Created(to) | Step::Moved { to, .. } if to.parent() == Some(self.dir()) => Some(to.clone()),
                    _ => None,
                }).collect();
                if !new.is_empty() {
                    self.reveal = new;
                }
            }
            let trashed = p.steps.iter().filter(|s| matches!(s, Step::Trashed(_))).count();
            let restored = p.steps.len();
            match (&r.job.task, r.history) {
                (_, Some(false)) if !p.steps.is_empty() => self.redo.push(p.steps),
                (_, Some(true)) if !p.steps.is_empty() => self.undo.push(p.steps),
                (_, Some(_)) => {}
                (task, None) => {
                    match task {
                        Task::Trash(paths) if trashed > 0 => {
                            let text = if trashed == 1 { trf("«{}» está en la papelera", &[&name_of(&paths[0])]) } else { trf("{} elementos en la papelera", &[&trashed]) };
                            self.toast(text, true);
                        }
                        Task::Restore(items) if restored == 1 => self.toast(trf("«{}» volvió a su sitio", &[&name_of(&items[0].original)]), false),
                        Task::Restore(_) if restored > 1 => self.toast(trf("{} elementos volvieron a su sitio", &[&restored]), false),
                        _ => {}
                    }
                    self.remember(p.steps);
                }
            }
            if !p.errors.is_empty() {
                let mut lines: Vec<String> = p.errors.iter().take(6).map(|(path, why)| format!("{}: {why}", name_of(path))).collect();
                if p.errors.len() > 6 {
                    lines.push(trf("…y {} más", &[&(p.errors.len() - 6)]));
                }
                let title = if p.errors.len() == 1 { tr("Un elemento no se pudo completar").into() } else { trf("{} elementos no se pudieron completar", &[&p.errors.len()]) };
                self.notice(title, lines);
            }
            self.refresh_places();
            self.load();
        }
    }

    fn poll(&mut self) {
        let mut arrived = false;
        let dirs: Vec<PathBuf> = self.loading.keys().cloned().collect();
        for dir in dirs {
            if let Ok(listing) = self.loading[&dir].try_recv() {
                self.loading.remove(&dir);
                self.lists.insert(dir, listing);
                arrived = true;
            }
        }
        if arrived {
            self.rebuild();
        }
        self.dirty |= self.thumbs.poll();
        if self.sizes.poll() {
            if self.look().sort == Sort::Size { self.rebuild() } else { self.dirty = true }
        }
        if self.search_at.is_some_and(|at| Instant::now() >= at) {
            self.search_at = None;
            let (dir, query) = (self.dir().to_path_buf(), self.t().query.clone());
            self.dirty = true;
            if self.in_trash() {
                let q = crate::apps::normalize(query.trim());
                self.tm().results = Vec::new();
                let found = self.read_trash().into_iter().filter(|e| crate::apps::normalize(&e.name).contains(&q)).collect();
                self.tm().results = found;
                self.rebuild();
            } else {
                self.search.start(dir, &query, self.conf.hidden);
            }
        }
        let was = self.search.running;
        let found = self.search.poll();
        if !found.is_empty() {
            self.tm().results.extend(found);
            self.rebuild();
        }
        self.dirty |= was != self.search.running;
        if let Some(q) = &mut self.quick
            && let Some(content) = q.waiting.as_ref().and_then(|w| w.try_recv().ok())
        {
            (q.content, q.waiting) = (Some(content), None);
            self.dirty = true;
        }
        if self.watch.as_ref().is_some_and(Watch::changed) {
            // Muchos cambios seguidos (una descarga, una compilación) son una relectura.
            self.reload_at.get_or_insert(Instant::now() + Duration::from_millis(250));
        }
        if self.reload_at.is_some_and(|at| Instant::now() >= at) {
            self.reload_at = None;
            let dir = self.dir().to_path_buf();
            if !is_trash(&dir) && !dir.is_dir() {
                // La borraron: a la carpeta más cercana que siga existiendo.
                let near = dir.ancestors().find(|p| p.is_dir()).unwrap_or(&self.home).to_path_buf();
                self.enter(near);
            } else {
                self.sizes.forget(&dir);
                self.refresh_trash();
                self.load();
            }
        }
        if self.checked.elapsed() > Duration::from_secs(2) {
            self.checked = Instant::now();
            if std::fs::read_to_string("/proc/self/mountinfo").is_ok_and(|m| m != self.mounts) {
                self.refresh_places();
                self.dirty = true;
            }
            let stamp = crate::preferences::stamp();
            if stamp != self.prefs_stamp {
                self.prefs_stamp = stamp;
                if let Some(p) = crate::preferences::load() {
                    self.prefs = p;
                }
                self.dirty = true;
            }
        }
        if self.toast.as_ref().is_some_and(|t| Instant::now() >= t.until) {
            self.toast = None;
            self.dirty = true;
        }
        self.finish_jobs();
        self.finish_archives();
        self.dirty |= !self.jobs.is_empty();
    }

    fn list_key(&mut self, key: Key) {
        let columns = self.look().view == View::Columns && !self.in_trash();
        let row = if self.look().view == View::Grid { self.columns as isize } else { 1 };
        let page = ((self.area.h / draw::row_height(self.look().view)).floor() as isize * row).max(1);
        match key {
            Key::Enter => self.open_chosen(),
            Key::Escape if self.searching() => self.clear_search(),
            Key::Escape => {
                self.cut.clear();
                let tab = self.tm();
                tab.selected.clear();
            }
            Key::Backspace | Key::AltUp => self.up(),
            Key::AltLeft => self.step(false),
            Key::AltRight => self.step(true),
            Key::Up => self.move_current(-row),
            Key::Down => self.move_current(row),
            Key::Left if columns => self.up(),
            Key::Right if columns => {
                if let Some(dir) = self.peek() {
                    self.go(dir);
                    self.move_current(0);
                }
            }
            Key::Left => self.move_current(-1),
            Key::Right => self.move_current(1),
            Key::Home => self.move_current(isize::MIN / 2),
            Key::End => self.move_current(isize::MAX / 2),
            Key::PageUp => self.move_current(-page),
            Key::PageDown => self.move_current(page),
            Key::Delete if self.shift => self.act(Act::Delete),
            Key::Delete => self.act(Act::Trash),
            Key::F(2) => self.act(Act::Rename),
            Key::Text(t) if t == " " && !self.t().selected.is_empty() => self.act(Act::Quick),
            Key::Text(t) => self.type_ahead(&t),
            Key::Ctrl('a') => self.act(Act::SelectAll),
            Key::Ctrl('c') => self.act(Act::Copy),
            Key::Ctrl('x') => self.act(Act::Cut),
            Key::Ctrl('d') => self.act(Act::Duplicate),
            Key::Ctrl('i') => self.act(Act::Info),
            Key::Ctrl('y') => self.undo(true),
            Key::Ctrl('z') => self.undo(self.shift),
            _ => {}
        }
    }

    fn field_key(&mut self, key: Key) {
        match key {
            Key::Escape if self.focus == Focus::Search => self.clear_search(),
            Key::Escape => self.stop_edit(),
            Key::Enter => match self.focus {
                Focus::Rename => self.finish_rename(),
                Focus::Path => self.finish_path(),
                _ => {
                    // De la búsqueda, a los resultados.
                    self.focus = Focus::List;
                    self.move_current(0);
                }
            },
            Key::Tab if self.focus == Focus::Path => self.complete_path(),
            Key::Down if self.focus == Focus::Search => {
                self.focus = Focus::List;
                self.move_current(0);
            }
            Key::Backspace => self.editor.backspace(),
            Key::Delete => self.editor.delete(),
            Key::Left => self.editor.left(self.shift, false),
            Key::Right => self.editor.right(self.shift, false),
            Key::Home => self.editor.move_to(0, self.shift),
            Key::End => self.editor.move_to(self.editor.text.len(), self.shift),
            Key::Text(t) => self.editor.insert(&t),
            Key::Ctrl('a') => self.editor.select_all(),
            Key::Ctrl('c' | 'x') => {
                if let Some(text) = self.editor.selected_text() {
                    crate::clipboard::request_set(text);
                    if key == Key::Ctrl('x') {
                        self.editor.delete();
                    }
                }
            }
            Key::Ctrl('z') => {
                self.editor.undo();
            }
            _ => {}
        }
        self.edited();
    }
}

impl AppUi for Explorer {
    fn title(&self) -> String {
        self.label(self.dir())
    }
    fn app_id(&self) -> &str {
        APP_ID
    }
    fn size(&self) -> (u32, u32) {
        (1040, 660)
    }
    fn min_size(&self) -> (u32, u32) {
        (640, 420)
    }
    fn paint(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        self.draw(w, h, text)
    }

    fn pointer(&mut self, x: f32, y: f32) -> Cursor {
        self.mouse = (x, y);
        let hover = self.hit(x, y).cloned();
        let cursor = match &hover {
            Some(Hit::Search | Hit::Field) => Cursor::Text,
            Some(Hit::Block | Hit::Entry(_) | Hit::PathBar) | None => Cursor::Default,
            Some(_) => Cursor::Pointer,
        };
        if hover != self.hover {
            self.hover = hover;
            self.dirty = true;
        }
        cursor
    }

    fn press(&mut self, x: f32, y: f32, double: bool, ctrl: bool) {
        self.press = Press::Nothing;
        let hit = self.hit(x, y).cloned();
        if let Some(menu) = self.menu.take() {
            // Un clic fuera solo cierra el menú.
            self.dirty = true;
            if let Some(Hit::Menu(i)) = hit
                && let Some(Some(item)) = menu.items.get(i)
                && item.on
            {
                self.act(item.act.clone());
            }
            return;
        }
        if let Some(hit) = hit {
            return self.click(hit, x, y, double, ctrl);
        }
        if self.focus == Focus::Rename {
            self.finish_rename();
        } else if self.focus == Focus::Path {
            self.stop_edit();
        }
        if self.area.contains(x, y) {
            self.focus = Focus::List;
            let keep = if ctrl || self.shift { self.t().selected.clone() } else { BTreeSet::new() };
            let scroll = self.t().scroll;
            let tab = self.tm();
            tab.selected = keep.clone();
            self.press = Press::Band { from: (x, y + scroll), keep };
        }
    }

    fn drag(&mut self, x: f32, y: f32) -> Option<Vec<PathBuf>> {
        self.mouse = (x, y);
        match self.press.clone() {
            Press::Entry { at, .. } if (at.0 - x).hypot(at.1 - y) > 6. && !self.in_trash() => {
                self.press = Press::Nothing;
                self.dragging = self.chosen_paths();
                (!self.dragging.is_empty()).then(|| self.dragging.clone())
            }
            Press::Band { from, keep } => {
                let scroll = self.t().scroll;
                let (y0, y1) = (from.1 - scroll, y);
                let r = Rect::new(from.0.min(x), y0.min(y1), (from.0 - x).abs(), (y0 - y1).abs());
                self.band = Some(r);
                let mut selected = keep;
                selected.extend(self.entries_in(r));
                self.tm().selected = selected;
                None
            }
            Press::Field => {
                let pos = self.field_at(x);
                self.editor.move_to(pos, true);
                self.dirty = true;
                None
            }
            _ => None,
        }
    }

    fn release(&mut self) {
        self.dirty = true;
        self.band = None;
        self.dragging.clear();
        // Soltar sin arrastrar sobre algo ya seleccionado deja solo eso.
        if let Press::Entry { path, plain: true, .. } = std::mem::replace(&mut self.press, Press::Nothing) {
            self.select_only(path);
        }
    }

    fn drag_over(&mut self, x: f32, y: f32, ctrl: bool) -> bool {
        self.mouse = (x, y);
        let target = if self.modal.is_some() || self.quick.is_some() { None } else { self.drop_target(x, y, ctrl) };
        if target != self.drop {
            self.drop = target;
            self.dirty = true;
        }
        self.drop.is_some()
    }

    fn drag_leave(&mut self) {
        self.drop = None;
        self.dirty = true;
    }

    fn drop_files(&mut self, x: f32, y: f32, files: Vec<PathBuf>, ctrl: bool) {
        // De otra ventana solo se sabe qué son al soltarlos.
        self.dragging = files.clone();
        let target = self.drop_target(x, y, ctrl);
        self.dragging.clear();
        self.press = Press::Nothing;
        if let Some((to, moving)) = target {
            self.deliver(files, to, moving);
        }
    }

    fn middle(&mut self, x: f32, y: f32) {
        match self.hit(x, y).cloned() {
            Some(Hit::Entry(p)) if self.entry_at(&p).is_some_and(|e| e.is_dir) && !self.in_trash() => self.open_tab(p),
            Some(Hit::Place(p) | Hit::Crumb(p)) => self.open_tab(p),
            Some(Hit::Tab(i) | Hit::CloseTab(i)) => self.close_tab(i),
            _ => {}
        }
    }

    fn navigate(&mut self, forward: bool) {
        if self.modal.is_none() {
            self.quick = None;
            self.step(forward);
        }
    }

    fn context(&mut self, x: f32, y: f32) {
        if self.modal.is_some() || self.quick.is_some() || self.jobs.iter().any(|r| r.job.progress().clash.is_some()) {
            return;
        }
        self.menu = None;
        self.stop_edit();
        let items = match self.hit(x, y).cloned() {
            Some(Hit::Entry(path)) => {
                self.focus_column(&path);
                if !self.t().selected.contains(&path) {
                    self.select_only(path);
                }
                self.entry_menu()
            }
            Some(Hit::Place(p)) if is_trash(&p) => {
                vec![Self::item("Abrir", "", Act::Go(p)), Self::item("Vaciar la papelera", "", Act::EmptyTrash).map(|i| Item { on: !self.trash.is_empty(), ..i })]
            }
            Some(Hit::Place(p) | Hit::Crumb(p)) => {
                let mut m = vec![Self::item("Abrir", "", Act::Go(p.clone())), Self::item("Abrir en pestaña nueva", "", Act::GoTab(p.clone()))];
                if self.places.iter().any(|x| x.pinned && x.path == p) {
                    m.extend([None, Self::item("Quitar de la barra lateral", "", Act::Unpin(p))]);
                }
                m
            }
            Some(Hit::Tab(i)) => vec![Self::item("Cerrar pestaña", "Ctrl+W", Act::CloseTab(i))],
            None if self.area.contains(x, y) => {
                self.tm().selected.clear();
                self.folder_menu()
            }
            _ => return,
        };
        self.open_menu(x, y, items);
    }

    fn scroll(&mut self, dy: f32) {
        self.dirty = true;
        if let Some(q) = &mut self.quick {
            q.scroll = (q.scroll + dy).max(0.);
        } else if let Some(Modal::OpenWith { apps, top, .. }) = &mut self.modal {
            let max = apps.len().saturating_sub(APPS_SHOWN);
            *top = if dy > 0. { (*top + 1).min(max) } else { top.saturating_sub(1) };
        } else if self.mouse.0 < draw::SIDE_W && self.menu.is_none() && self.modal.is_none() {
            self.side_scroll = (self.side_scroll + dy).max(0.);
        } else if self.modal.is_none() && self.menu.is_none() {
            let max = (self.content_h - self.area.h).max(0.);
            let tab = self.tm();
            tab.scroll = (tab.scroll + dy).clamp(0., max);
            self.hover = None;
        }
    }

    fn key(&mut self, key: Key) {
        self.dirty = true;
        self.toast = self.toast.take().filter(|t| t.undo);
        if self.menu.is_some() {
            if key == Key::Escape {
                self.menu = None;
            }
            return;
        }
        if self.modal.is_some() {
            match key {
                Key::Escape => self.dismiss(),
                // Borrar para siempre no se confirma con Intro.
                Key::Enter if matches!(self.modal, Some(Modal::OpenWith { .. })) => self.confirm(),
                Key::Enter if matches!(self.modal, Some(Modal::Notice { .. } | Modal::Info { .. })) => self.dismiss(),
                Key::Up | Key::Down => {
                    if let Some(Modal::OpenWith { chosen, apps, top, .. }) = &mut self.modal {
                        *chosen = if key == Key::Up { chosen.saturating_sub(1) } else { (*chosen + 1).min(apps.len() - 1) };
                        *top = (*top).clamp(chosen.saturating_sub(APPS_SHOWN - 1), *chosen);
                    }
                }
                _ => {}
            }
            return;
        }
        if self.jobs.iter().any(|r| r.job.progress().clash.is_some()) {
            return;
        }
        if self.quick.is_some() {
            match key {
                Key::Escape => self.quick = None,
                Key::Text(t) if t == " " => self.quick = None,
                Key::Enter => {
                    self.quick = None;
                    self.open_chosen();
                }
                Key::Up | Key::Left => self.move_current(-1),
                Key::Down | Key::Right => self.move_current(1),
                Key::PageUp => self.scroll(-self.area.h * 0.8),
                Key::PageDown => self.scroll(self.area.h * 0.8),
                _ => {}
            }
            return;
        }
        match key {
            Key::Ctrl('f') => self.start_search(),
            Key::Ctrl('l') => self.edit_path(),
            Key::Ctrl('t') => self.open_tab(self.dir().to_path_buf()),
            Key::Ctrl('w') => self.close_tab(self.tab),
            Key::Ctrl('n') => self.act(if self.shift { Act::NewFolder } else { Act::NewWindow }),
            Key::Ctrl('h') => self.act(Act::Hidden),
            Key::Ctrl(n @ '1'..='3') => {
                let view = [View::Grid, View::List, View::Columns][n as usize - '1' as usize];
                self.click(Hit::View(view), 0., 0., false, false);
            }
            Key::CtrlTab => {
                let n = self.tabs.len();
                if n > 1 {
                    self.switch(if self.shift { (self.tab + n - 1) % n } else { (self.tab + 1) % n });
                }
            }
            Key::F(5) => self.load(),
            _ if self.focus == Focus::List => self.list_key(key),
            _ => self.field_key(key),
        }
    }

    fn tick(&mut self) {
        self.poll();
        // Seleccionar o arrastrar junto a un borde desplaza la lista.
        let (x, y) = self.mouse;
        if (matches!(self.press, Press::Band { .. }) || self.drop.is_some()) && x >= self.area.x {
            let edge = 28.;
            let past = (y - (self.area.y + self.area.h - edge)).max(0.) - (self.area.y + edge - y).max(0.);
            if past != 0. && self.content_h > self.area.h {
                let max = self.content_h - self.area.h;
                let tab = self.tm();
                tab.scroll = (tab.scroll + past.clamp(-edge, edge) * 0.5).clamp(0., max);
                if matches!(self.press, Press::Band { .. }) {
                    self.drag(x, y);
                }
            }
        }
    }
    fn animating(&self) -> bool {
        matches!(self.press, Press::Band { .. }) || self.drop.is_some()
    }
    fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
    fn finished(&self) -> bool {
        self.finished
    }
    fn close(&mut self) {
        if self.jobs.is_empty() {
            self.finished = true;
        } else {
            self.modal = Some(Modal::Confirm(Confirm::Close));
            self.dirty = true;
        }
    }
    fn paste(&mut self, text: String) {
        if self.focus != Focus::List {
            let line: String = text.chars().filter(|c| !c.is_control()).collect();
            self.editor.insert(&line);
            self.edited();
        }
    }
    fn paste_files(&mut self, files: Vec<PathBuf>, cut: bool) {
        if self.focus != Focus::List || self.in_trash() || self.searching() || self.modal.is_some() {
            return;
        }
        self.cut.clear();
        let dir = self.dir().to_path_buf();
        self.deliver(files, dir, cut);
    }
    fn paste_image(&mut self, png: Vec<u8>) {
        if self.in_trash() || self.searching() || self.modal.is_some() {
            return;
        }
        let path = ops::free_path(&self.dir().join(tr("Imagen pegada.png")));
        match std::fs::write(&path, png) {
            Ok(()) => {
                self.remember(vec![Step::Created(path.clone())]);
                self.reveal = vec![path];
                self.load();
            }
            Err(e) => self.notice(tr("No se pudo crear"), vec![ops::reason(&e)]),
        }
    }
    fn wants_files(&self) -> bool {
        self.focus == Focus::List
    }
    fn take_copied_files(&mut self) -> Option<(Vec<PathBuf>, bool)> {
        self.outgoing.take()
    }
    fn shift(&mut self, held: bool) {
        self.shift = held;
    }
    fn take_paste_request(&mut self) -> bool {
        std::mem::take(&mut self.paste_request)
    }
}

/// Ruta de un argumento: `file://…`, relativa o absoluta.
pub fn argument(arg: &std::ffi::OsStr) -> PathBuf {
    let path = arg.to_str().and_then(crate::thumbnails::uri_path).unwrap_or_else(|| arg.into());
    std::path::absolute(&path).unwrap_or(path)
}

/// `cairn-files [--select] [RUTA]…`: abre carpetas, o la carpeta de un archivo con él
/// marcado. `cairn-files --open ARCHIVO` lo abre con su app sin mostrar la ventana.
pub fn run(args: Vec<std::ffi::OsString>) -> Result<(), String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("Falta HOME")?);
    let flag = args.first().and_then(|a| a.to_str()).filter(|a| ["--select", "--open"].contains(a)).unwrap_or_default().to_string();
    let paths: Vec<PathBuf> = args.iter().skip(usize::from(!flag.is_empty())).map(|a| argument(a)).collect();
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    for p in paths {
        if p.is_dir() && flag != "--select" { dirs.push(p) } else { files.push(p) }
    }
    if flag == "--open" && dirs.is_empty() && !files.is_empty() {
        let apps = open::installed();
        let kind = open::kind(&files[0]);
        if let Some(app) = open::choose(&apps, kind, crate::mime::default_app(kind).as_deref()) {
            return open::run(app, &files).map(|_| ());
        }
    }
    let parent = |f: &PathBuf| f.parent().map(Path::to_path_buf);
    for d in files.iter().filter_map(parent) {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    let prefs = crate::preferences::load().unwrap_or_default();
    crate::i18n::set(&prefs.language);
    crate::app_icons::register_catalog(&crate::apps::catalog());
    let mut ui = Explorer::new(prefs, home, &dirs);
    if !files.is_empty() {
        ui.select_paths(files.clone());
        if flag == "--open" {
            // Sin app para él: se ve aquí o se pregunta con cuál.
            ui.open_files(files);
        }
    }
    crate::app_window::run(ui).map(|_| ())
}

#[cfg(test)]
mod tests;
