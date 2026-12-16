//! Selector de archivos del sistema: abrir, elegir carpeta y guardar.
//!
//! Lo muestra `cairn-dialog` cuando una app pide un archivo por el portal. Usa
//! el diseño de la app Archivos: barra lateral, cabecera y cuadrícula o lista.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::app_window::{AppUi, Cursor, Key};
use crate::desktop_render::TextPainter;
use crate::mime;
use crate::paint::{Canvas, Color, Rect};
use crate::preferences::Desktop;
use crate::settings::{Kit, P, ellipsis, field, fmt_bytes, style};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub name: String,
    pub globs: Vec<String>,
    pub mimes: Vec<String>,
}

impl Filter {
    /// `nombre<TAB>glob:*.png<TAB>mime:image/*`
    pub fn parse(text: &str) -> Self {
        let mut parts = text.split('\t');
        let mut f = Self { name: parts.next().unwrap_or_default().into(), ..Self::default() };
        for p in parts {
            if let Some(g) = p.strip_prefix("glob:") {
                f.globs.push(g.into());
            } else if let Some(m) = p.strip_prefix("mime:") {
                f.mimes.push(m.into());
            }
        }
        f
    }

    pub fn accepts(&self, name: &str) -> bool {
        (self.globs.is_empty() && self.mimes.is_empty())
            || self.globs.iter().any(|g| mime::glob(g, name))
            || self.mimes.iter().any(|m| mime::matches(m, mime::of(name)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Open { multiple: bool, directory: bool },
    Save,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub mode: Mode,
    pub title: String,
    pub accept: String,
    pub filters: Vec<Filter>,
    pub filter: usize,
    pub folder: Option<PathBuf>,
    pub name: String,
}

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
    modified: Option<SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    List,
    Search,
    Name,
    NewFolder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    Place(PathBuf),
    Entry(usize),
    Back,
    Forward,
    Up,
    Search,
    Name,
    View(bool),
    NewFolder,
    CreateFolder,
    FilterMenu,
    Filter(usize),
    Cancel,
    Accept,
    Overwrite,
    Dismiss,
    /// Fondo de un aviso: recoge el clic sin hacer nada.
    Block,
}

struct Place {
    icon: &'static str,
    label: String,
    path: PathBuf,
}

pub struct FileDialog {
    req: Request,
    prefs: Desktop,
    home: PathBuf,
    places: Vec<Place>,
    drives: Vec<Place>,
    dir: PathBuf,
    all: Vec<Entry>,
    /// Entradas visibles con el filtro y la búsqueda.
    shown: Vec<usize>,
    error: Option<String>,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    selected: BTreeSet<PathBuf>,
    /// Entrada con el foco del teclado (índice en `shown`).
    current: Option<usize>,
    search: String,
    name: String,
    new_folder: String,
    focus: Focus,
    list: bool,
    hidden: bool,
    filter_menu: bool,
    overwrite: Option<PathBuf>,
    notice: Option<String>,
    scroll: f32,
    content_h: f32,
    view_h: f32,
    columns: usize,
    counts: HashMap<PathBuf, Option<usize>>,
    widgets: Vec<(Rect, Action)>,
    hover: Option<Action>,
    dirty: bool,
    finished: bool,
    result: Option<Vec<PathBuf>>,
    folder_art: Option<Canvas>,
    file_art: HashMap<&'static str, Canvas>,
}

const SIDE_W: f32 = 196.;
const HEAD_H: f32 = 56.;
const FOOT_H: f32 = 64.;

/// Carpetas personales de `user-dirs.dirs` (clave, icono).
const USER_DIRS: [(&str, &str); 6] = [
    ("XDG_DESKTOP_DIR", "Monitor"),
    ("XDG_DOCUMENTS_DIR", "FileText"),
    ("XDG_DOWNLOAD_DIR", "FileDown"),
    ("XDG_PICTURES_DIR", "FileImage"),
    ("XDG_MUSIC_DIR", "Music2"),
    ("XDG_VIDEOS_DIR", "Film"),
];

fn user_dirs(home: &Path) -> Vec<(&'static str, &'static str, PathBuf)> {
    let text = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    USER_DIRS
        .iter()
        .filter_map(|(key, icon)| {
            let value = text.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))?;
            let value = value.trim().trim_matches('"');
            let path = match value.strip_prefix("$HOME/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(value),
            };
            (path != home && path.is_dir()).then_some((*key, *icon, path))
        })
        .collect()
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| "Disco de Cairn".into(), |n| n.to_string_lossy().into_owned())
}

/// Unidades montadas por el usuario (`/run/media/<usuario>/*`, `/media/*`).
fn drives() -> Vec<Place> {
    let mut out = vec![Place { icon: "HardDrive", label: "Disco de Cairn".into(), path: "/".into() }];
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    for target in mounts.lines().filter_map(|l| l.split(' ').nth(1)) {
        let path = PathBuf::from(target.replace("\\040", " "));
        if path.starts_with("/run/media") || path.starts_with("/media") || path.starts_with("/mnt") {
            out.push(Place { icon: "Usb", label: file_name(&path), path });
        }
    }
    out
}

fn date(t: SystemTime) -> String {
    const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    let unix = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let t = crate::clock::at(unix);
    format!("{} {} {}", t.day, MONTHS[(t.month as usize).clamp(1, 12) - 1], t.year)
}

impl FileDialog {
    pub fn new(req: Request, prefs: Desktop, home: PathBuf) -> Self {
        let mut places = vec![Place { icon: "Home", label: "Inicio".into(), path: home.clone() }];
        let dirs = user_dirs(&home);
        places.extend(dirs.iter().map(|(_, icon, path)| Place { icon, label: file_name(path), path: path.clone() }));
        // Sin carpeta sugerida: Descargas al guardar, Inicio al abrir.
        let start = req
            .folder
            .clone()
            .filter(|d| d.is_dir())
            .or_else(|| {
                (req.mode == Mode::Save)
                    .then(|| dirs.iter().find(|d| d.0 == "XDG_DOWNLOAD_DIR").map(|d| d.2.clone()))
                    .flatten()
            })
            .unwrap_or_else(|| home.clone());
        let name = req.name.clone();
        let focus = if req.mode == Mode::Save { Focus::Name } else { Focus::List };
        let mut d = Self {
            req,
            prefs,
            home,
            places,
            drives: drives(),
            dir: start,
            all: Vec::new(),
            shown: Vec::new(),
            error: None,
            back: Vec::new(),
            forward: Vec::new(),
            selected: BTreeSet::new(),
            current: None,
            search: String::new(),
            name,
            new_folder: String::new(),
            focus,
            list: false,
            hidden: false,
            filter_menu: false,
            overwrite: None,
            notice: None,
            scroll: 0.,
            content_h: 0.,
            view_h: 1.,
            columns: 1,
            counts: HashMap::new(),
            widgets: Vec::new(),
            hover: None,
            dirty: true,
            finished: false,
            result: None,
            folder_art: None,
            file_art: HashMap::new(),
        };
        d.req.filter = d.req.filter.min(d.req.filters.len().saturating_sub(1));
        d.load();
        d
    }

    /// Rutas elegidas, o `None` si se canceló, y el filtro activo.
    pub fn result(&self) -> (Option<&[PathBuf]>, usize) {
        (self.result.as_deref(), self.req.filter)
    }

    pub fn show_list(&mut self) {
        self.list = true;
    }

    fn directory(&self) -> bool {
        matches!(self.req.mode, Mode::Open { directory: true, .. })
    }

    fn multiple(&self) -> bool {
        matches!(self.req.mode, Mode::Open { multiple: true, .. })
    }

    fn can_create(&self) -> bool {
        self.req.mode == Mode::Save || self.directory()
    }

    fn load(&mut self) {
        self.all.clear();
        self.error = None;
        match std::fs::read_dir(&self.dir) {
            Ok(items) => {
                for item in items.flatten() {
                    // Sigue los enlaces; uno roto se muestra como archivo vacío.
                    let meta = std::fs::metadata(item.path()).ok();
                    self.all.push(Entry {
                        name: item.file_name().to_string_lossy().into_owned(),
                        path: item.path(),
                        is_dir: meta.as_ref().is_some_and(std::fs::Metadata::is_dir),
                        size: meta.as_ref().map_or(0, std::fs::Metadata::len),
                        modified: meta.and_then(|m| m.modified().ok()),
                    });
                }
                self.all.sort_by_cached_key(|e| (!e.is_dir, mime::natural_key(&e.name)));
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                self.error = Some("No tienes permiso para ver esta carpeta.".into());
            }
            Err(_) => self.error = Some("No se pudo abrir esta carpeta.".into()),
        }
        self.filter();
    }

    fn filter(&mut self) {
        let query = crate::apps::normalize(self.search.trim());
        let filter = self.req.filters.get(self.req.filter);
        let directory = self.directory();
        self.shown = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, e)| self.hidden || !e.name.starts_with('.'))
            .filter(|(_, e)| e.is_dir || (!directory && filter.is_none_or(|f| f.accepts(&e.name))))
            .filter(|(_, e)| query.is_empty() || crate::apps::normalize(&e.name).contains(&query))
            .map(|(i, _)| i)
            .collect();
        self.current = None;
        self.scroll = 0.;
        self.dirty = true;
    }

    fn enter(&mut self, dir: PathBuf) {
        self.selected.clear();
        self.search.clear();
        if self.focus == Focus::Search {
            self.focus = Focus::List;
        }
        self.dir = dir;
        self.load();
    }

    fn go(&mut self, dir: PathBuf) {
        if dir != self.dir {
            self.back.push(self.dir.clone());
            self.forward.clear();
            self.enter(dir);
        }
    }

    fn step(&mut self, forward: bool) {
        let target = if forward { self.forward.pop() } else { self.back.pop() };
        if let Some(dir) = target {
            let here = self.dir.clone();
            if forward { self.back.push(here) } else { self.forward.push(here) }
            self.enter(dir);
        }
    }

    fn entry(&self, shown: usize) -> Option<&Entry> {
        self.shown.get(shown).map(|i| &self.all[*i])
    }

    /// Rutas que se devolverían ahora mismo.
    fn chosen(&self) -> Vec<PathBuf> {
        match self.req.mode {
            Mode::Save => {
                let name = self.name.trim();
                if name.is_empty() || name.contains('/') || name == "." || name == ".." {
                    Vec::new()
                } else {
                    vec![self.dir.join(name)]
                }
            }
            Mode::Open { directory: true, .. } => {
                if self.error.is_some() {
                    Vec::new()
                } else if self.selected.is_empty() {
                    vec![self.dir.clone()]
                } else {
                    self.selected.iter().cloned().collect()
                }
            }
            Mode::Open { .. } => self
                .all
                .iter()
                .filter(|e| !e.is_dir && self.selected.contains(&e.path))
                .map(|e| e.path.clone())
                .collect(),
        }
    }

    /// Única carpeta seleccionada, si al abrir hay que entrar en ella.
    fn selected_dir(&self) -> Option<PathBuf> {
        (!self.directory() && self.selected.len() == 1)
            .then(|| self.all.iter().find(|e| e.is_dir && self.selected.contains(&e.path)))
            .flatten()
            .map(|e| e.path.clone())
    }

    fn accept(&mut self) {
        if let Some(dir) = self.selected_dir() {
            return self.go(dir);
        }
        let chosen = self.chosen();
        let Some(first) = chosen.first() else { return };
        if self.req.mode == Mode::Save {
            if first.is_dir() {
                let dir = first.clone();
                return self.go(dir);
            }
            if rustix::fs::access(&self.dir, rustix::fs::Access::WRITE_OK).is_err() {
                self.notice = Some(format!("No puedes guardar en «{}». Elige otra carpeta.", self.label(&self.dir)));
                return;
            }
            if first.symlink_metadata().is_ok() {
                self.overwrite = Some(first.clone());
                return;
            }
        }
        self.finish(Some(chosen));
    }

    fn finish(&mut self, result: Option<Vec<PathBuf>>) {
        self.result = result;
        self.finished = true;
    }

    fn create_folder(&mut self) {
        let name = self.new_folder.trim().to_string();
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            return;
        }
        let path = self.dir.join(&name);
        match std::fs::create_dir(&path) {
            Ok(()) => {
                self.new_folder.clear();
                self.focus = if self.req.mode == Mode::Save { Focus::Name } else { Focus::List };
                self.go(path);
            }
            Err(e) => {
                self.focus = Focus::List;
                self.notice = Some(match e.kind() {
                    std::io::ErrorKind::AlreadyExists => format!("Ya hay algo llamado «{name}» aquí."),
                    std::io::ErrorKind::PermissionDenied => "No puedes crear carpetas aquí.".into(),
                    _ => "No se pudo crear la carpeta.".into(),
                });
            }
        }
    }

    fn select(&mut self, shown: usize, toggle: bool) {
        let Some(e) = self.entry(shown).cloned() else { return };
        self.current = Some(shown);
        self.focus = if self.req.mode == Mode::Save && !e.is_dir { Focus::Name } else { Focus::List };
        if toggle && self.multiple() {
            if !self.selected.remove(&e.path) {
                self.selected.insert(e.path);
            }
        } else {
            self.selected = BTreeSet::from([e.path]);
            if self.req.mode == Mode::Save && !e.is_dir {
                self.name = e.name;
            }
        }
    }

    fn activate(&mut self, a: Action, double: bool, ctrl: bool) {
        self.dirty = true;
        if a != Action::FilterMenu && !matches!(a, Action::Filter(_)) {
            self.filter_menu = false;
        }
        match a {
            Action::Place(p) => self.go(p),
            Action::Entry(i) => {
                if double {
                    let Some(e) = self.entry(i).cloned() else { return };
                    if e.is_dir {
                        self.go(e.path);
                    } else {
                        self.select(i, false);
                        self.accept();
                    }
                } else {
                    self.select(i, ctrl);
                }
            }
            Action::Back => self.step(false),
            Action::Forward => self.step(true),
            Action::Up => {
                if let Some(p) = self.dir.parent().map(Path::to_path_buf) {
                    self.go(p);
                }
            }
            Action::Search => self.focus = Focus::Search,
            Action::Name => self.focus = Focus::Name,
            Action::View(list) => {
                self.list = list;
                self.scroll = 0.;
            }
            Action::NewFolder => {
                self.new_folder.clear();
                self.focus = Focus::NewFolder;
            }
            Action::CreateFolder => self.create_folder(),
            Action::FilterMenu => self.filter_menu = !self.filter_menu,
            Action::Filter(i) => {
                self.req.filter = i;
                self.filter_menu = false;
                self.selected.clear();
                self.filter();
            }
            Action::Cancel => self.finish(None),
            Action::Accept => self.accept(),
            Action::Overwrite => {
                let path = self.overwrite.take();
                self.finish(path.map(|p| vec![p]));
            }
            Action::Dismiss => self.dismiss(),
            Action::Block => {}
        }
    }

    fn dismiss(&mut self) {
        self.overwrite = None;
        self.notice = None;
        if self.focus == Focus::NewFolder {
            self.focus = if self.req.mode == Mode::Save { Focus::Name } else { Focus::List };
        }
    }

    fn modal(&self) -> bool {
        self.overwrite.is_some() || self.notice.is_some() || self.focus == Focus::NewFolder
    }

    fn move_current(&mut self, step: isize) {
        if self.shown.is_empty() {
            return;
        }
        let last = self.shown.len() as isize - 1;
        let next = self.current.map_or(0, |c| (c as isize + step).clamp(0, last)) as usize;
        self.select(next, false);
        self.focus = Focus::List;
        // Mantiene a la vista la entrada elegida.
        let (row_h, row) = if self.list { (36., next) } else { (CELL_H, next / self.columns.max(1)) };
        let top = row as f32 * row_h;
        self.scroll = self.scroll.min(top).max(top + row_h + 24. - self.view_h).max(0.);
    }

    fn text_field(&mut self) -> Option<&mut String> {
        match self.focus {
            Focus::List => None,
            Focus::Search => Some(&mut self.search),
            Focus::Name => Some(&mut self.name),
            Focus::NewFolder => Some(&mut self.new_folder),
        }
    }

    fn label(&self, dir: &Path) -> String {
        if dir == self.home { "Inicio".into() } else { file_name(dir) }
    }

    fn count(&mut self, dir: &Path) -> Option<usize> {
        *self.counts.entry(dir.to_path_buf()).or_insert_with(|| {
            std::fs::read_dir(dir)
                .ok()
                .map(|d| d.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).count())
        })
    }

    fn detail(&mut self, e: &Entry) -> String {
        if !e.is_dir {
            return fmt_bytes(e.size);
        }
        match self.count(&e.path) {
            Some(1) => "1 elemento".into(),
            Some(n) => format!("{n} elementos"),
            None => "Sin acceso".into(),
        }
    }

    fn art(&mut self, e: &Entry) -> &Canvas {
        const S: usize = 96;
        if e.is_dir {
            self.folder_art.get_or_insert_with(|| {
                let mut c = Canvas::new(S, S);
                crate::icon_theme::folder(&mut c, S as f32, None);
                c
            })
        } else {
            let glyph = mime::glyph(&e.name);
            self.file_art.entry(glyph).or_insert_with(|| {
                let mut c = Canvas::new(S, S);
                crate::icon_theme::document(&mut c, S as f32, glyph);
                c
            })
        }
    }

    fn hovered(&self, a: &Action) -> bool {
        self.hover.as_ref() == Some(a)
    }

    fn paint_side(&mut self, p: &mut P, h: f32) {
        let k = p.k;
        p.c.fill_rect(Rect::new(0., 0., SIDE_W, h), k.side);
        p.c.fill_rect(Rect::new(SIDE_W - 1., 0., 1., h), k.line);
        let mut y = 12.;
        let groups = [("Favoritos", &self.places), ("Dispositivos", &self.drives)];
        let mut rows = Vec::new();
        for (title, places) in groups {
            p.spaced(22., y + 16., &title.to_uppercase(), 11., 700., k.muted, 0.6);
            y += 26.;
            for place in places {
                let r = Rect::new(10., y, SIDE_W - 20., 32.);
                let action = Action::Place(place.path.clone());
                let on = self.dir == place.path;
                if on {
                    p.c.fill_rounded(r, 9., k.accent_soft);
                } else if self.hovered(&action) {
                    p.c.fill_rounded(r, 9., k.card);
                }
                let color = if on { k.accent_text } else { k.fg };
                crate::icon::draw(p.c, place.icon, Rect::new(r.x + 10., r.y + 8., 16., 16.), 2., color);
                let label = ellipsis(p.t, &place.label, r.w - 46., 13.5, 500.);
                p.text(r.x + 36., r.y + 21., &label, 13.5, if on { 600. } else { 500. }, color);
                rows.push((r, action));
                y += 32.;
            }
            y += 10.;
        }
        self.widgets.extend(rows);
    }

    fn icon_button(&mut self, p: &mut P, r: Rect, icon: &str, action: Action, enabled: bool) {
        let k = p.k;
        if enabled && self.hovered(&action) {
            p.c.fill_rounded(r, 9., k.card_hover);
        }
        let color = if enabled { k.fg } else { k.muted.with_alpha(0.45) };
        crate::icon::draw(p.c, icon, Rect::new(r.x + (r.w - 17.) / 2., r.y + (r.h - 17.) / 2., 17., 17.), 2., color);
        if enabled {
            self.widgets.push((r, action));
        }
    }

    fn paint_head(&mut self, p: &mut P, w: f32) {
        let k = p.k;
        p.c.fill_rect(Rect::new(SIDE_W, HEAD_H - 1., w - SIDE_W, 1.), k.line);
        let y = 12.;
        let x = SIDE_W + 10.;
        self.icon_button(p, Rect::new(x, y, 32., 32.), "ChevronLeft", Action::Back, !self.back.is_empty());
        self.icon_button(p, Rect::new(x + 32., y, 32., 32.), "ChevronRight", Action::Forward, !self.forward.is_empty());
        self.icon_button(p, Rect::new(x + 64., y, 32., 32.), "ArrowUp", Action::Up, self.dir.parent().is_some());
        let mut right = w - 14.;
        if self.can_create() {
            let r = Rect::new(right - 94., y, 94., 32.);
            primary(p, r, "Nuevo", Some("Plus"), true, self.hovered(&Action::NewFolder));
            self.widgets.push((r, Action::NewFolder));
            right -= 104.;
        }
        let seg = Rect::new(right - 72., y, 72., 32.);
        p.c.fill_rounded(seg, 10., k.track);
        for (i, (icon, list)) in [("LayoutGrid", false), ("List", true)].into_iter().enumerate() {
            let r = Rect::new(seg.x + 3. + 33. * i as f32, seg.y + 3., 33., 26.);
            let on = self.list == list;
            if on {
                p.c.fill_rounded(r, 8., k.card_solid);
            }
            crate::icon::draw(p.c, icon, Rect::new(r.x + 9., r.y + 5.5, 15., 15.), 2., if on { k.fg } else { k.muted });
            self.widgets.push((r, Action::View(list)));
        }
        right = seg.x - 10.;
        let sw = 170.0_f32.min((right - x - 190.).max(90.));
        let s = Rect::new(right - sw, y, sw, 32.);
        field(p, s, "Search", &self.search, "Buscar aquí", self.focus == Focus::Search);
        self.widgets.push((s, Action::Search));
        let title = ellipsis(p.t, &self.label(&self.dir), s.x - x - 116., 15., 700.);
        p.text(x + 106., y + 21., &title, 15., 700., k.fg);
    }

    fn paint_entries(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let (x0, top) = (SIDE_W, HEAD_H);
        let aw = w - SIDE_W;
        self.view_h = h - HEAD_H - FOOT_H;
        if let Some(text) = self.error.clone().or_else(|| {
            self.shown.is_empty().then(|| {
                if !self.search.trim().is_empty() {
                    format!("Sin resultados para «{}».", self.search.trim())
                } else if self.directory() {
                    "No hay carpetas aquí.".into()
                } else if self.all.iter().any(|e| !e.name.starts_with('.')) {
                    "Aquí no hay archivos de este tipo.".into()
                } else {
                    "Esta carpeta está vacía.".into()
                }
            })
        }) {
            let cy = top + self.view_h / 2.;
            let icon = if self.error.is_some() { "Lock" } else { "FolderOpen" };
            crate::icon::draw(p.c, icon, Rect::new(x0 + aw / 2. - 20., cy - 44., 40., 40.), 1.6, k.muted);
            let text = ellipsis(p.t, &text, aw - 40., 14., 500.);
            p.text_c(x0 + aw / 2., cy + 22., &text, 14., 500., k.muted);
            self.content_h = 0.;
            return;
        }
        // Se dibuja aparte para recortarlo con la cabecera y el pie.
        let mut area = Canvas::new(aw as usize, self.view_h as usize);
        let total = self.shown.len();
        let mut hits = Vec::new();
        if self.list {
            let row_h = 36.;
            self.content_h = total as f32 * row_h + 16.;
            self.clamp();
            let first = ((self.scroll - 8.) / row_h).max(0.) as usize;
            for i in first..total.min(first + (self.view_h / row_h) as usize + 2) {
                let e = self.entry(i).cloned().expect("índice visible");
                let r = Rect::new(8., 8. + i as f32 * row_h - self.scroll, aw - 20., row_h);
                let detail = self.detail(&e);
                let on = self.selected.contains(&e.path);
                let hover = self.hovered(&Action::Entry(i));
                let art = self.art(&e).clone();
                let mut q = P { c: &mut area, t: p.t, k };
                if on {
                    q.c.fill_rounded(r, 9., k.accent);
                } else if hover {
                    q.c.fill_rounded(r, 9., k.card);
                }
                let white = Color::hex(0xffffff);
                q.c.draw_canvas_scaled(&art, Rect::new(r.x + 8., r.y + 5., 26., 26.), 1.);
                let name = ellipsis(q.t, &e.name, r.w - 270., 13.5, 500.);
                q.text(r.x + 44., r.y + 23., &name, 13.5, 500., if on { white } else { k.fg });
                let dim = if on { white.with_alpha(0.85) } else { k.muted };
                q.text_r(r.x + r.w - 112., r.y + 23., &detail, 12., 400., dim);
                if let Some(m) = e.modified {
                    q.text_r(r.x + r.w - 12., r.y + 23., &date(m), 12., 400., dim);
                }
                hits.push((r, Action::Entry(i)));
            }
        } else {
            let pad = 14.;
            let cols = ((aw - pad * 2.) / 120.).floor().max(1.);
            self.columns = cols as usize;
            let cell = (aw - pad * 2.) / cols;
            self.content_h = (total as f32 / cols).ceil() * CELL_H + 20.;
            self.clamp();
            let first = ((self.scroll - 10.) / CELL_H).max(0.) as usize * self.columns;
            let visible = ((self.view_h / CELL_H) as usize + 2) * self.columns;
            for i in first..total.min(first + visible) {
                let e = self.entry(i).cloned().expect("índice visible");
                let (cx, cy) = ((i % self.columns) as f32 * cell + pad, (i / self.columns) as f32 * CELL_H + 10. - self.scroll);
                let r = Rect::new(cx + 3., cy, cell - 6., CELL_H - 6.);
                let detail = self.detail(&e);
                let on = self.selected.contains(&e.path);
                let hover = self.hovered(&Action::Entry(i));
                let art = self.art(&e).clone();
                let mut q = P { c: &mut area, t: p.t, k };
                if on {
                    q.c.fill_rounded(r, 14., k.accent_soft);
                    q.c.stroke_rounded(r, 14., 1.5, k.accent);
                } else if hover {
                    q.c.fill_rounded(r, 14., k.card);
                }
                let mid = r.x + r.w / 2.;
                q.c.draw_canvas_scaled(&art, Rect::new(mid - 38., r.y + 2., 76., 76.), 1.);
                let name = ellipsis(q.t, &e.name, r.w - 12., 13., 600.);
                q.text_c(mid, r.y + 92., &name, 13., 600., k.fg);
                q.text_c(mid, r.y + 109., &detail, 11.5, 400., k.muted);
                hits.push((r, Action::Entry(i)));
            }
        }
        p.c.draw_canvas(&area, x0 as i32, top as i32);
        for (r, a) in hits {
            let (y0, y1) = (r.y.max(0.), (r.y + r.h).min(self.view_h));
            if y1 > y0 {
                self.widgets.push((Rect::new(r.x + x0, y0 + top, r.w, y1 - y0), a));
            }
        }
        if self.content_h > self.view_h {
            let track = self.view_h - 12.;
            let bar = (track * self.view_h / self.content_h).max(28.);
            let y = top + 6. + (track - bar) * self.scroll / (self.content_h - self.view_h);
            p.c.fill_rounded(Rect::new(w - 8., y, 4., bar), 2., k.line_strong);
        }
    }

    fn clamp(&mut self) {
        self.scroll = self.scroll.clamp(0., (self.content_h - self.view_h).max(0.));
    }

    fn paint_foot(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let top = h - FOOT_H;
        p.c.fill_rect(Rect::new(SIDE_W, top, w - SIDE_W, 1.), k.line);
        let y = top + 14.;
        let mut right = w - 16.;
        let label = if self.selected_dir().is_some() && self.req.mode != Mode::Save { "Abrir".into() } else { self.req.accept.clone() };
        let enabled = self.selected_dir().is_some() || !self.chosen().is_empty();
        let aw = (p.t.measure(&label, style(13.5, 600., k.fg)) + 36.).max(92.);
        let r = Rect::new(right - aw, y, aw, 36.);
        primary(p, r, &label, None, enabled, self.hovered(&Action::Accept));
        if enabled {
            self.widgets.push((r, Action::Accept));
        }
        right = r.x - 8.;
        let r = Rect::new(right - 96., y, 96., 36.);
        secondary(p, r, "Cancelar", self.hovered(&Action::Cancel));
        self.widgets.push((r, Action::Cancel));
        right = r.x - 12.;
        let mut left = SIDE_W + 16.;
        if self.req.mode == Mode::Save {
            let fw = (right - left) * if self.req.filters.len() > 1 { 0.62 } else { 1. };
            let r = Rect::new(left, y, fw, 36.);
            field(p, r, "FileText", &self.name, "Nombre del archivo", self.focus == Focus::Name);
            self.widgets.push((r, Action::Name));
            left += fw + 8.;
        }
        if self.req.filters.len() > 1 {
            let r = Rect::new(left, y, (right - left).min(230.), 36.);
            p.c.fill_rounded(r, 11., if self.hovered(&Action::FilterMenu) { k.card_hover } else { k.card });
            crate::icon::draw(p.c, "Filter", Rect::new(r.x + 11., r.y + 11., 14., 14.), 2., k.muted);
            let text = ellipsis(p.t, &self.req.filters[self.req.filter].name, r.w - 60., 13., 500.);
            p.text(r.x + 33., r.y + 23., &text, 13., 500., k.fg);
            crate::icon::draw(p.c, "ChevronDown", Rect::new(r.x + r.w - 24., r.y + 11., 14., 14.), 2., k.muted);
            self.widgets.push((r, Action::FilterMenu));
        } else if self.req.mode != Mode::Save {
            let n = self.selected.len();
            let text = match self.directory() {
                true if n == 0 => format!("Se elegirá «{}»", self.label(&self.dir)),
                _ if n == 1 => "1 seleccionado".into(),
                _ if n > 1 => format!("{n} seleccionados"),
                _ if self.shown.len() == 1 => "1 elemento".into(),
                _ => format!("{} elementos", self.shown.len()),
            };
            let text = ellipsis(p.t, &text, right - left, 12.5, 400.);
            p.text(left, y + 23., &text, 12.5, 400., k.muted);
        }
        if self.filter_menu {
            let mh = self.req.filters.len() as f32 * 34. + 12.;
            let m = Rect::new(left, y - mh - 6., 260.0_f32.min(w - left - 12.), mh);
            p.c.drop_shadow(m, 13., crate::paint::Shadow { offset_x: 0., offset_y: 10., blur: 30., spread: -6., color: Color::hex(0).with_alpha(0.5) });
            p.c.fill_rounded(m, 13., k.menu);
            p.c.stroke_rounded(m, 13., 1., k.line_strong);
            for i in 0..self.req.filters.len() {
                let r = Rect::new(m.x + 6., m.y + 6. + i as f32 * 34., m.w - 12., 34.);
                if self.hovered(&Action::Filter(i)) {
                    p.c.fill_rounded(r, 8., k.accent_soft);
                }
                let text = ellipsis(p.t, &self.req.filters[i].name, r.w - 44., 13., 500.);
                p.text(r.x + 10., r.y + 22., &text, 13., 500., k.fg);
                if i == self.req.filter {
                    crate::icon::draw(p.c, "Check", Rect::new(r.x + r.w - 24., r.y + 9., 15., 15.), 2.4, k.accent_text);
                }
                self.widgets.push((r, Action::Filter(i)));
            }
        }
    }

    /// Avisos sobre el selector: reemplazar, error o carpeta nueva.
    fn paint_modal(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        p.c.fill_rect(Rect::new(0., 0., w, h), Color::hex(0).with_alpha(0.45));
        self.widgets.clear();
        self.widgets.push((Rect::new(0., 0., w, h), Action::Block));
        let naming = self.focus == Focus::NewFolder && self.notice.is_none() && self.overwrite.is_none();
        let card = Rect::new((w - 400.) / 2., (h - 190.) / 2., 400., 190.);
        p.c.drop_shadow(card, 20., crate::paint::Shadow { offset_x: 0., offset_y: 18., blur: 50., spread: -10., color: Color::hex(0).with_alpha(0.6) });
        p.c.fill_rounded(card, 20., k.menu);
        p.c.stroke_rounded(card, 20., 1., k.line_strong);
        let x = card.x + 22.;
        let bottom = card.y + card.h - 54.;
        let right = card.x + card.w - 18.;
        if naming {
            p.text(x, card.y + 40., "Carpeta nueva", 17., 700., k.fg);
            let r = Rect::new(x, card.y + 62., card.w - 44., 44.);
            field(p, r, "FolderPlus", &self.new_folder, "Nombre de la carpeta", true);
        } else {
            let (title, body) = match &self.overwrite {
                Some(path) => (
                    format!("¿Reemplazar «{}»?", file_name(path)),
                    "Ya existe un archivo con ese nombre. Si lo reemplazas, se pierde su contenido.".to_string(),
                ),
                None => ("No se pudo".into(), self.notice.clone().unwrap_or_default()),
            };
            let title = ellipsis(p.t, &title, card.w - 44., 17., 700.);
            p.text(x, card.y + 40., &title, 17., 700., k.fg);
            p.wrap(x, card.y + 68., card.w - 44., &body, 13.5, k.muted, 20.);
        }
        let action = if naming {
            Some((Action::CreateFolder, "Crear"))
        } else if self.overwrite.is_some() {
            Some((Action::Overwrite, "Reemplazar"))
        } else {
            None
        };
        let r = Rect::new(right - 120., bottom, 120., 36.);
        match action {
            Some((a, label)) => {
                primary(p, r, label, None, !naming || !self.new_folder.trim().is_empty(), self.hovered(&a));
                self.widgets.push((r, a));
                let r = Rect::new(r.x - 104., bottom, 96., 36.);
                secondary(p, r, "Cancelar", self.hovered(&Action::Dismiss));
                self.widgets.push((r, Action::Dismiss));
            }
            None => {
                primary(p, r, "Entendido", None, true, self.hovered(&Action::Dismiss));
                self.widgets.push((r, Action::Dismiss));
            }
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<&Action> {
        self.widgets
            .iter()
            .rev()
            .find(|(r, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            .map(|(_, a)| a)
    }
}

const CELL_H: f32 = 126.;

/// Botón principal con el color de acento.
pub(crate) fn primary(p: &mut P, r: Rect, label: &str, icon: Option<&str>, enabled: bool, hover: bool) {
    let k = p.k;
    let base = if enabled { k.accent } else { k.track };
    p.c.fill_rounded(r, 11., if enabled && hover { base.mix(Color::hex(0xffffff), 0.88) } else { base });
    let color = if enabled { Color::hex(0xffffff) } else { k.muted };
    let w = p.t.measure(label, style(13.5, 600., color)) + if icon.is_some() { 21. } else { 0. };
    let mut x = r.x + (r.w - w) / 2.;
    if let Some(icon) = icon {
        crate::icon::draw(p.c, icon, Rect::new(x - 1., r.y + (r.h - 15.) / 2., 15., 15.), 2.2, color);
        x += 21.;
    }
    p.text(x, r.y + r.h / 2. + 5., label, 13.5, 600., color);
}

pub(crate) fn secondary(p: &mut P, r: Rect, label: &str, hover: bool) {
    let k = p.k;
    p.c.fill_rounded(r, 11., if hover { k.card_hover } else { k.card });
    p.c.stroke_rounded(r, 11., 1., k.line);
    p.text_c(r.x + r.w / 2., r.y + r.h / 2. + 5., label, 13.5, 600., k.fg);
}

impl AppUi for FileDialog {
    fn title(&self) -> String {
        self.req.title.clone()
    }
    fn app_id(&self) -> &str {
        crate::DIALOG_APP_ID
    }
    fn size(&self) -> (u32, u32) {
        (900, 580)
    }
    fn min_size(&self) -> (u32, u32) {
        (680, 420)
    }
    fn paint(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let theme = crate::preferences::theme(&self.prefs);
        let k = Kit::new(&theme);
        let (wf, hf) = (w as f32, h as f32);
        let mut c = Canvas::new(w as usize, h as usize);
        self.widgets.clear();
        let mut p = P { c: &mut c, t: text, k: &k };
        self.paint_entries(&mut p, wf, hf);
        self.paint_side(&mut p, hf);
        self.paint_head(&mut p, wf);
        self.paint_foot(&mut p, wf, hf);
        if self.modal() {
            self.paint_modal(&mut p, wf, hf);
        }
        c
    }
    fn pointer(&mut self, x: f32, y: f32) -> Cursor {
        let hover = self.hit(x, y).cloned();
        let cursor = match &hover {
            Some(Action::Search | Action::Name) => Cursor::Text,
            Some(Action::Block | Action::Entry(_)) | None => Cursor::Default,
            Some(_) => Cursor::Pointer,
        };
        if hover != self.hover {
            self.hover = hover;
            self.dirty = true;
        }
        cursor
    }
    fn press(&mut self, x: f32, y: f32, double: bool, ctrl: bool) {
        match self.hit(x, y).cloned() {
            Some(a) => self.activate(a, double, ctrl),
            None => {
                self.filter_menu = false;
                if x > SIDE_W && y > HEAD_H {
                    self.selected.clear();
                    self.current = None;
                    if self.focus == Focus::Search {
                        self.focus = Focus::List;
                    }
                }
                self.dirty = true;
            }
        }
    }
    fn scroll(&mut self, dy: f32) {
        if !self.modal() {
            self.scroll += dy;
            self.clamp();
            self.hover = None;
            self.dirty = true;
        }
    }
    fn key(&mut self, key: Key) {
        self.dirty = true;
        if self.modal() && self.focus != Focus::NewFolder || self.overwrite.is_some() || self.notice.is_some() {
            match key {
                Key::Escape => self.dismiss(),
                Key::Enter if self.notice.is_some() => self.dismiss(),
                // Reemplazar pierde datos: Intro no lo confirma.
                _ => {}
            }
            return;
        }
        match key {
            Key::Escape if self.filter_menu => self.filter_menu = false,
            Key::Escape if self.focus == Focus::NewFolder => self.dismiss(),
            Key::Escape if !self.search.is_empty() => {
                self.search.clear();
                self.focus = Focus::List;
                self.filter();
            }
            Key::Escape => self.finish(None),
            Key::Enter if self.focus == Focus::NewFolder => self.create_folder(),
            Key::Enter if self.focus == Focus::Search && self.selected.is_empty() => self.move_current(0),
            Key::Enter => self.accept(),
            Key::Tab if self.focus != Focus::NewFolder => {
                self.focus = match (self.focus, self.req.mode) {
                    (Focus::Search, Mode::Save) => Focus::Name,
                    (Focus::Search, _) | (Focus::Name, _) => Focus::List,
                    _ => Focus::Search,
                };
            }
            Key::Backspace => match self.focus {
                Focus::List => self.activate(Action::Up, false, false),
                _ => {
                    if let Some(t) = self.text_field() {
                        t.pop();
                    }
                    if self.focus == Focus::Search {
                        self.filter();
                    }
                }
            },
            Key::Up => self.move_current(if self.list { -1 } else { -(self.columns as isize) }),
            Key::Down => {
                let step = if self.list { 1 } else { self.columns as isize };
                self.move_current(step);
            }
            Key::Left if self.focus == Focus::List => self.move_current(-1),
            Key::Right if self.focus == Focus::List => self.move_current(1),
            Key::Home if self.focus == Focus::List => self.move_current(isize::MIN / 2),
            Key::End if self.focus == Focus::List => self.move_current(isize::MAX / 2),
            Key::PageUp => self.scroll(-self.view_h * 0.9),
            Key::PageDown => self.scroll(self.view_h * 0.9),
            Key::Ctrl('h') => {
                self.hidden = !self.hidden;
                self.filter();
            }
            Key::Ctrl('f') => self.focus = Focus::Search,
            Key::Ctrl('a') if self.multiple() => {
                let directory = self.directory();
                self.selected = self
                    .shown
                    .iter()
                    .map(|i| &self.all[*i])
                    .filter(|e| e.is_dir == directory)
                    .map(|e| e.path.clone())
                    .collect();
            }
            Key::Text(text) => {
                if self.focus == Focus::List {
                    self.focus = Focus::Search;
                }
                if let Some(t) = self.text_field() {
                    t.push_str(&text);
                }
                if self.focus == Focus::Search {
                    self.filter();
                }
            }
            _ => {}
        }
    }
    fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
    fn finished(&self) -> bool {
        self.finished
    }
    fn close(&mut self) {
        self.finish(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cairn-selector-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Descargas/fotos")).unwrap();
        std::fs::create_dir_all(dir.join(".config")).unwrap();
        std::fs::write(dir.join(".config/user-dirs.dirs"), "XDG_DOWNLOAD_DIR=\"$HOME/Descargas\"\n").unwrap();
        for f in ["a.png", "b.txt", "c.png", ".oculto"] {
            std::fs::write(dir.join("Descargas").join(f), "x").unwrap();
        }
        dir
    }

    fn dialog(home: &Path, mode: Mode) -> FileDialog {
        let req = Request {
            mode,
            title: "Abrir".into(),
            accept: "Aceptar".into(),
            filters: vec![Filter::parse("Imágenes\tmime:image/*"), Filter::parse("Todo\tglob:*")],
            filter: 0,
            folder: Some(home.join("Descargas")),
            name: "nuevo.png".into(),
        };
        let mut d = FileDialog::new(req, Desktop::default(), home.to_path_buf());
        d.paint(900, 580, &mut NoText);
        d
    }

    fn click(d: &mut FileDialog, a: &Action, double: bool, ctrl: bool) {
        d.paint(900, 580, &mut NoText);
        let r = d.widgets.iter().rev().find(|(_, x)| x == a).unwrap_or_else(|| panic!("falta {a:?}")).0;
        assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= 900. && r.y + r.h <= 580., "{a:?} fuera: {r:?}");
        d.press(r.x + r.w / 2., r.y + r.h / 2., double, ctrl);
        d.paint(900, 580, &mut NoText);
    }

    fn names(d: &FileDialog) -> Vec<&str> {
        d.shown.iter().map(|i| d.all[*i].name.as_str()).collect()
    }

    #[test]
    fn opens_several_filtered_files() {
        let h = home("varios");
        let mut d = dialog(&h, Mode::Open { multiple: true, directory: false });
        assert_eq!(names(&d), ["fotos", "a.png", "c.png"]);
        assert!(!d.widgets.iter().any(|(_, a)| *a == Action::Accept), "sin selección no se puede aceptar");
        click(&mut d, &Action::Entry(1), false, false);
        click(&mut d, &Action::Entry(2), false, true);
        click(&mut d, &Action::Accept, false, false);
        assert!(d.finished());
        assert_eq!(d.result().0.unwrap(), [h.join("Descargas/a.png"), h.join("Descargas/c.png")]);
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn filter_menu_search_and_navigation() {
        let h = home("navega");
        let mut d = dialog(&h, Mode::Open { multiple: false, directory: false });
        click(&mut d, &Action::FilterMenu, false, false);
        click(&mut d, &Action::Filter(1), false, false);
        assert_eq!(names(&d), ["fotos", "a.png", "b.txt", "c.png"]);
        d.key(Key::Text("B.".into()));
        assert_eq!(names(&d), ["b.txt"]);
        d.key(Key::Escape);
        assert!(!d.finished());
        click(&mut d, &Action::Entry(0), true, false);
        assert_eq!(d.dir, h.join("Descargas/fotos"));
        click(&mut d, &Action::Back, false, false);
        assert_eq!(d.dir, h.join("Descargas"));
        click(&mut d, &Action::Forward, false, false);
        d.key(Key::Escape);
        assert!(d.finished() && d.result().0.is_none());
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn saving_asks_before_replacing() {
        let h = home("guarda");
        let mut d = dialog(&h, Mode::Save);
        d.name = "a.png".into();
        d.key(Key::Enter);
        assert!(!d.finished() && d.overwrite.is_some());
        d.key(Key::Enter);
        assert!(!d.finished(), "Intro no reemplaza");
        click(&mut d, &Action::Dismiss, false, false);
        d.name = "../fuera".into();
        d.key(Key::Enter);
        assert!(!d.finished(), "el nombre no puede salir de la carpeta");
        d.name = "a.png".into();
        d.key(Key::Enter);
        click(&mut d, &Action::Overwrite, false, false);
        assert_eq!(d.result().0.unwrap(), [h.join("Descargas/a.png")]);
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn chooses_the_current_folder_or_a_new_one() {
        let h = home("carpeta");
        let mut d = dialog(&h, Mode::Open { multiple: false, directory: true });
        assert_eq!(names(&d), ["fotos"]);
        assert_eq!(d.chosen(), [h.join("Descargas")]);
        click(&mut d, &Action::NewFolder, false, false);
        d.key(Key::Text("Viaje".into()));
        d.key(Key::Enter);
        assert_eq!(d.dir, h.join("Descargas/Viaje"));
        d.key(Key::Enter);
        assert_eq!(d.result().0.unwrap(), [h.join("Descargas/Viaje")]);
        std::fs::remove_dir_all(h).unwrap();
    }
}
