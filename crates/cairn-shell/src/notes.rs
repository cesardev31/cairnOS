//! Notas: carpetas, lista y editor, al estilo de Notas de macOS.
//!
//! - La primera línea es el título.
//! - Las casillas (`- [ ] `) se marcan con un clic y las viñetas siguen solas
//!   al pulsar Intro.
//! - Se guarda sola mientras se escribe.
//! - Lo eliminado pasa 30 días en «Eliminadas recientemente».
//! - Las notas con clave se cifran con la contraseña de Notas
//!   ([`crate::notes_store`]).
use std::time::{Duration, Instant};

use crate::desktop_render::{TextPainter, TextStyle};
use crate::i18n::{tr, trf};
use crate::notes_store::{LockError, Note, Store};
use crate::paint::{Canvas, Color, Rect};
use crate::text_edit::{self, Editor, Marker, VLine};

const SIDEBAR: f32 = 200.0;
const LIST: f32 = 270.0;
const TOOLBAR: f32 = 52.0;
const PAD: f32 = 34.0;
const ROW: f32 = 64.0;
const YELLOW: u32 = 0xe7b043;
/// Espera tras la última tecla antes de guardar.
const SAVE_AFTER: Duration = Duration::from_millis(700);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    All,
    Folder(String),
    Trash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Editor,
    Search,
    Unlock,
    Folder,
    Dialog(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    New,
    Checklist,
    Lock,
    Pin,
    Delete,
    Restore,
    LockAll,
}

#[derive(Debug, Clone, PartialEq)]
enum Hit {
    View(View),
    NewFolder,
    DeleteFolder(String),
    Note(String),
    Tool(Tool),
    Check(usize),
    Text,
    Search,
    UnlockField,
    UnlockButton,
    DialogField(usize),
    DialogOk,
    DialogCancel,
    /// Elemento del menú contextual.
    Menu(usize),
    /// Dentro de un panel, sin acción (no cierra nada).
    Inside,
}

/// Lo que necesita medir texto se resuelve al pintar.
#[derive(Debug, Clone, Copy)]
enum Pending {
    Vertical(isize, bool),
    Click { x: f32, y: f32, double: bool, select: bool },
    Drag { x: f32, y: f32 },
    Edge(bool, bool),
}

/// Acciones del menú contextual.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    NewNote,
    Pin(String),
    Lock(String),
    Move(String, String),
    Delete(String),
    Restore(String),
    Cut,
    Copy,
    Paste,
    SelectAll,
    Checklist,
    NewFolder,
    DeleteFolder(String),
}

/// Menú del clic derecho: elementos (`None` = separador) y si están activos.
#[derive(Debug, Clone)]
struct Menu {
    x: f32,
    y: f32,
    items: Vec<Option<(String, Act, bool)>>,
}

#[derive(Debug, Default)]
struct Dialog {
    fields: [String; 3],
    error: Option<String>,
    /// Nota a la que se pondrá la clave al crear la contraseña.
    then_lock: Option<String>,
}

pub struct Notes {
    pub store: Store,
    pub view: View,
    pub selected: Option<String>,
    pub editor: Editor,
    pub query: String,
    focus: Focus,
    shift: bool,
    dragging: bool,
    scroll: f32,
    list_scroll: f32,
    lines: Vec<VLine>,
    /// Texto y ancho con los que se compusieron `lines`.
    laid_out: (String, f32),
    text_origin: (f32, f32),
    pending: Vec<Pending>,
    hits: Vec<(Rect, Hit)>,
    dialog: Option<Dialog>,
    unlock: String,
    message: Option<String>,
    new_folder: Option<String>,
    save_at: Option<Instant>,
    pub dirty: bool,
    pub closed: bool,
    hover: Option<String>,
    /// Última horizontal del puntero: la rueda desplaza el panel que hay debajo.
    pub last_x: f32,
    menu: Option<Menu>,
    /// Pegar pedido desde el menú: lo atiende la ventana.
    pub paste_request: bool,
}

fn style(size: f32, weight: f32, color: Color) -> TextStyle {
    text_edit::style(size, weight, color)
}

fn fit(t: &mut dyn TextPainter, text: &str, max: f32, s: TextStyle) -> String {
    crate::launcher::fit(text, max, s, t)
}

/// «15:42», «Ayer», «martes» o «12/11/26».
pub fn when(ms: u64, now_ms: u64) -> String {
    let (pref_24h, t) = (crate::preferences::cached().1.unwrap_or_default().clock_24h, crate::clock::at((ms / 1000) as i64));
    let today = crate::clock::at((now_ms / 1000) as i64);
    let day = |t: &crate::clock::LocalTime| (t.year, t.month, t.day);
    if day(&t) == day(&today) {
        return crate::clock::time(t, pref_24h);
    }
    let yesterday = crate::clock::at((now_ms / 1000) as i64 - 86_400);
    if day(&t) == day(&yesterday) {
        return tr("Ayer").into();
    }
    if now_ms.saturating_sub(ms) < 6 * 86_400_000 {
        return crate::clock::weekday(t.weekday).into();
    }
    format!("{:02}/{:02}/{:02}", t.day, t.month, t.year % 100)
}

/// Medianoche de hoy, en milisegundos desde 1970.
fn midnight(now: u64) -> u64 {
    let today = crate::clock::at((now / 1000) as i64);
    now - (u64::from(today.hour) * 3600 + u64::from(today.minute) * 60 + u64::from(today.second)) * 1000
}

/// Grupo de la lista según la fecha.
fn group(n: &Note, now: u64, midnight: u64) -> &'static str {
    if n.pinned {
        return "Fijadas";
    }
    let age = now.saturating_sub(n.modified);
    if n.modified >= midnight {
        "Hoy"
    } else if n.modified >= midnight.saturating_sub(86_400_000) {
        "Ayer"
    } else if age < 7 * 86_400_000 {
        "Últimos 7 días"
    } else if age < 30 * 86_400_000 {
        "Últimos 30 días"
    } else {
        "Anteriores"
    }
}

impl Notes {
    pub fn new(store: Store) -> Self {
        let mut notes = Self {
            store,
            view: View::All,
            selected: None,
            editor: Editor::default(),
            query: String::new(),
            focus: Focus::Editor,
            shift: false,
            dragging: false,
            scroll: 0.0,
            list_scroll: 0.0,
            lines: Vec::new(),
            laid_out: (String::new(), -1.0),
            text_origin: (0.0, 0.0),
            pending: Vec::new(),
            hits: Vec::new(),
            dialog: None,
            unlock: String::new(),
            message: None,
            new_folder: None,
            save_at: None,
            dirty: true,
            closed: false,
            hover: None,
            last_x: 0.0,
            menu: None,
            paste_request: false,
        };
        if notes.store.notes.iter().all(|n| n.trashed.is_some()) {
            let i = notes.store.create("");
            let welcome = [
                tr("Bienvenido a Notas").to_owned(),
                tr("La primera línea es el título. Se guarda sola mientras escribes.").to_owned(),
                format!("- [ ] {}", tr("Pulsa Ctrl+L para hacer una lista de tareas")),
                format!("- [ ] {}", tr("Marca las casillas con un clic")),
                format!("- {}", tr("Fija las notas importantes y ponles clave a las privadas")),
            ];
            notes.store.edit(i, welcome.join("\n"));
            let _ = notes.store.save();
        }
        notes.select(notes.first_visible());
        notes
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.store.notes.iter().position(|n| n.id == id)
    }

    fn current(&self) -> Option<usize> {
        self.selected.as_deref().and_then(|id| self.index(id))
    }

    fn first_visible(&self) -> Option<String> {
        self.visible().first().map(|&i| self.store.notes[i].id.clone())
    }

    fn delete_folder(&mut self, folder: String) {
        self.store.remove_folder(&folder);
        if self.view == View::Folder(folder) {
            self.view = View::All;
        }
    }

    /// Notas de la vista y la búsqueda, ordenadas: fijadas y más recientes primero.
    pub fn visible(&self) -> Vec<usize> {
        let query = crate::apps::normalize(self.query.trim());
        let mut out: Vec<usize> = (0..self.store.notes.len())
            .filter(|&i| {
                let n = &self.store.notes[i];
                let shown = match &self.view {
                    View::All => n.trashed.is_none(),
                    View::Folder(f) => n.trashed.is_none() && &n.folder == f,
                    View::Trash => n.trashed.is_some(),
                };
                if !shown || query.is_empty() {
                    return shown;
                }
                // El texto de las bloqueadas no se busca, aunque estén abiertas.
                let text = if n.locked { crate::apps::normalize(&n.title()) } else { crate::apps::normalize(n.body.as_deref().unwrap_or_default()) };
                text.contains(&query)
            })
            .collect();
        out.sort_by_key(|&i| {
            let n = &self.store.notes[i];
            (std::cmp::Reverse(n.pinned && self.view != View::Trash), std::cmp::Reverse(n.modified))
        });
        out
    }

    fn select(&mut self, id: Option<String>) {
        self.flush();
        self.selected = id;
        let body = self.current().and_then(|i| self.store.notes[i].body.clone());
        self.editor = Editor::new(body.unwrap_or_default());
        self.editor.move_to(self.editor.text.len(), false);
        self.scroll = 0.0;
        self.unlock.clear();
        self.message = None;
        self.dirty = true;
    }

    /// Guarda ya lo pendiente.
    pub fn flush(&mut self) {
        if self.save_at.take().is_some() || self.store.notes.iter().any(|n| n.dirty) {
            if let Err(e) = self.store.save() {
                self.message = Some(trf("No se pudo guardar: {}", &[&e]));
            }
        }
    }

    fn editable(&self) -> bool {
        self.current().is_some_and(|i| {
            let n = &self.store.notes[i];
            n.body.is_some() && n.trashed.is_none()
        })
    }

    fn changed(&mut self) {
        if let Some(i) = self.current() {
            self.store.edit(i, self.editor.text.clone());
            self.save_at = Some(Instant::now() + SAVE_AFTER);
        }
        self.dirty = true;
    }

    pub fn new_note(&mut self) {
        let folder = match &self.view {
            View::Folder(f) => f.clone(),
            View::All => String::new(),
            View::Trash => {
                self.view = View::All;
                String::new()
            }
        };
        self.query.clear();
        let i = self.store.create(&folder);
        let id = self.store.notes[i].id.clone();
        self.select(Some(id));
        self.focus = Focus::Editor;
    }

    fn tool(&mut self, tool: Tool) {
        let current = self.current();
        match tool {
            Tool::New => self.new_note(),
            Tool::Checklist if self.editable() => {
                self.editor.toggle_checklist();
                self.changed();
            }
            Tool::Pin => {
                if let Some(i) = current.filter(|&i| self.store.notes[i].trashed.is_none()) {
                    let n = &mut self.store.notes[i];
                    n.pinned = !n.pinned;
                    n.dirty = true;
                    self.flush();
                }
            }
            Tool::Delete => {
                if let Some(i) = current {
                    let visible = self.visible();
                    let at = visible.iter().position(|&v| v == i).unwrap_or(0);
                    self.flush();
                    self.store.delete(i);
                    let rest = self.visible();
                    let next = rest.get(at.min(rest.len().saturating_sub(1))).map(|&j| self.store.notes[j].id.clone());
                    self.selected = None;
                    self.select(next);
                }
            }
            Tool::Restore => {
                if let Some(i) = current {
                    self.store.restore(i);
                    let id = self.store.notes[i].id.clone();
                    self.view = View::All;
                    self.select(Some(id));
                }
            }
            Tool::Lock => self.toggle_lock(),
            Tool::LockAll => {
                self.flush();
                match self.store.lock_now() {
                    Ok(()) => {
                        let id = self.selected.clone();
                        self.select(id);
                    }
                    Err(e) => self.message = Some(trf("No se pudo guardar: {}", &[&e])),
                }
            }
            Tool::Checklist => {}
        }
        self.dirty = true;
    }

    fn toggle_lock(&mut self) {
        let Some(i) = self.current() else { return };
        if self.store.notes[i].trashed.is_some() {
            return;
        }
        self.flush();
        if !self.store.has_password() {
            self.dialog = Some(Dialog { then_lock: self.selected.clone(), ..Dialog::default() });
            self.focus = Focus::Dialog(0);
            return;
        }
        if !self.store.unlocked() {
            // Primero hay que abrir Notas con la contraseña.
            self.message = Some(tr("Escribe la contraseña de Notas para cambiar la clave").into());
            self.focus = Focus::Unlock;
            return;
        }
        let locked = !self.store.notes[i].locked;
        if let Err(e) = self.store.set_locked(i, locked) {
            self.message = Some(e.to_string());
        }
    }

    fn try_unlock(&mut self) {
        let password = std::mem::take(&mut self.unlock);
        match self.store.unlock(&password) {
            Ok(()) => {
                let id = self.selected.clone();
                self.select(id);
                self.focus = Focus::Editor;
            }
            Err(e) => {
                self.message = Some(match (e, self.store.hint()) {
                    (LockError::WrongPassword, Some(h)) => trf("Contraseña incorrecta. Pista: {}", &[&h]),
                    (e, _) => e.to_string(),
                });
            }
        }
        self.dirty = true;
    }

    fn dialog_ok(&mut self) {
        let Some(d) = &mut self.dialog else { return };
        let [pass, verify, hint] = &d.fields;
        if pass.chars().count() < 4 {
            d.error = Some(tr("Usa al menos 4 caracteres").into());
            return;
        }
        if pass != verify {
            d.error = Some(tr("Las contraseñas no coinciden").into());
            return;
        }
        let (pass, hint, then) = (pass.clone(), hint.clone(), d.then_lock.clone());
        match self.store.set_password(&pass, &hint) {
            Ok(()) => {
                self.dialog = None;
                self.focus = Focus::Editor;
                if let Some(i) = then.and_then(|id| self.index(&id)) {
                    if let Err(e) = self.store.set_locked(i, true) {
                        self.message = Some(e.to_string());
                    }
                }
            }
            Err(e) => {
                if let Some(d) = &mut self.dialog {
                    d.error = Some(e.to_string());
                }
            }
        }
    }

    fn copy(&self) {
        if let Some(text) = self.editor.selected_text() {
            crate::clipboard::request_set(text);
        }
    }

    // ── Eventos ──────────────────────────────────────────────

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1.clone())
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> crate::app_window::Cursor {
        use crate::app_window::Cursor;
        if self.dragging {
            // Solo cuenta la última posición: un ratón rápido manda muchas por cuadro.
            if let Some(Pending::Drag { .. }) = self.pending.last() {
                self.pending.pop();
            }
            self.pending.push(Pending::Drag { x, y });
            self.dirty = true;
            return Cursor::Text;
        }
        let hit = self.hit(x, y);
        let hover = match &hit {
            Some(Hit::View(View::Folder(f))) => Some(f.clone()),
            _ => None,
        };
        if hover != self.hover {
            self.hover = hover;
            self.dirty = true;
        }
        match hit {
            Some(Hit::Text | Hit::Search | Hit::UnlockField | Hit::DialogField(_)) => Cursor::Text,
            Some(Hit::Inside) | None => Cursor::Default,
            Some(_) => Cursor::Pointer,
        }
    }

    pub fn press(&mut self, x: f32, y: f32, double: bool) {
        self.dirty = true;
        let hit = self.hit(x, y);
        // Con el menú abierto, un clic elige o lo cierra (y no hace nada más).
        if let Some(menu) = self.menu.take() {
            if let Some(Hit::Menu(i)) = hit
                && let Some(Some((_, act, true))) = menu.items.get(i)
            {
                self.act(act.clone());
            }
            return;
        }
        // Un clic fuera del campo de carpeta nueva la crea (o la descarta si está vacía).
        if self.new_folder.is_some() && hit != Some(Hit::NewFolder) {
            self.commit_folder();
        }
        match hit {
            Some(Hit::View(v)) => {
                self.flush();
                self.view = v;
                self.query.clear();
                self.list_scroll = 0.0;
                self.select(self.first_visible());
            }
            Some(Hit::NewFolder) => {
                self.new_folder.get_or_insert_default();
                self.focus = Focus::Folder;
            }
            Some(Hit::DeleteFolder(f)) => {
                self.delete_folder(f);
            }
            Some(Hit::Note(id)) => {
                if self.selected.as_deref() != Some(&id) {
                    self.select(Some(id));
                }
                self.focus = Focus::Editor;
            }
            Some(Hit::Tool(t)) => self.tool(t),
            Some(Hit::Check(p)) if self.editable() => {
                self.editor.toggle_check(p);
                self.changed();
            }
            Some(Hit::Text) | Some(Hit::Check(_)) => {
                self.focus = Focus::Editor;
                if self.editable() {
                    self.pending.push(Pending::Click { x, y, double, select: self.shift });
                    self.dragging = !double;
                }
            }
            Some(Hit::Search) => self.focus = Focus::Search,
            Some(Hit::UnlockField) => self.focus = Focus::Unlock,
            Some(Hit::UnlockButton) => self.try_unlock(),
            Some(Hit::DialogField(n)) => self.focus = Focus::Dialog(n),
            Some(Hit::DialogOk) => self.dialog_ok(),
            Some(Hit::DialogCancel) => {
                self.dialog = None;
                self.focus = Focus::Editor;
            }
            Some(Hit::Inside | Hit::Menu(_)) | None => {}
        }
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    /// Clic derecho: menú según lo que hay debajo.
    pub fn context(&mut self, x: f32, y: f32) {
        self.dirty = true;
        self.menu = None;
        if self.dialog.is_some() {
            return;
        }
        let item = |label: &str, act: Act, on: bool| Some((label.to_owned(), act, on));
        let mut items = Vec::new();
        match self.hit(x, y) {
            Some(Hit::Note(id)) => {
                if self.selected.as_deref() != Some(&id) {
                    self.select(Some(id.clone()));
                }
                let Some(n) = self.index(&id).map(|i| self.store.notes[i].clone()) else { return };
                if n.trashed.is_some() {
                    items.push(item(tr("Recuperar"), Act::Restore(id.clone()), true));
                    items.push(item(tr("Eliminar para siempre"), Act::Delete(id), true));
                } else {
                    items.push(item(if n.pinned { tr("Dejar de fijar") } else { tr("Fijar nota") }, Act::Pin(id.clone()), true));
                    items.push(item(if n.locked { tr("Quitar la clave") } else { tr("Ponerle clave") }, Act::Lock(id.clone()), true));
                    let targets: Vec<String> = std::iter::once(String::new())
                        .chain(self.store.folders.iter().cloned())
                        .filter(|f| *f != n.folder)
                        .collect();
                    if !targets.is_empty() {
                        items.push(None);
                        for f in targets {
                            let label = if f.is_empty() { tr("Mover a Todas las notas").to_owned() } else { trf("Mover a «{}»", &[&f]) };
                            items.push(Some((label, Act::Move(id.clone(), f), true)));
                        }
                    }
                    items.push(None);
                    items.push(item(tr("Eliminar"), Act::Delete(id), true));
                }
            }
            Some(Hit::Text | Hit::Check(_)) if self.editable() => {
                self.focus = Focus::Editor;
                // Sin selección, el cursor va adonde se hizo clic; con ella, se respeta.
                if self.editor.selection().is_none() {
                    self.pending.push(Pending::Click { x, y, double: false, select: false });
                }
                let has = self.editor.selection().is_some();
                items.push(item(tr("Cortar"), Act::Cut, has));
                items.push(item(tr("Copiar"), Act::Copy, has));
                items.push(item(tr("Pegar"), Act::Paste, true));
                items.push(None);
                items.push(item(tr("Seleccionar todo"), Act::SelectAll, !self.editor.text.is_empty()));
                let start = self.editor.line_start(self.editor.cursor);
                let end = self.editor.line_end(start);
                let check = matches!(Marker::of(&self.editor.text[start..end]).0, Marker::Check(_)) && start > 0;
                items.push(item(if check { tr("Quitar casilla") } else { tr("Convertir en casilla") }, Act::Checklist, start > 0));
            }
            Some(Hit::View(View::Folder(f)) | Hit::DeleteFolder(f)) => {
                items.push(item(tr("Nueva nota"), Act::NewNote, true));
                items.push(item(tr("Nueva carpeta"), Act::NewFolder, true));
                items.push(None);
                items.push(item(tr("Eliminar carpeta"), Act::DeleteFolder(f), true));
            }
            _ if x < SIDEBAR => items.push(item(tr("Nueva carpeta"), Act::NewFolder, true)),
            _ if x < SIDEBAR + LIST => items.push(item(tr("Nueva nota"), Act::NewNote, true)),
            _ => {}
        }
        if !items.is_empty() {
            self.menu = Some(Menu { x, y, items });
        }
    }

    fn act(&mut self, act: Act) {
        let at = |s: &Self, id: &str| s.index(id);
        match act {
            Act::NewNote => self.new_note(),
            Act::Pin(_) => self.tool(Tool::Pin),
            Act::Lock(_) => self.tool(Tool::Lock),
            Act::Delete(_) => self.tool(Tool::Delete),
            Act::Restore(_) => self.tool(Tool::Restore),
            Act::Move(id, folder) => {
                if let Some(i) = at(self, &id) {
                    self.store.notes[i].folder = folder;
                    self.store.notes[i].dirty = true;
                    self.flush();
                    // Si ya no es de la carpeta que se ve, se elige otra.
                    if !self.visible().contains(&i) {
                        self.select(self.first_visible());
                    }
                }
            }
            Act::Cut => self.key(crate::app_window::Key::Ctrl('x')),
            Act::Copy => self.copy(),
            Act::Paste => self.paste_request = true,
            Act::SelectAll => self.editor.select_all(),
            Act::Checklist => self.tool(Tool::Checklist),
            Act::NewFolder => {
                self.new_folder = Some(String::new());
                self.focus = Focus::Folder;
            }
            Act::DeleteFolder(f) => {
                self.delete_folder(f);
            }
        }
        self.dirty = true;
    }

    pub fn scroll(&mut self, x: f32, dy: f32) {
        if x < SIDEBAR + LIST && x > SIDEBAR {
            self.list_scroll = (self.list_scroll + dy).max(0.0);
        } else {
            self.scroll = (self.scroll + dy).max(0.0);
        }
        self.dirty = true;
    }

    fn commit_folder(&mut self) {
        if let Some(name) = self.new_folder.take() {
            let name = name.trim().to_owned();
            if self.store.add_folder(&name) {
                self.view = View::Folder(name);
                self.select(self.first_visible());
            }
        }
        self.focus = Focus::Editor;
    }

    /// Texto escrito en un campo de una línea.
    fn field(&mut self) -> Option<&mut String> {
        match self.focus {
            Focus::Search => Some(&mut self.query),
            Focus::Unlock => Some(&mut self.unlock),
            Focus::Folder => self.new_folder.as_mut(),
            Focus::Dialog(n) => self.dialog.as_mut().map(|d| &mut d.fields[n]),
            Focus::Editor => None,
        }
    }

    pub fn key(&mut self, key: crate::app_window::Key) {
        use crate::app_window::Key;
        self.dirty = true;
        let shift = self.shift;
        // Atajos de toda la app.
        match &key {
            Key::Ctrl('n') if shift => {
                self.new_folder = Some(String::new());
                self.focus = Focus::Folder;
                return;
            }
            Key::Ctrl('n') => return self.new_note(),
            Key::Ctrl('f') => {
                self.focus = Focus::Search;
                return;
            }
            Key::Ctrl('s') => return self.flush(),
            Key::Escape => {
                if self.menu.take().is_some() || self.dialog.take().is_some() || self.new_folder.take().is_some() {
                    self.focus = Focus::Editor;
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.focus = Focus::Editor;
                } else {
                    self.focus = Focus::Editor;
                    self.editor.anchor = None;
                }
                return;
            }
            _ => {}
        }
        if self.focus != Focus::Editor {
            let searching = self.focus == Focus::Search;
            match key {
                Key::Text(s) => {
                    if let Some(f) = self.field() {
                        f.push_str(&s);
                    }
                }
                Key::Backspace => {
                    if let Some(f) = self.field() {
                        f.pop();
                    }
                }
                Key::Tab => {
                    if let Focus::Dialog(n) = self.focus {
                        self.focus = Focus::Dialog((n + 1) % 3);
                    }
                }
                Key::Enter => match self.focus {
                    Focus::Unlock => self.try_unlock(),
                    Focus::Folder => self.commit_folder(),
                    Focus::Dialog(_) => self.dialog_ok(),
                    _ => self.focus = Focus::Editor,
                },
                Key::Down | Key::Up if searching => self.step_list(if key == Key::Down { 1 } else { -1 }),
                _ => {}
            }
            if searching {
                // La selección sigue a la búsqueda.
                let visible = self.visible();
                if !visible.iter().any(|&i| Some(&self.store.notes[i].id) == self.selected.as_ref()) {
                    self.select(self.first_visible());
                    self.focus = Focus::Search;
                }
            }
            return;
        }
        if !self.editable() {
            match key {
                Key::Up => self.step_list(-1),
                Key::Down => self.step_list(1),
                Key::Delete => self.tool(Tool::Delete),
                Key::Text(_) if self.current().is_some_and(|i| self.store.notes[i].body.is_none()) => {
                    self.focus = Focus::Unlock;
                    self.key(key);
                }
                _ => {}
            }
            return;
        }
        let e = &mut self.editor;
        let before = e.text.len();
        let edited = match key {
            Key::Text(s) => {
                e.insert(&s);
                true
            }
            Key::Enter => {
                e.newline();
                true
            }
            Key::Tab => {
                e.insert("    ");
                true
            }
            Key::Backspace => {
                e.backspace();
                true
            }
            Key::Delete => {
                e.delete();
                true
            }
            Key::Left => {
                e.left(shift, false);
                false
            }
            Key::Right => {
                e.right(shift, false);
                false
            }
            Key::Up => {
                self.pending.push(Pending::Vertical(-1, shift));
                false
            }
            Key::Down => {
                self.pending.push(Pending::Vertical(1, shift));
                false
            }
            Key::PageUp => {
                self.pending.push(Pending::Vertical(-15, shift));
                false
            }
            Key::PageDown => {
                self.pending.push(Pending::Vertical(15, shift));
                false
            }
            Key::Home => {
                self.pending.push(Pending::Edge(false, shift));
                false
            }
            Key::End => {
                self.pending.push(Pending::Edge(true, shift));
                false
            }
            Key::Ctrl('a') => {
                e.select_all();
                false
            }
            Key::Ctrl('c') => {
                self.copy();
                false
            }
            Key::Ctrl('x') => {
                self.copy();
                if self.editor.selection().is_some() {
                    self.editor.backspace();
                }
                true
            }
            Key::Ctrl('z') if shift => self.editor.redo(),
            Key::Ctrl('z') => self.editor.undo(),
            Key::Ctrl('y') => self.editor.redo(),
            Key::Ctrl('l') => {
                self.editor.toggle_checklist();
                true
            }
            _ => false,
        };
        if edited || self.editor.text.len() != before {
            self.changed();
        }
    }

    pub fn paste(&mut self, text: String) {
        let text: String = text.replace('\t', "    ").chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        if text.is_empty() {
            return;
        }
        if self.focus == Focus::Editor {
            if self.editable() {
                self.editor.insert(&text);
                self.changed();
            }
        } else if let Some(f) = self.field() {
            f.push_str(text.lines().next().unwrap_or_default());
            self.dirty = true;
        }
    }

    pub fn set_shift(&mut self, held: bool) {
        self.shift = held;
    }

    fn step_list(&mut self, delta: isize) {
        let visible = self.visible();
        let at = visible.iter().position(|&i| Some(&self.store.notes[i].id) == self.selected.as_ref());
        let next = match at {
            Some(a) => (a as isize + delta).clamp(0, visible.len() as isize - 1) as usize,
            None => 0,
        };
        if let Some(&i) = visible.get(next) {
            let id = self.store.notes[i].id.clone();
            let focus = self.focus;
            self.select(Some(id));
            self.focus = focus;
        }
    }

    pub fn tick(&mut self) {
        if self.save_at.is_some_and(|at| Instant::now() >= at) {
            self.flush();
            self.dirty = true;
        }
    }

    // ── Dibujo ───────────────────────────────────────────────

    pub fn paint(&mut self, w: u32, h: u32, t: &mut dyn TextPainter) -> Canvas {
        let mut c = Canvas::new(w as usize, h as usize);
        self.hits.clear();
        let pref = crate::preferences::cached().1.unwrap_or_default();
        let theme = crate::preferences::theme(&pref);
        let dark = pref.dark();
        let ink = Ink {
            fg: theme.text.into(),
            muted: theme.muted.into(),
            accent: Color::hex(YELLOW),
            line: if dark { Color::WHITE.with_alpha(0.08) } else { Color::BLACK.with_alpha(0.08) },
            soft: if dark { Color::WHITE.with_alpha(0.05) } else { Color::BLACK.with_alpha(0.04) },
            dark,
        };
        let (wf, hf) = (w as f32, h as f32);
        c.fill_rounded(Rect::new(0., 0., wf, hf), 20., Color::hex(if dark { 0x16182a } else { 0xfbfaf7 }).with_alpha(0.97));
        c.fill_rounded_with(Rect::new(0., 0., SIDEBAR, hf), 20., |_| if dark { Color::WHITE.with_alpha(0.035) } else { Color::BLACK.with_alpha(0.03) });
        c.fill_rect(Rect::new(SIDEBAR - 1., 0., 1., hf), ink.line);
        c.fill_rect(Rect::new(SIDEBAR + LIST - 1., 0., 1., hf), ink.line);
        self.sidebar(&mut c, t, &ink, hf);
        self.list(&mut c, t, &ink, hf);
        self.editor_pane(&mut c, t, &ink, wf, hf);
        if self.menu.is_some() {
            self.menu_box(&mut c, t, &ink, wf, hf);
        }
        if self.dialog.is_some() {
            self.dialog_box(&mut c, t, &ink, wf, hf);
        }
        c
    }

    fn sidebar(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, hf: f32) {
        crate::icon::draw(c, "StickyNote", Rect::new(20., 20., 22., 22.), 2., ink.accent);
        t.draw(c, 50., 37., tr("Notas"), style(15., 650., ink.fg));
        let count = |f: &dyn Fn(&Note) -> bool| self.store.notes.iter().filter(|n| f(n)).count();
        let mut rows: Vec<(View, &str, String, usize)> = vec![(View::All, "Inbox", tr("Todas las notas").into(), count(&|n| n.trashed.is_none()))];
        for f in &self.store.folders {
            rows.push((View::Folder(f.clone()), "Folder", f.clone(), count(&|n| n.trashed.is_none() && &n.folder == f)));
        }
        let trash = count(&|n| n.trashed.is_some());
        if trash > 0 {
            rows.push((View::Trash, "Trash2", tr("Eliminadas recientemente").into(), trash));
        }
        let mut y = 64.;
        for (view, icon, label, n) in rows {
            if y > hf - 110. {
                break;
            }
            let r = Rect::new(10., y, SIDEBAR - 20., 34.);
            let on = self.view == view;
            if on {
                c.fill_rounded(r, 9., ink.accent.with_alpha(0.22));
            }
            crate::icon::draw(c, icon, Rect::new(r.x + 10., r.y + 9., 16., 16.), 1.8, if on { ink.accent } else { ink.muted });
            let s = style(13., if on { 600. } else { 480. }, ink.fg);
            let label = fit(t, &label, r.w - 70., s);
            t.draw(c, r.x + 34., r.y + 22., &label, s);
            let folder = if let View::Folder(f) = &view { Some(f.clone()) } else { None };
            if folder.is_some() && folder == self.hover {
                // Papelera para borrar la carpeta (sus notas vuelven a «Notas»).
                let del = Rect::new(r.x + r.w - 28., r.y + 6., 22., 22.);
                crate::icon::draw(c, "Trash2", Rect::new(del.x + 4., del.y + 4., 14., 14.), 1.7, ink.muted);
                self.hits.push((r, Hit::View(view)));
                self.hits.push((del, Hit::DeleteFolder(folder.unwrap_or_default())));
            } else {
                let s = style(12., 500., ink.muted);
                let num = n.to_string();
                let nw = t.measure(&num, s);
                t.draw(c, r.x + r.w - 10. - nw, r.y + 22., &num, s);
                self.hits.push((r, Hit::View(view)));
            }
            y += 38.;
        }
        // Carpeta nueva: campo en línea.
        if let Some(name) = &self.new_folder {
            let r = Rect::new(10., y, SIDEBAR - 20., 34.);
            c.fill_rounded(r, 9., ink.soft);
            c.stroke_rounded(r, 9., 1.5, ink.accent);
            crate::icon::draw(c, "Folder", Rect::new(r.x + 10., r.y + 9., 16., 16.), 1.8, ink.accent);
            let shown = if name.is_empty() { tr("Nombre de la carpeta").to_owned() } else { format!("{name}|") };
            t.draw(c, r.x + 34., r.y + 22., &shown, style(13., 480., if name.is_empty() { ink.muted } else { ink.fg }));
            self.hits.push((r, Hit::NewFolder));
        }
        let r = Rect::new(10., hf - (if self.store.unlocked() { 88. } else { 48. }), SIDEBAR - 20., 34.);
        crate::icon::draw(c, "FolderPlus", Rect::new(r.x + 10., r.y + 9., 16., 16.), 1.8, ink.muted);
        t.draw(c, r.x + 34., r.y + 22., tr("Nueva carpeta"), style(13., 480., ink.muted));
        self.hits.push((r, Hit::NewFolder));
        if self.store.unlocked() {
            let r = Rect::new(10., hf - 48., SIDEBAR - 20., 34.);
            crate::icon::draw(c, "Lock", Rect::new(r.x + 10., r.y + 9., 16., 16.), 1.8, ink.muted);
            t.draw(c, r.x + 34., r.y + 22., tr("Bloquear notas"), style(13., 480., ink.muted));
            self.hits.push((r, Hit::Tool(Tool::LockAll)));
        }
    }

    fn list(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, hf: f32) {
        let x0 = SIDEBAR;
        // Buscador.
        let search = Rect::new(x0 + 12., 14., LIST - 24., 32.);
        c.fill_rounded(search, 9., ink.soft);
        if self.focus == Focus::Search {
            c.stroke_rounded(search, 9., 1.5, ink.accent);
        }
        crate::icon::draw(c, "Search", Rect::new(search.x + 10., search.y + 8., 16., 16.), 1.7, ink.muted);
        let shown = match (self.query.is_empty(), self.focus == Focus::Search) {
            (true, _) => tr("Buscar").to_owned(),
            (false, true) => format!("{}|", self.query),
            (false, false) => self.query.clone(),
        };
        let s = style(12.5, 460., if self.query.is_empty() { ink.muted } else { ink.fg });
        let shown = fit(t, &shown, search.w - 46., s);
        t.draw(c, search.x + 34., search.y + 21., &shown, s);
        self.hits.push((search, Hit::Search));

        let visible = self.visible();
        let now = crate::clock::now_ms();
        let midnight = midnight(now);
        let top = 58.;
        if visible.is_empty() {
            let msg = if self.query.is_empty() { tr("Sin notas") } else { tr("Sin resultados") };
            let s = style(12.5, 460., ink.muted);
            let mw = t.measure(msg, s);
            t.draw(c, x0 + (LIST - mw) * 0.5, top + 40., msg, s);
        }
        // Alto total para limitar el desplazamiento.
        let mut total = 0.;
        let mut last = "";
        for &i in &visible {
            let g = if self.view == View::Trash { "" } else { group(&self.store.notes[i], now, midnight) };
            if g != last {
                total += 30.;
                last = g;
            }
            total += ROW;
        }
        self.list_scroll = self.list_scroll.min((total - (hf - top)).max(0.));
        let mut y = top - self.list_scroll;
        let mut last = "";
        let selected = self.selected.clone();
        for &i in &visible {
            let n = &self.store.notes[i];
            let g = if self.view == View::Trash { "" } else { group(n, now, midnight) };
            if g != last {
                if y > top - 30. && !g.is_empty() {
                    t.draw(c, x0 + 22., y + 21., tr(g), style(11.5, 650., ink.muted));
                }
                y += 30.;
                last = g;
            }
            if y > hf {
                break;
            }
            if y + ROW < top {
                y += ROW;
                continue;
            }
            let r = Rect::new(x0 + 10., y, LIST - 20., ROW - 4.);
            let on = selected.as_deref() == Some(n.id.as_str());
            if on {
                c.fill_rounded(r, 10., ink.accent.with_alpha(if ink.dark { 0.30 } else { 0.38 }));
            }
            let mut tx = r.x + 12.;
            if n.pinned && self.view != View::Trash {
                crate::icon::draw(c, "Pin", Rect::new(tx, r.y + 11., 13., 13.), 1.8, ink.accent);
                tx += 18.;
            }
            if n.locked {
                crate::icon::draw(c, "Lock", Rect::new(tx, r.y + 11., 13., 13.), 1.8, ink.muted);
                tx += 18.;
            }
            let title = n.title();
            let title = if title.is_empty() { tr("Nueva nota").to_owned() } else { title };
            let s = style(13.5, 650., ink.fg);
            let title = fit(t, &title, r.x + r.w - 12. - tx, s);
            t.draw(c, tx, r.y + 24., &title, s);
            let date = when(n.modified, now);
            let ds = style(12., 560., ink.fg.with_alpha(0.75));
            let dw = t.draw(c, r.x + 12., r.y + 45., &date, ds);
            let preview = if n.locked { tr("Bloqueada").to_owned() } else { n.preview() };
            let preview = if preview.is_empty() { tr("Sin más texto").to_owned() } else { preview };
            let ps = style(12., 450., ink.muted);
            let preview = fit(t, &preview, r.w - dw - 34., ps);
            t.draw(c, r.x + 12. + dw + 8., r.y + 45., &preview, ps);
            if !on && y + ROW < hf {
                c.fill_rect(Rect::new(r.x + 12., r.y + ROW - 3., r.w - 24., 1.), ink.line);
            }
            self.hits.push((r, Hit::Note(n.id.clone())));
            y += ROW;
        }
    }

    fn toolbar(&mut self, c: &mut Canvas, ink: &Ink, wf: f32) {
        let current = self.current().map(|i| &self.store.notes[i]);
        let trash = current.is_some_and(|n| n.trashed.is_some());
        let mut tools: Vec<(Tool, &str, bool)> = Vec::new();
        if trash {
            tools.push((Tool::Restore, "RotateCcw", false));
            tools.push((Tool::Delete, "Trash2", false));
        } else {
            tools.push((Tool::Checklist, "CheckSquare", false));
            if let Some(n) = current {
                tools.push((Tool::Lock, "Lock", n.locked));
                tools.push((Tool::Pin, "Pin", n.pinned));
                tools.push((Tool::Delete, "Trash2", false));
            }
            tools.push((Tool::New, "Pencil", false));
        }
        let mut x = wf - 16. - tools.len() as f32 * 38.;
        for (tool, icon, on) in tools {
            let r = Rect::new(x, 11., 32., 30.);
            if on {
                c.fill_rounded(r, 8., ink.accent.with_alpha(0.2));
            }
            crate::icon::draw(c, icon, Rect::new(r.x + 7., r.y + 6., 18., 18.), 1.8, if on { ink.accent } else { ink.muted });
            self.hits.push((r, Hit::Tool(tool)));
            x += 38.;
        }
    }

    fn editor_pane(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, wf: f32, hf: f32) {
        let x0 = SIDEBAR + LIST;
        self.toolbar(c, ink, wf);
        let Some(i) = self.current() else {
            let msg = tr("Crea una nota con el lápiz o Ctrl+N");
            let s = style(13., 460., ink.muted);
            let mw = t.measure(msg, s);
            t.draw(c, x0 + (wf - x0 - mw) * 0.5, hf * 0.5, msg, s);
            self.pending.clear();
            return;
        };
        let note = &self.store.notes[i];
        let (modified, trashed) = (note.modified, note.trashed.is_some());
        if note.body.is_none() {
            self.pending.clear();
            return self.locked_pane(c, t, ink, x0, wf, hf);
        }
        let area = Rect::new(x0 + PAD, TOOLBAR + 30., wf - x0 - PAD * 2., hf - TOOLBAR - 30.);
        // Fecha, centrada arriba como en macOS.
        let date = {
            let lt = crate::clock::at((modified / 1000) as i64);
            let pref = crate::preferences::cached().1.unwrap_or_default();
            format!("{} · {}", crate::clock::long_date(lt), crate::clock::time(lt, pref.clock_24h))
        };
        let ds = style(11.5, 480., ink.muted);
        let dw = t.measure(&date, ds);
        t.draw(c, x0 + (wf - x0 - dw) * 0.5, TOOLBAR + 8., &date, ds);
        if let Some(m) = &self.message {
            let ms = style(12., 520., Color::hex(0xe5565f));
            let m = fit(t, m, area.w, ms);
            t.draw(c, area.x, hf - 14., &m, ms);
        }

        // La composición solo cambia con el texto o el ancho, no al desplazar.
        if self.laid_out.1 != area.w || self.laid_out.0 != self.editor.text {
            self.lines = text_edit::layout(&self.editor.text, area.w, true, t);
            self.laid_out = (self.editor.text.clone(), area.w);
        }
        self.text_origin = (area.x, area.y - self.scroll);
        // Teclas y clics que dependen de la composición.
        let caret_moved = !self.pending.is_empty();
        for p in std::mem::take(&mut self.pending) {
            let (ox, oy) = self.text_origin;
            match p {
                Pending::Vertical(d, select) => self.editor.vertical(&self.lines, d, select, t),
                Pending::Edge(end, select) => self.editor.line_edge(&self.lines, end, select),
                Pending::Click { x, y, double, select } => {
                    let pos = text_edit::hit(&self.editor.text, &self.lines, x - ox, y - oy, t);
                    if double {
                        self.editor.select_word(pos);
                    } else {
                        self.editor.move_to(pos, select);
                    }
                    self.editor.goal = None;
                }
                Pending::Drag { x, y } => {
                    let pos = text_edit::hit(&self.editor.text, &self.lines, x - ox, y - oy, t);
                    self.editor.move_to(pos, true);
                }
            }
        }
        // El cursor siempre a la vista.
        let total = self.lines.last().map_or(0., |l| l.top + l.height) + 40.;
        let li = text_edit::line_of(&self.lines, self.editor.cursor);
        if let Some(l) = self.lines.get(li).filter(|_| caret_moved || self.focus == Focus::Editor) {
            if l.top < self.scroll {
                self.scroll = l.top;
            } else if l.top + l.height > self.scroll + area.h - 20. {
                self.scroll = l.top + l.height - area.h + 20.;
            }
        }
        self.scroll = self.scroll.clamp(0., (total - area.h).max(0.));
        let (ox, oy) = (area.x, area.y - self.scroll);
        self.text_origin = (ox, oy);
        self.hits.push((Rect::new(x0, TOOLBAR, wf - x0, hf - TOOLBAR), Hit::Text));

        let text = &self.editor.text;
        let sel = self.editor.selection();
        let editing = self.focus == Focus::Editor && !trashed;
        for (index, l) in self.lines.iter().enumerate() {
            let y = oy + l.top;
            if y + l.height < TOOLBAR || y > hf {
                continue;
            }
            // Selección.
            if let Some((a, b)) = sel {
                let next_start = self.lines.get(index + 1).map_or(text.len() + 1, |n| n.start);
                if a < next_start && b > l.start {
                    let xa = text_edit::x_of(text, l, a.max(l.start), t);
                    let xb = if b > l.end { text_edit::x_of(text, l, l.end, t) + 6. } else { text_edit::x_of(text, l, b, t) };
                    c.fill_rounded(Rect::new(ox + xa, y + 2., (xb - xa).max(2.), l.height - 4.), 3., ink.accent.with_alpha(0.35));
                }
            }
            let done = l.marker == Marker::Check(true);
            if l.first {
                let cy = y + l.height * 0.5;
                match l.marker {
                    Marker::Bullet => c.fill_circle(ox + 9., cy, 2.6, ink.fg),
                    Marker::Check(on) => {
                        let r = Rect::new(ox + 1., cy - 9., 18., 18.);
                        if on {
                            c.fill_circle(ox + 10., cy, 9., ink.accent);
                            crate::icon::draw(c, "Check", Rect::new(r.x + 3., r.y + 3., 12., 12.), 2.4, Color::WHITE);
                        } else {
                            c.stroke_rounded(r, 9., 1.5, ink.muted);
                        }
                        self.hits.push((Rect::new(ox - 4., y, 28., l.height), Hit::Check(l.paragraph)));
                    }
                    Marker::None => {}
                }
            }
            let color = if done { ink.muted } else { ink.fg };
            let shown = &text[l.start..l.end];
            if shown.is_empty() && index == 0 && text.is_empty() {
                t.draw(c, ox, y + l.baseline() - l.top, tr("Título"), style(l.size, l.weight, ink.muted.with_alpha(0.6)));
            }
            let adv = t.draw(c, ox + l.x, y + l.baseline() - l.top, shown, style(l.size, l.weight, color));
            if done && adv > 0. {
                c.fill_rect(Rect::new(ox + l.x, y + l.height * 0.5, adv, 1.2), ink.muted);
            }
        }
        // Cursor.
        if editing && sel.is_none() {
            if let Some(l) = self.lines.get(li) {
                let x = ox + text_edit::x_of(text, l, self.editor.cursor, t);
                let ch = l.size * 1.25;
                let y = oy + l.top + (l.height - ch) * 0.5;
                if y > TOOLBAR - 4. && y < hf {
                    c.fill_rounded(Rect::new(x, y, 2., ch), 1., ink.accent);
                }
            }
        }
    }

    fn locked_pane(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, x0: f32, wf: f32, hf: f32) {
        let cx = x0 + (wf - x0) * 0.5;
        let cy = hf * 0.42;
        self.hits.push((Rect::new(x0, TOOLBAR, wf - x0, hf - TOOLBAR), Hit::Inside));
        crate::icon::draw(c, "Lock", Rect::new(cx - 22., cy - 70., 44., 44.), 2., ink.muted);
        let center = |c: &mut Canvas, t: &mut dyn TextPainter, y: f32, text: &str, s: TextStyle| {
            let w = t.measure(text, s);
            t.draw(c, cx - w * 0.5, y, text, s);
        };
        center(c, t, cy, tr("Esta nota está bloqueada"), style(17., 650., ink.fg));
        center(c, t, cy + 24., tr("Escribe la contraseña de Notas para verla"), style(12.5, 460., ink.muted));
        let field = Rect::new(cx - 130., cy + 44., 260., 36.);
        c.fill_rounded(field, 10., ink.soft);
        c.stroke_rounded(field, 10., 1.5, if self.focus == Focus::Unlock { ink.accent } else { ink.line });
        let dots: String = "•".repeat(self.unlock.chars().count());
        let shown = if self.unlock.is_empty() { tr("Contraseña").to_owned() } else { dots };
        let shown = if self.focus == Focus::Unlock { format!("{shown}|") } else { shown };
        t.draw(c, field.x + 14., field.y + 23., &shown, style(13., 480., if self.unlock.is_empty() { ink.muted } else { ink.fg }));
        self.hits.push((field, Hit::UnlockField));
        let button = Rect::new(cx - 60., cy + 92., 120., 34.);
        c.fill_rounded(button, 10., ink.accent);
        let s = style(13., 620., Color::hex(0x2a2005));
        let label = tr("Ver nota");
        let lw = t.measure(label, s);
        t.draw(c, button.x + (button.w - lw) * 0.5, button.y + 22., label, s);
        self.hits.push((button, Hit::UnlockButton));
        if let Some(m) = &self.message {
            center(c, t, cy + 150., m, style(12., 520., Color::hex(0xe5565f)));
        }
    }

    fn dialog_box(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, wf: f32, hf: f32) {
        c.fill_rounded(Rect::new(0., 0., wf, hf), 20., Color::BLACK.with_alpha(0.35));
        self.hits.clear();
        self.hits.push((Rect::new(0., 0., wf, hf), Hit::Inside));
        let r = Rect::new((wf - 380.) * 0.5, (hf - 360.) * 0.5, 380., 360.);
        c.fill_rounded(r, 18., Color::hex(if ink.dark { 0x22253a } else { 0xffffff }));
        c.stroke_rounded(r, 18., 1., ink.line);
        crate::icon::draw(c, "KeyRound", Rect::new(r.x + 24., r.y + 24., 26., 26.), 2., ink.accent);
        t.draw(c, r.x + 60., r.y + 44., tr("Contraseña de Notas"), style(16., 650., ink.fg));
        let info = tr("Protege todas tus notas con clave. Si la olvidas, no se pueden recuperar.");
        let mut y = r.y + 74.;
        for line in wrap(t, info, r.w - 48., style(12., 460., ink.muted)) {
            t.draw(c, r.x + 24., y, &line, style(12., 460., ink.muted));
            y += 17.;
        }
        let Some(d) = &self.dialog else { return };
        let labels = [tr("Contraseña"), tr("Repite la contraseña"), tr("Pista (opcional)")];
        let mut fy = r.y + 120.;
        let mut hits = Vec::new();
        for (n, label) in labels.iter().enumerate() {
            let f = Rect::new(r.x + 24., fy, r.w - 48., 36.);
            c.fill_rounded(f, 10., ink.soft);
            c.stroke_rounded(f, 10., 1.5, if self.focus == Focus::Dialog(n) { ink.accent } else { ink.line });
            let value = &d.fields[n];
            let shown = if value.is_empty() {
                (*label).to_owned()
            } else if n < 2 {
                "•".repeat(value.chars().count())
            } else {
                value.clone()
            };
            let shown = if self.focus == Focus::Dialog(n) && !value.is_empty() { format!("{shown}|") } else { shown };
            t.draw(c, f.x + 14., f.y + 23., &shown, style(13., 480., if value.is_empty() { ink.muted } else { ink.fg }));
            hits.push((f, Hit::DialogField(n)));
            fy += 46.;
        }
        if let Some(e) = &d.error {
            t.draw(c, r.x + 24., fy + 6., e, style(12., 520., Color::hex(0xe5565f)));
        }
        let ok = Rect::new(r.x + r.w - 24. - 110., r.y + r.h - 56., 110., 34.);
        let cancel = Rect::new(ok.x - 120., ok.y, 110., 34.);
        c.fill_rounded(ok, 10., ink.accent);
        c.fill_rounded(cancel, 10., ink.soft);
        for (b, label, color) in [(ok, tr("Crear"), Color::hex(0x2a2005)), (cancel, tr("Cancelar"), ink.fg)] {
            let s = style(13., 620., color);
            let lw = t.measure(label, s);
            t.draw(c, b.x + (b.w - lw) * 0.5, b.y + 22., label, s);
        }
        hits.push((ok, Hit::DialogOk));
        hits.push((cancel, Hit::DialogCancel));
        self.hits.extend(hits);
    }
}

impl Notes {
    fn menu_box(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, wf: f32, hf: f32) {
        let Some(menu) = &self.menu else { return };
        let s = style(13., 480., ink.fg);
        let width = menu.items.iter().flatten().map(|(l, _, _)| t.measure(l, s)).fold(140., f32::max) + 36.;
        let height: f32 = menu.items.iter().map(|i| if i.is_some() { 30. } else { 9. }).sum::<f32>() + 10.;
        // Dentro de la ventana, aunque el clic sea en un borde.
        let x = menu.x.min(wf - width - 6.).max(6.);
        let y = if menu.y + height > hf - 6. { (menu.y - height).max(6.) } else { menu.y };
        let r = Rect::new(x, y, width, height);
        c.drop_shadow(r, 10., crate::paint::Shadow { offset_x: 0., offset_y: 8., blur: 24., spread: -4., color: Color::BLACK.with_alpha(0.35) });
        c.fill_rounded(r, 10., Color::hex(if ink.dark { 0x262a40 } else { 0xffffff }));
        c.stroke_rounded(r, 10., 1., ink.line);
        // Todo lo de fuera queda tapado: un clic fuera solo cierra el menú.
        self.hits.push((Rect::new(0., 0., wf, hf), Hit::Inside));
        let mut iy = y + 5.;
        let items = menu.items.clone();
        for (i, item) in items.iter().enumerate() {
            match item {
                None => {
                    c.fill_rect(Rect::new(x + 10., iy + 4., width - 20., 1.), ink.line);
                    iy += 9.;
                }
                Some((label, act, on)) => {
                    let row = Rect::new(x + 5., iy, width - 10., 30.);
                    let danger = matches!(act, Act::Delete(_) | Act::DeleteFolder(_));
                    let color = if !on { ink.muted.with_alpha(0.5) } else if danger { Color::hex(0xe5565f) } else { ink.fg };
                    t.draw(c, row.x + 12., row.y + 20., label, style(13., 480., color));
                    self.hits.push((row, Hit::Menu(i)));
                    iy += 30.;
                }
            }
        }
    }
}

fn wrap(t: &mut dyn TextPainter, text: &str, max: f32, s: TextStyle) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let last = lines.last_mut().expect("una línea");
        let candidate = if last.is_empty() { word.to_owned() } else { format!("{last} {word}") };
        if t.measure(&candidate, s) > max && !last.is_empty() {
            lines.push(word.to_owned());
        } else {
            *last = candidate;
        }
    }
    lines
}

struct Ink {
    fg: Color,
    muted: Color,
    accent: Color,
    line: Color,
    soft: Color,
    dark: bool,
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod ui {
    use super::*;
    use crate::app_window::{AppUi, Cursor, Key};

    impl AppUi for Notes {
        fn title(&self) -> String {
            tr("Notas").into()
        }
        fn app_id(&self) -> &str {
            "org.cairnos.Notes"
        }
        fn size(&self) -> (u32, u32) {
            (1080, 680)
        }
        fn min_size(&self) -> (u32, u32) {
            (820, 480)
        }
        fn paint(&mut self, w: u32, h: u32, t: &mut dyn TextPainter) -> Canvas {
            Notes::paint(self, w, h, t)
        }
        fn pointer(&mut self, x: f32, y: f32) -> Cursor {
            self.last_x = x;
            Notes::pointer(self, x, y)
        }
        fn press(&mut self, x: f32, y: f32, double: bool, _: bool) {
            Notes::press(self, x, y, double);
        }
        fn release(&mut self) {
            Notes::release(self);
        }
        fn scroll(&mut self, dy: f32) {
            let x = self.last_x;
            Notes::scroll(self, x, dy);
        }
        fn key(&mut self, key: Key) {
            Notes::key(self, key);
        }
        fn paste(&mut self, text: String) {
            Notes::paste(self, text);
        }
        fn shift(&mut self, held: bool) {
            self.set_shift(held);
        }
        fn context(&mut self, x: f32, y: f32) {
            Notes::context(self, x, y);
        }
        fn take_paste_request(&mut self) -> bool {
            std::mem::take(&mut self.paste_request)
        }
        fn tick(&mut self) {
            Notes::tick(self);
        }
        fn take_dirty(&mut self) -> bool {
            std::mem::take(&mut self.dirty)
        }
        fn finished(&self) -> bool {
            self.closed
        }
        fn close(&mut self) {
            self.flush();
            if let Err(e) = self.store.lock_now() {
                eprintln!("{{\"notes\":\"save\",\"error\":{:?}}}", e.to_string());
            }
            self.closed = true;
        }
    }

    pub fn run() -> Result<(), String> {
        crate::app_window::run(Notes::new(Store::load(Store::default_dir()))).map(|mut n| n.flush())
    }
}
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub use ui::run;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_window::Key;
    use crate::desktop_render::NoText;

    fn app(name: &str) -> (Notes, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("cairn-notes-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        (Notes::new(Store::load(d.clone())), d)
    }

    fn typed(n: &mut Notes, s: &str) {
        for c in s.chars() {
            n.key(if c == '\n' { Key::Enter } else { Key::Text(c.to_string()) });
        }
    }

    fn click(n: &mut Notes, hit: Hit) {
        n.paint(1080, 680, &mut NoText);
        let r = n.hits.iter().find(|(_, h)| *h == hit).unwrap_or_else(|| panic!("{hit:?}")).0;
        n.press(r.x + r.w / 2., r.y + r.h / 2., false);
        n.release();
        n.paint(1080, 680, &mut NoText);
    }

    #[test]
    fn bienvenida_nueva_nota_y_guardado() {
        let _l = crate::i18n::test_lock();
        crate::i18n::set("es");
        let (mut n, d) = app("nueva");
        assert_eq!(n.store.notes.len(), 1, "nota de bienvenida");
        n.paint(1080, 680, &mut NoText);
        click(&mut n, Hit::Tool(Tool::New));
        typed(&mut n, "Compras\n");
        n.key(Key::Ctrl('l'));
        typed(&mut n, "pan\nleche");
        assert_eq!(n.editor.text, "Compras\n- [ ] pan\n- [ ] leche");
        n.flush();
        let saved = Store::load(d.clone());
        assert!(saved.notes.iter().any(|x| x.body.as_deref() == Some("Compras\n- [ ] pan\n- [ ] leche")));
        // La nota nueva va primera en la lista y marca su casilla con un clic.
        n.paint(1080, 680, &mut NoText);
        assert_eq!(n.store.notes[n.visible()[0]].title(), "Compras");
        let p = n.editor.text.find("- [ ] pan").unwrap();
        click(&mut n, Hit::Check(p));
        assert!(n.editor.text.contains("- [x] pan"));
        // Buscar filtra.
        n.key(Key::Ctrl('f'));
        typed(&mut n, "bienvenido");
        assert_eq!(n.visible().len(), 1);
        assert_eq!(n.store.notes[n.visible()[0]].title(), "Bienvenido a Notas");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn carpetas_papelera_y_fijar() {
        let _l = crate::i18n::test_lock();
        crate::i18n::set("es");
        let (mut n, d) = app("carpetas");
        n.paint(1080, 680, &mut NoText);
        n.set_shift(true);
        n.key(Key::Ctrl('n'));
        n.set_shift(false);
        typed(&mut n, "Trabajo\n");
        assert_eq!(n.view, View::Folder("Trabajo".into()));
        n.key(Key::Ctrl('n'));
        typed(&mut n, "Informe");
        n.paint(1080, 680, &mut NoText);
        click(&mut n, Hit::Tool(Tool::Pin));
        assert!(n.store.notes[n.current().unwrap()].pinned);
        click(&mut n, Hit::Tool(Tool::Delete));
        click(&mut n, Hit::View(View::Trash));
        assert_eq!(n.visible().len(), 1);
        click(&mut n, Hit::Tool(Tool::Restore));
        assert_eq!(n.view, View::All);
        let i = n.current().unwrap();
        assert_eq!((n.store.notes[i].title().as_str(), n.store.notes[i].trashed), ("Informe", None));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn nota_con_clave_desde_la_app() {
        let _l = crate::i18n::test_lock();
        crate::i18n::set("es");
        let (mut n, d) = app("clave");
        n.paint(1080, 680, &mut NoText);
        n.key(Key::Ctrl('n'));
        typed(&mut n, "Claves\nwifi: secreto123");
        n.paint(1080, 680, &mut NoText);
        // La primera vez pide crear la contraseña.
        click(&mut n, Hit::Tool(Tool::Lock));
        assert!(n.dialog.is_some());
        typed(&mut n, "abcd");
        n.key(Key::Tab);
        typed(&mut n, "abce");
        n.key(Key::Enter);
        assert_eq!(n.dialog.as_ref().unwrap().error.as_deref(), Some("Las contraseñas no coinciden"));
        n.key(Key::Backspace);
        typed(&mut n, "d");
        n.key(Key::Tab);
        typed(&mut n, "letras");
        n.key(Key::Enter);
        assert!(n.dialog.is_none());
        let id = n.selected.clone().unwrap();
        assert!(n.store.notes[n.current().unwrap()].locked);
        // Al bloquear Notas el texto desaparece de la memoria y de la búsqueda.
        click(&mut n, Hit::Tool(Tool::LockAll));
        assert_eq!(n.store.notes[n.current().unwrap()].body, None);
        n.query = "secreto".into();
        assert!(n.visible().is_empty());
        n.query.clear();
        n.paint(1080, 680, &mut NoText);
        // Contraseña mala: muestra la pista.
        click(&mut n, Hit::UnlockField);
        typed(&mut n, "mala");
        n.key(Key::Enter);
        assert_eq!(n.message.as_deref(), Some("Contraseña incorrecta. Pista: letras"));
        typed(&mut n, "abcd");
        n.key(Key::Enter);
        assert_eq!(n.editor.text, "Claves\nwifi: secreto123");
        assert_eq!(n.selected.as_deref(), Some(id.as_str()));
        let _ = std::fs::remove_dir_all(d);
    }

    fn right_click(n: &mut Notes, hit: Hit) {
        n.paint(1080, 680, &mut NoText);
        let r = n.hits.iter().find(|(_, h)| *h == hit).unwrap_or_else(|| panic!("{hit:?}")).0;
        n.context(r.x + r.w / 2., r.y + r.h / 2.);
        n.paint(1080, 680, &mut NoText);
    }

    fn choose(n: &mut Notes, label: &str) {
        let i = n.menu.as_ref().unwrap().items.iter().position(|it| it.as_ref().is_some_and(|(l, _, _)| l == label)).unwrap_or_else(|| panic!("{label}"));
        click(n, Hit::Menu(i));
    }

    fn labels(n: &Notes) -> Vec<String> {
        n.menu.as_ref().unwrap().items.iter().flatten().map(|(l, _, _)| l.clone()).collect()
    }

    #[test]
    fn menus_del_clic_derecho() {
        let _l = crate::i18n::test_lock();
        crate::i18n::set("es");
        let (mut n, d) = app("menu");
        n.store.add_folder("Trabajo");
        n.key(Key::Ctrl('n'));
        typed(&mut n, "Informe\ntexto");
        let id = n.selected.clone().unwrap();
        // En una nota: fijar, clave, mover y eliminar.
        right_click(&mut n, Hit::Note(id.clone()));
        assert_eq!(labels(&n), ["Fijar nota", "Ponerle clave", "Mover a «Trabajo»", "Eliminar"]);
        choose(&mut n, "Mover a «Trabajo»");
        assert!(n.menu.is_none());
        assert_eq!(n.store.notes[n.index(&id).unwrap()].folder, "Trabajo");
        right_click(&mut n, Hit::Note(id.clone()));
        choose(&mut n, "Fijar nota");
        assert!(n.store.notes[n.index(&id).unwrap()].pinned);
        // Un clic fuera solo cierra el menú.
        right_click(&mut n, Hit::Note(id.clone()));
        n.press(1000., 600., false);
        assert!(n.menu.is_none());
        // En el texto: copiar y cortar solo con selección; pegar lo pide a la ventana.
        n.focus = Focus::Editor;
        n.editor.select_word(9);
        right_click(&mut n, Hit::Text);
        assert_eq!(labels(&n), ["Cortar", "Copiar", "Pegar", "Seleccionar todo", "Convertir en casilla"]);
        choose(&mut n, "Cortar");
        assert_eq!(n.editor.text, "Informe\n");
        right_click(&mut n, Hit::Text);
        assert!(!n.menu.as_ref().unwrap().items[1].as_ref().unwrap().2, "copiar inactivo sin selección");
        choose(&mut n, "Pegar");
        assert!(n.paste_request);
        n.paste_request = false;
        n.paste("texto".into());
        assert_eq!(n.editor.text, "Informe\ntexto");
        right_click(&mut n, Hit::Text);
        choose(&mut n, "Convertir en casilla");
        assert_eq!(n.editor.text, "Informe\n- [ ] texto");
        // En una carpeta: eliminarla devuelve sus notas a «Todas las notas».
        right_click(&mut n, Hit::View(View::Folder("Trabajo".into())));
        choose(&mut n, "Eliminar carpeta");
        assert!(n.store.folders.is_empty());
        assert_eq!(n.store.notes[n.index(&id).unwrap()].folder, "");
        // En la papelera: recuperar o eliminar para siempre.
        right_click(&mut n, Hit::Note(id.clone()));
        choose(&mut n, "Eliminar");
        click(&mut n, Hit::View(View::Trash));
        right_click(&mut n, Hit::Note(id.clone()));
        assert_eq!(labels(&n), ["Recuperar", "Eliminar para siempre"]);
        choose(&mut n, "Eliminar para siempre");
        assert!(n.index(&id).is_none());
        let _ = std::fs::remove_dir_all(d);
    }

    /// Con `CAIRN_NOTES_PREVIEW=<carpeta>` guarda la ventana con fuentes reales.
    #[test]
    fn vista_previa() {
        let Some(out) = std::env::var_os("CAIRN_NOTES_PREVIEW") else { return };
        let _l = crate::i18n::test_lock();
        crate::i18n::set("es");
        let mut text = crate::text::FontText::new().expect("fuentes del escritorio");
        let (mut n, d) = app("vista");
        n.store.add_folder("Trabajo");
        n.store.add_folder("Recetas");
        n.key(Key::Ctrl('n'));
        typed(&mut n, "Ideas para CairnOS\nCosas que quiero probar este fin de semana:\n");
        n.key(Key::Ctrl('l'));
        typed(&mut n, "Notas con clave\nCalculadora en el buscador\nTema oscuro con acento verde");
        let p = n.editor.text.find("- [ ] Calculadora").unwrap();
        n.editor.toggle_check(p);
        n.changed();
        typed(&mut n, "\n\nLa primera línea siempre es el título y las casillas se marcan con un clic.");
        n.paint(1080, 680, &mut NoText);
        click(&mut n, Hit::Tool(Tool::Pin));
        let out = std::path::Path::new(&out);
        std::fs::write(out.join("notes.ppm"), n.paint(1080, 680, &mut text).to_ppm()).unwrap();
        let id = n.selected.clone().unwrap();
        right_click(&mut n, Hit::Note(id));
        if let Some(m) = &mut n.menu {
            m.x -= 40.;
        }
        std::fs::write(out.join("notes-menu.ppm"), n.paint(1080, 680, &mut text).to_ppm()).unwrap();
        n.menu = None;
        n.key(Key::Ctrl('n'));
        typed(&mut n, "Cuentas del banco\nPIN 1234");
        n.paint(1080, 680, &mut NoText);
        n.store.set_password("abcd", "").unwrap();
        n.toggle_lock();
        n.store.lock_now().unwrap();
        let id = n.selected.clone();
        n.select(id);
        std::fs::write(out.join("notes-locked.ppm"), n.paint(1080, 680, &mut text).to_ppm()).unwrap();
        let _ = std::fs::remove_dir_all(d);
    }
}
