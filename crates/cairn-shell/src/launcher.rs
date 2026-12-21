//! Caja de apps: todas las apps instaladas, con buscador.
//!
//! Tres vistas, a elegir en Ajustes: a pantalla completa sobre el escritorio
//! desenfocado, un panel compacto junto al dock o solo el buscador en el centro.
//! El buscador sale además con Super + Espacio en cualquier caso.
//!
//! Teclado: escribir filtra (sin tildes ni mayúsculas), flechas mueven la
//! selección, Intro abre, Escape cierra. La rueda o RePág/AvPág cambian de
//! página. Un icono se puede arrastrar al dock.

use crate::apps::AppEntry;
use crate::desktop_render::{TextPainter, TextStyle, draw_app_icon};
use crate::dock::DockMode;
use crate::i18n::{tr, trf};
use crate::paint::{Canvas, Color, Rect, Shadow};
use cairn_theme::colors::ThemeTokens;
use cairn_theme::motion::{MotionSpec, SpringIntegrator};

const FIELD_H: f32 = 44.0;
const FIELD_TOP: f32 = 64.0;
/// Margen inferior que se deja libre para el dock.
const BOTTOM_SPACE: f32 = 120.0;
/// Vista compacta: relleno, separación con el dock y cuadrícula.
const PANEL_PAD: f32 = 18.0;
const PANEL_GAP: f32 = 14.0;
const PANEL_GRID: (usize, usize) = (5, 4);
/// Buscador: ancho, alto del campo, alto de cada resultado y cuántos caben.
const BAR_W: f32 = 620.0;
const BAR_H: f32 = 60.0;
const ROW_H: f32 = 50.0;
const ROWS: usize = 7;
const RADIUS: f32 = 22.0;

/// Cómo se muestra la caja.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Full,
    Compact,
    Search,
}

impl View {
    /// De un id de `preferences::LAUNCHERS`.
    pub fn from_id(id: &str) -> Self {
        match id {
            "compacta" => Self::Compact,
            "buscador" => Self::Search,
            _ => Self::Full,
        }
    }
}

/// Archivo que toca el compositor con Super + Espacio: el escritorio vigila su
/// carpeta y abre o cierra el buscador.
pub fn request_path() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-launcher"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherHit {
    /// Índice dentro del catálogo.
    App(usize),
    Page(usize),
    /// Resultado de una cuenta: se copia.
    Answer,
    /// Dentro del panel, sin nada que pulsar.
    Inside,
}

/// Teclas que entiende el lanzador (ya traducidas de xkb).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherKey {
    Text(String),
    Backspace,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Enter,
    Escape,
}

/// Qué hacer tras una tecla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherCommand {
    None,
    Redraw,
    Launch(usize),
    /// Copiar el resultado de una cuenta al portapapeles.
    Copy(String),
    Close,
}

#[derive(Clone)]
pub struct LauncherState {
    pub open: bool,
    pub view: View,
    pub query: String,
    /// Posición seleccionada dentro de los resultados.
    pub selected: usize,
    /// La selección se ve: hay búsqueda, o se usaron las flechas o el puntero.
    pub marked: bool,
    pub page: usize,
    /// Índices del catálogo que coinciden con la búsqueda, ya ordenados.
    pub results: Vec<usize>,
    /// Lo escrito es una cuenta: su resultado ocupa el lugar de las apps.
    pub answer: Option<String>,
    /// Apps sin filtrar: de ellas sale el alto del panel, que no cambia al buscar.
    total: usize,
    /// Columnas y filas de la última composición (para las flechas).
    pub grid: (usize, usize),
    /// Lado de los iconos elegido en Ajustes.
    pub icon: f32,
    /// App pulsada y app que se está llevando el puntero (índices del catálogo).
    pub pressed: Option<usize>,
    pub lifted: Option<usize>,
    /// Entrada y salida: 0 cerrada, 1 abierta.
    progress: SpringIntegrator,
    /// Página que se ve mientras se desliza.
    page_at: SpringIntegrator,
    /// Columna y fila del resaltado, que se desliza de una app a otra.
    mark: [SpringIntegrator; 2],
    /// Alto del buscador, que crece con los resultados.
    height: SpringIntegrator,
    /// Contenido ya dibujado, para no repetirlo en cada cuadro al entrar y salir.
    layer: Option<Layer>,
}

/// Dibujo del contenido y sus zonas, con el origen en la esquina de la caja.
type Layer = (Canvas, Vec<(Rect, LauncherHit)>);

impl Default for LauncherState {
    fn default() -> Self {
        let spring = |value| SpringIntegrator::new(value, MotionSpec::LAUNCHER);
        Self {
            open: false,
            view: View::Full,
            query: String::new(),
            selected: 0,
            marked: false,
            page: 0,
            results: Vec::new(),
            answer: None,
            total: 0,
            grid: (0, 0),
            icon: 64.0,
            pressed: None,
            lifted: None,
            progress: spring(0.0),
            page_at: spring(0.0),
            mark: [SpringIntegrator::new(0.0, MotionSpec::SEGMENTED); 2],
            height: spring(BAR_H),
            layer: None,
        }
    }
}

impl LauncherState {
    pub fn open(&mut self, view: View, catalog: &[AppEntry], reduced: bool) {
        self.open = true;
        self.view = view;
        self.query.clear();
        self.pressed = None;
        self.lifted = None;
        self.filter(catalog);
        self.page_at.set_target(0.0, true);
        self.height.set_target(self.bar_height(), true);
        self.progress.set_target(1.0, reduced);
    }

    /// El contenido no cambia mientras se va.
    pub fn close(&mut self, reduced: bool) {
        self.open = false;
        self.pressed = None;
        self.progress.set_target(0.0, reduced);
        if reduced {
            self.layer = None;
        }
    }

    /// Sigue a la vista mientras se cierra.
    pub fn visible(&self) -> bool {
        self.open || self.progress.value > 0.004
    }

    /// Opacidad de todo el conjunto.
    pub fn opacity(&self) -> f32 {
        self.progress.value.clamp(0.0, 1.0)
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        if !self.visible() {
            self.layer = None;
            return false;
        }
        let mut active = self.progress.step(dt, reduced);
        if !self.open && self.progress.value <= 0.004 {
            // Invisible: no hace falta esperar a la cola del muelle.
            self.progress.set_target(0.0, true);
            self.layer = None;
            active = true;
        }
        let mut content = self.page_at.step(dt, reduced);
        content |= self.height.step_px(dt, reduced);
        for axis in &mut self.mark {
            content |= axis.step(dt, reduced);
        }
        if content {
            self.layer = None;
        }
        active || content
    }

    /// Algo del contenido cambió: hay que volver a dibujarlo.
    pub fn refresh(&mut self) {
        self.layer = None;
    }

    pub fn filter(&mut self, catalog: &[AppEntry]) {
        let mut results: Vec<usize> = (0..catalog.len())
            .filter(|&i| catalog[i].matches(&self.query))
            .collect();
        results.sort_by_key(|&i| catalog[i].rank(&self.query));
        self.answer = crate::calc::answer(&self.query);
        if self.answer.is_some() {
            results.clear();
        }
        let searching = !self.query.trim().is_empty();
        if self.view == View::Search {
            // El buscador empieza vacío y enseña pocas respuestas, las mejores.
            results.truncate(if searching { ROWS } else { 0 });
            self.grid = (1, ROWS);
        }
        if !searching {
            self.total = results.len();
        }
        self.results = results;
        self.selected = 0;
        self.marked = searching;
        self.page = 0;
        self.page_at.set_target(0.0, true);
        self.mark.iter_mut().for_each(|m| m.set_target(0.0, true));
        self.height.set_target(self.bar_height(), false);
        self.layer = None;
    }

    fn bar_height(&self) -> f32 {
        let rows = if self.query.trim().is_empty() { 0 } else { self.results.len().max(1) };
        if rows == 0 { BAR_H } else { BAR_H + rows as f32 * ROW_H + 14.0 }
    }

    pub fn page_size(&self) -> usize {
        (self.grid.0 * self.grid.1).max(1)
    }

    pub fn pages(&self) -> usize {
        self.results.len().div_ceil(self.page_size()).max(1)
    }

    /// Selecciona un resultado; el resaltado se desliza hasta él.
    pub fn select(&mut self, index: usize) -> bool {
        if self.results.is_empty() {
            return false;
        }
        let index = index.min(self.results.len() - 1);
        if self.marked && index == self.selected {
            return false;
        }
        let (cols, size) = (self.grid.0.max(1), self.page_size());
        // Al aparecer o al cambiar de página no viene de ningún sitio.
        let jump = !self.marked || index / size != self.page;
        self.selected = index;
        self.marked = true;
        self.page = index / size;
        self.page_at.set_target(self.page as f32, false);
        let slot = index % size;
        self.mark[0].set_target((slot % cols) as f32, jump);
        self.mark[1].set_target((slot / cols) as f32, jump);
        self.layer = None;
        true
    }

    /// El puntero pasa por una app del catálogo.
    pub fn hover(&mut self, app: usize) -> bool {
        self.results.iter().position(|&i| i == app).is_some_and(|at| self.select(at))
    }

    pub fn press(&mut self, app: Option<usize>) {
        self.pressed = app;
        self.layer = None;
    }

    pub fn show_page(&mut self, page: usize) {
        self.page = page.min(self.pages() - 1);
        self.selected = (self.page * self.page_size()).min(self.results.len().saturating_sub(1));
        self.marked = false;
        self.page_at.set_target(self.page as f32, false);
        self.layer = None;
    }

    pub fn turn_page(&mut self, forward: bool) {
        self.show_page(if forward { self.page + 1 } else { self.page.saturating_sub(1) });
    }

    pub fn key(&mut self, key: LauncherKey, catalog: &[AppEntry]) -> LauncherCommand {
        let cols = self.grid.0.max(1);
        let list = self.view == View::Search;
        match key {
            LauncherKey::Escape if !self.query.is_empty() => {
                self.query.clear();
                self.filter(catalog);
            }
            LauncherKey::Escape => return LauncherCommand::Close,
            LauncherKey::Enter => {
                return match (self.results.get(self.selected), &self.answer) {
                    (Some(&index), _) => LauncherCommand::Launch(index),
                    (None, Some(answer)) => LauncherCommand::Copy(answer.clone()),
                    (None, None) => LauncherCommand::None,
                };
            }
            LauncherKey::Text(text) => {
                let text: String = text.chars().filter(|c| !c.is_control()).collect();
                if text.is_empty() {
                    return LauncherCommand::None;
                }
                self.query.push_str(&text);
                self.filter(catalog);
            }
            LauncherKey::Backspace => {
                if self.query.pop().is_none() {
                    return LauncherCommand::None;
                }
                self.filter(catalog);
            }
            LauncherKey::Left | LauncherKey::Right if list => return LauncherCommand::None,
            // La primera flecha solo enseña dónde está la selección.
            LauncherKey::Left | LauncherKey::Right | LauncherKey::Up | LauncherKey::Down if !self.marked => {
                self.select(self.selected);
            }
            LauncherKey::Left => {
                self.select(self.selected.saturating_sub(1));
            }
            LauncherKey::Right => {
                self.select(self.selected + 1);
            }
            LauncherKey::Up => {
                self.select(self.selected.saturating_sub(cols));
            }
            LauncherKey::Down => {
                if self.selected + cols < self.results.len() {
                    self.select(self.selected + cols);
                }
            }
            LauncherKey::PageUp => self.turn_page(false),
            LauncherKey::PageDown => self.turn_page(true),
        }
        LauncherCommand::Redraw
    }

    /// Casilla de una app: icono, nombre y aire alrededor.
    fn tile(&self) -> (f32, f32) {
        match self.view {
            View::Full => (self.icon + 64.0, self.icon + 54.0),
            _ => (self.icon + 44.0, self.icon + 46.0),
        }
    }

    /// Columnas y filas que caben en la salida.
    fn grid_for(&self, output: (f32, f32)) -> (usize, usize) {
        let (tw, th) = self.tile();
        let fit = |space: f32, tile: f32, max: usize| (space / tile).floor().clamp(1.0, max as f32) as usize;
        match self.view {
            View::Search => (1, ROWS),
            View::Full => (
                fit(output.0 - 160.0, tw, 7),
                fit(output.1 - FIELD_TOP - FIELD_H - 48.0 - BOTTOM_SPACE, th, 5),
            ),
            View::Compact => (
                fit(output.0 - 60.0, tw, PANEL_GRID.0),
                fit(output.1 - 260.0 - FIELD_H, th, PANEL_GRID.1),
            ),
        }
    }

    /// Rectángulo que ocupa la caja en la salida, ya abierta del todo.
    fn frame(&self, output: (f32, f32), place: &Place) -> Rect {
        let (w, h) = output;
        match self.view {
            View::Full => Rect::new(0.0, 0.0, w, h),
            View::Search => {
                let bar = BAR_W.min(w - 40.0);
                Rect::new(((w - bar) * 0.5).round(), (h * 0.22).round(), bar, self.height.value.round())
            }
            View::Compact => {
                let (tw, th) = self.tile();
                let pw = self.grid.0 as f32 * tw + PANEL_PAD * 2.0;
                let ph = PANEL_PAD * 2.0 + FIELD_H + 14.0 + self.total.div_ceil(self.grid.0.max(1)).clamp(1, self.grid.1) as f32 * th + 22.0;
                let (x, y) = match place.mode {
                    DockMode::Lateral => (place.dock.x + place.dock.w + PANEL_GAP, (h - ph) * 0.5),
                    _ => ((w - pw) * 0.5, place.dock.y - PANEL_GAP - ph),
                };
                Rect::new(x.round(), y.max(8.0).round(), pw.round(), ph.round())
            }
        }
    }
}

/// Dónde está el dock, para salir junto a él.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub dock: Rect,
    pub mode: DockMode,
    /// Centro del botón Aplicaciones: de ahí nace la vista compacta.
    pub button: (f32, f32),
}

/// Colores según sea un panel del tema o la vista a pantalla completa, que
/// siempre es oscura porque oscurece el escritorio.
struct Ink {
    text: Color,
    muted: Color,
    accent: Color,
    field: Color,
    line: Color,
    mark: Color,
}

impl Ink {
    fn new(view: View, theme: &ThemeTokens) -> Self {
        if view == View::Full {
            return Self {
                text: Color::hex(0xf2f3ff),
                muted: Color::hex(0xa9aed8),
                accent: Color::hex(0xb8bcff),
                field: Color::WHITE.with_alpha(0.12),
                line: Color::WHITE.with_alpha(0.16),
                mark: Color::WHITE.with_alpha(0.13),
            };
        }
        let text: Color = theme.text.into();
        Self {
            text,
            muted: theme.muted.into(),
            accent: theme.accent_text.into(),
            field: text.with_alpha(0.07),
            line: theme.line.into(),
            mark: text.with_alpha(0.10),
        }
    }
}

fn style(size_px: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px, weight, display: false, color }
}

pub(crate) fn fit(text: &str, max: f32, s: TextStyle, painter: &mut dyn TextPainter) -> String {
    if painter.measure(text, s) <= max {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while chars.pop().is_some() {
        let candidate: String = chars.iter().collect::<String>() + "…";
        if painter.measure(&candidate, s) <= max {
            return candidate;
        }
    }
    String::from("…")
}

/// Lo que devuelve el dibujo: zonas pulsables y contorno del vidrio.
pub struct Drawn {
    pub hits: Vec<(Rect, LauncherHit)>,
    pub glass: (Rect, f32),
}

/// Icono dentro de su zona pulsable, para levantarlo al arrastrar.
pub fn icon_in(state: &LauncherState, tile: Rect) -> Rect {
    if state.view == View::Search {
        return Rect::new(tile.x + 10.0, tile.y + (tile.h - 34.0) * 0.5, 34.0, 34.0);
    }
    Rect::new(tile.x + (tile.w - state.icon) * 0.5, tile.y + 12.0, state.icon, state.icon)
}

/// Dibuja la caja. `faded` indica que de la opacidad se ocupa el compositor.
pub fn draw(
    canvas: &mut Canvas,
    state: &mut LauncherState,
    catalog: &[AppEntry],
    theme: &ThemeTokens,
    place: &Place,
    faded: bool,
    text: &mut dyn TextPainter,
) -> Drawn {
    let output = (canvas.width as f32, canvas.height as f32);
    state.grid = state.grid_for(output);
    state.page = state.page.min(state.pages() - 1);
    let frame = state.frame(output, place);
    let t = state.progress.value;
    let alpha = if faded { 1.0 } else { state.opacity() };
    let full = state.view == View::Full;
    let ink = Ink::new(state.view, theme);
    if full {
        let shade = Color::new(10.0 / 255.0, 12.0 / 255.0, 32.0 / 255.0, 1.0);
        canvas.fill_rect_vgradient(frame, &[(0.0, shade.with_alpha(0.62 * alpha)), (1.0, shade.with_alpha(0.5 * alpha))]);
    }
    let settled = t >= 0.999 && state.open;
    if full && settled {
        // Quieta se dibuja directamente, sin guardar otra pantalla en memoria.
        state.layer = None;
        let hits = content(canvas, state, catalog, &ink, frame, text);
        return Drawn { hits, glass: (frame, 0.0) };
    }
    let local = Rect::new(0.0, 0.0, frame.w, frame.h);
    let (layer, local_hits) = match state.layer.take() {
        Some(kept) if (kept.0.width, kept.0.height) == (frame.w as usize, frame.h as usize) && !settled => kept,
        _ => {
            let mut layer = Canvas::new(frame.w as usize, frame.h as usize);
            if !full {
                layer.fill_rounded(local, RADIUS, theme.surface.into());
                layer.inset_highlight(local, RADIUS, theme.hi.into());
            }
            let hits = content(&mut layer, state, catalog, &ink, local, text);
            if !full {
                // Las páginas que se deslizan no se salen del panel.
                layer.mask_rounded(local, RADIUS, 1.0);
                layer.stroke_rounded(local, RADIUS, 1.0, theme.edge.into());
            }
            (layer, hits)
        }
    };
    // Nace del botón del dock, o se acerca un poco si ocupa el centro.
    let (from, anchor) = match state.view {
        View::Full => (0.95, (frame.w * 0.5, frame.h * 0.45)),
        View::Search => (0.97, (frame.w * 0.5, 0.0)),
        View::Compact => (
            0.82,
            (place.button.0.clamp(frame.x, frame.x + frame.w) - frame.x, place.button.1.clamp(frame.y, frame.y + frame.h) - frame.y),
        ),
    };
    let scale = from + (1.0 - from) * t;
    let shown = Rect::new(
        frame.x + anchor.0 * (1.0 - scale),
        frame.y + anchor.1 * (1.0 - scale),
        frame.w * scale,
        frame.h * scale,
    );
    let radius = if full { 0.0 } else { RADIUS * scale };
    if !full {
        canvas.drop_shadow(
            shown,
            radius,
            Shadow { offset_x: 0.0, offset_y: 24.0, blur: 56.0, spread: -18.0, color: Color::new(0.03, 0.04, 0.16, 0.55 * alpha) },
        );
    }
    canvas.draw_canvas_scaled(&layer, shown, alpha);
    // Al cerrarse ya no se puede pulsar nada.
    let at_screen = |(r, hit): &(Rect, LauncherHit)| (Rect::new(r.x + frame.x, r.y + frame.y, r.w, r.h), hit.clone());
    let hits = if state.open { local_hits.iter().map(at_screen).collect() } else { Vec::new() };
    if !settled {
        state.layer = Some((layer, local_hits));
    }
    Drawn { hits, glass: if full { (frame, 0.0) } else { (shown, radius) } }
}

/// Campo de búsqueda: lupa, texto o sugerencia, y cursor.
fn search_field(canvas: &mut Canvas, state: &LauncherState, ink: &Ink, field: Rect, size: f32, text: &mut dyn TextPainter) {
    let glyph = size + 3.0;
    crate::icon::draw(canvas, "Search", Rect::new(field.x + 14.0, field.y + (field.h - glyph) * 0.5, glyph, glyph), 2.0, ink.muted);
    let x = field.x + 14.0 + glyph + 12.0;
    let baseline = field.y + field.h * 0.5 + size * 0.35;
    let typed = style(size, 500.0, ink.text);
    let caret = if state.query.is_empty() {
        text.draw(canvas, x, baseline, tr("Buscar aplicaciones"), style(size, 450.0, ink.muted));
        x
    } else {
        // Si no cabe se ve el final, que es lo que se está escribiendo.
        let mut shown = state.query.as_str();
        while text.measure(shown, typed) > field.x + field.w - x - 16.0 {
            let mut chars = shown.chars();
            chars.next();
            shown = chars.as_str();
        }
        x + text.draw(canvas, x, baseline, shown, typed) + 1.0
    };
    canvas.fill_rounded(Rect::new(caret, field.y + (field.h - size * 1.3) * 0.5, 1.6, size * 1.3), 0.8, ink.accent);
}

fn content(
    canvas: &mut Canvas,
    state: &LauncherState,
    catalog: &[AppEntry],
    ink: &Ink,
    frame: Rect,
    text: &mut dyn TextPainter,
) -> Vec<(Rect, LauncherHit)> {
    if state.view == View::Search {
        return search_list(canvas, state, catalog, ink, frame, text);
    }
    let full = state.view == View::Full;
    let (cols, rows) = state.grid;
    let (tw, th) = state.tile();
    let field = if full {
        let w = (frame.w - 80.0).min(520.0);
        Rect::new((frame.w - w) * 0.5, FIELD_TOP, w, FIELD_H)
    } else {
        Rect::new(frame.x + PANEL_PAD, frame.y + PANEL_PAD, frame.w - PANEL_PAD * 2.0, FIELD_H)
    };
    canvas.fill_rounded(field, 14.0, ink.field);
    if full {
        canvas.stroke_rounded(field, 14.0, 1.0, ink.line);
    }
    search_field(canvas, state, ink, field, 15.0, text);
    let top = field.y + FIELD_H + if full { 40.0 } else { 14.0 };
    let mut hits = Vec::new();
    if let Some(answer) = &state.answer {
        let row = Rect::new(field.x, top, field.w, ROW_H + 20.0);
        answer_row(canvas, state, answer, ink, row, text);
        hits.push((row, LauncherHit::Answer));
    } else if state.results.is_empty() {
        no_results(canvas, state, ink, frame.x + frame.w * 0.5, top + 60.0, text);
    }
    let size = state.page_size();
    // Con una sola página y pocas apps, la fila queda centrada.
    let used = if full { cols.min(state.results.len().max(1)) } else { cols };
    let left = frame.x + (frame.w - used as f32 * tw) * 0.5;
    let at = state.page_at.value;
    for page in (at.floor().max(0.0) as usize)..=(at.ceil().max(0.0) as usize) {
        let shift = (page as f32 - at) * frame.w;
        let here = page == state.page;
        if here && state.marked && !state.results.is_empty() {
            let mark = Rect::new(left + shift + state.mark[0].value * tw + 5.0, top + state.mark[1].value * th, tw - 10.0, th - 6.0);
            canvas.fill_rounded(mark, 16.0, ink.mark);
        }
        for (slot, &index) in state.results.iter().skip(page * size).take(size).enumerate() {
            let app = &catalog[index];
            let tile = Rect::new(left + shift + (slot % cols) as f32 * tw, top + (slot / cols) as f32 * th, tw, th);
            if tile.x + tw < frame.x || tile.x > frame.x + frame.w {
                continue;
            }
            app_icon(canvas, state, index, app, icon_in(state, tile), text);
            let s = style(12.5, 500.0, ink.text);
            let name = fit(&app.name, tw - 14.0, s, text);
            let w = text.measure(&name, s);
            text.draw(canvas, tile.x + (tw - w) * 0.5, tile.y + 12.0 + state.icon + 21.0, &name, s);
            if here {
                hits.push((tile, LauncherHit::App(index)));
            }
        }
    }
    let pages = state.pages();
    if pages > 1 {
        let y = top + rows as f32 * th + if full { 16.0 } else { 8.0 };
        for page in 0..pages {
            let cx = frame.x + frame.w * 0.5 + (page as f32 - (pages - 1) as f32 * 0.5) * 16.0;
            // El punto activo pasa de uno a otro según se desliza la página.
            let near = (1.0 - (page as f32 - at).abs()).clamp(0.0, 1.0);
            canvas.fill_circle(cx, y, 3.0 + near * 0.6, ink.text.with_alpha(0.3 + 0.6 * near));
            hits.push((Rect::new(cx - 8.0, y - 8.0, 16.0, 16.0), LauncherHit::Page(page)));
        }
    }
    if !full {
        hits.push((frame, LauncherHit::Inside));
    }
    hits
}

/// Icono de una app: se hunde al pulsarlo y deja su sombra mientras se arrastra.
fn app_icon(canvas: &mut Canvas, state: &LauncherState, index: usize, app: &AppEntry, icon: Rect, text: &mut dyn TextPainter) {
    if state.lifted == Some(index) {
        let mut layer = Canvas::new(icon.w as usize, icon.h as usize);
        draw_app_icon(&mut layer, Rect::new(0.0, 0.0, icon.w, icon.h), &app.id, &app.name, text);
        canvas.draw_canvas_scaled(&layer, icon, 0.3);
        return;
    }
    let inset = if state.pressed == Some(index) { (icon.w * 0.04).round() } else { 0.0 };
    let icon = Rect::new(icon.x + inset, icon.y + inset, icon.w - inset * 2.0, icon.h - inset * 2.0);
    draw_app_icon(canvas, icon, &app.id, &app.name, text);
}

fn no_results(canvas: &mut Canvas, state: &LauncherState, ink: &Ink, cx: f32, y: f32, text: &mut dyn TextPainter) {
    let s = style(14.0, 500.0, ink.muted);
    let message = trf("Sin resultados para «{}»", &[&state.query]);
    let w = text.measure(&message, s);
    text.draw(canvas, cx - w * 0.5, y, &message, s);
}

/// Resultado de una cuenta, resaltado: Intro o un clic lo copian.
fn answer_row(canvas: &mut Canvas, state: &LauncherState, answer: &str, ink: &Ink, row: Rect, text: &mut dyn TextPainter) {
    canvas.fill_rounded(row, 12.0, ink.mark);
    let side = (row.h - 16.0).min(state.icon).min(34.0);
    let icon = Rect::new(row.x + 10.0, row.y + (row.h - side) * 0.5, side, side);
    draw_app_icon(canvas, icon, "calculadora", tr("Calculadora"), text);
    let x = icon.x + side + 14.0;
    let big = style(20.0, 650.0, ink.text);
    let shown = fit(&format!("= {answer}"), row.w - (x - row.x) - 150.0, big, text);
    text.draw(canvas, x, row.y + row.h * 0.5 + 7.0, &shown, big);
    let hint = style(12.5, 450.0, ink.muted);
    let label = tr("Intro para copiar");
    let w = text.measure(label, hint);
    text.draw(canvas, row.x + row.w - 14.0 - w, row.y + row.h * 0.5 + 4.5, label, hint);
}

/// Buscador: campo grande y, debajo, las mejores coincidencias.
fn search_list(
    canvas: &mut Canvas,
    state: &LauncherState,
    catalog: &[AppEntry],
    ink: &Ink,
    frame: Rect,
    text: &mut dyn TextPainter,
) -> Vec<(Rect, LauncherHit)> {
    search_field(canvas, state, ink, Rect::new(frame.x + 6.0, frame.y, frame.w - 12.0, BAR_H), 20.0, text);
    let mut hits = Vec::new();
    if frame.h > BAR_H + 1.0 {
        canvas.fill_rect(Rect::new(frame.x, frame.y + BAR_H - 1.0, frame.w, 1.0), ink.line);
    }
    let top = frame.y + BAR_H + 7.0;
    if let Some(answer) = &state.answer {
        let row = Rect::new(frame.x + 8.0, top, frame.w - 16.0, ROW_H);
        answer_row(canvas, state, answer, ink, row, text);
        hits.push((row, LauncherHit::Answer));
    } else if state.results.is_empty() && !state.query.trim().is_empty() {
        no_results(canvas, state, ink, frame.x + frame.w * 0.5, top + 30.0, text);
    }
    if state.marked && !state.results.is_empty() {
        let mark = Rect::new(frame.x + 8.0, top + state.mark[1].value * ROW_H, frame.w - 16.0, ROW_H);
        canvas.fill_rounded(mark, 12.0, ink.mark);
    }
    for (row, &index) in state.results.iter().enumerate() {
        let app = &catalog[index];
        let tile = Rect::new(frame.x + 8.0, top + row as f32 * ROW_H, frame.w - 16.0, ROW_H);
        if tile.y + 10.0 > frame.y + frame.h {
            break;
        }
        app_icon(canvas, state, index, app, icon_in(state, tile), text);
        let x = tile.x + 58.0;
        let s = style(15.0, 500.0, ink.text);
        let name = fit(&app.name, tile.w - 80.0, s, text);
        let name_w = text.draw(canvas, x, tile.y + ROW_H * 0.5 + 5.0, &name, s);
        // Para qué sirve, a la derecha y más discreto.
        let hint = style(12.5, 450.0, ink.muted);
        let room = tile.w - 58.0 - name_w - 40.0;
        if !app.generic.is_empty() && app.generic != app.name && room > 60.0 {
            let shown = fit(&app.generic, room, hint, text);
            let w = text.measure(&shown, hint);
            text.draw(canvas, tile.x + tile.w - 14.0 - w, tile.y + ROW_H * 0.5 + 4.5, &shown, hint);
        }
        hits.push((tile, LauncherHit::App(index)));
    }
    hits.push((frame, LauncherHit::Inside));
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<AppEntry> {
        ["Archivos", "Navegador", "Terminal", "Editor de texto", "Calculadora", "Música"]
            .iter()
            .map(|name| AppEntry {
                id: crate::apps::normalize(name),
                desktop_id: name.to_string(),
                name: name.to_string(),
                generic: String::new(),
                keywords: String::new(),
                exec: vec!["true".into()],
                wm_class: None,
                icon: None,
            })
            .collect()
    }

    #[test]
    fn escribir_filtra_y_intro_abre() {
        let catalog = catalog();
        let mut l = LauncherState::default();
        l.open(View::Full, &catalog, true);
        l.grid = (3, 2);
        assert_eq!(l.results.len(), 6);
        l.key(LauncherKey::Text("mus".into()), &catalog);
        assert_eq!(l.results, [5]);
        assert_eq!(l.key(LauncherKey::Enter, &catalog), LauncherCommand::Launch(5));
        // Escape primero borra la búsqueda y después cierra.
        assert_eq!(l.key(LauncherKey::Escape, &catalog), LauncherCommand::Redraw);
        assert!(l.query.is_empty() && l.results.len() == 6);
        assert_eq!(l.key(LauncherKey::Escape, &catalog), LauncherCommand::Close);
    }

    #[test]
    fn el_buscador_resuelve_cuentas_y_las_copia() {
        let _lock = crate::i18n::test_lock();
        crate::i18n::set("es");
        let catalog = catalog();
        let mut l = LauncherState::default();
        l.open(View::Search, &catalog, true);
        l.key(LauncherKey::Text("12*3+0,5".into()), &catalog);
        assert_eq!(l.answer.as_deref(), Some("36,5"));
        assert!(l.results.is_empty());
        assert_eq!(l.key(LauncherKey::Enter, &catalog), LauncherCommand::Copy("36,5".into()));
        // Mientras se escribe una cuenta incompleta no hay respuesta.
        l.key(LauncherKey::Text("*".into()), &catalog);
        assert_eq!(l.answer, None);
        // Con letras vuelve a buscar apps.
        l.key(LauncherKey::Escape, &catalog);
        l.key(LauncherKey::Text("calc".into()), &catalog);
        assert_eq!((l.answer.as_ref(), l.results.as_slice()), (None, &[4][..]));
    }

    #[test]
    fn flechas_y_paginas() {
        let catalog = catalog();
        let mut l = LauncherState::default();
        l.open(View::Full, &catalog, true);
        l.grid = (2, 2);
        assert_eq!(l.pages(), 2);
        // La primera flecha enseña la selección; las siguientes la mueven.
        assert!(!l.marked);
        l.key(LauncherKey::Down, &catalog);
        assert_eq!((l.selected, l.marked), (0, true));
        l.key(LauncherKey::Down, &catalog);
        assert_eq!(l.selected, 2);
        l.key(LauncherKey::Down, &catalog);
        assert_eq!((l.selected, l.page), (4, 1));
        l.key(LauncherKey::Left, &catalog);
        assert_eq!((l.selected, l.page), (3, 0));
        l.turn_page(true);
        assert_eq!((l.selected, l.page), (4, 1));
        l.key(LauncherKey::Text("zzz".into()), &catalog);
        assert!(l.results.is_empty());
        assert_eq!(l.key(LauncherKey::Enter, &catalog), LauncherCommand::None);
    }

    #[test]
    fn cuadricula_segun_la_salida() {
        let grid = |view, icon, output| LauncherState { view, icon, ..Default::default() }.grid_for(output);
        assert_eq!(grid(View::Full, 64.0, (1920.0, 1080.0)), (7, 5));
        assert_eq!(grid(View::Full, 64.0, (1280.0, 800.0)), (7, 4));
        assert_eq!(grid(View::Full, 80.0, (1280.0, 800.0)), (7, 3));
        assert_eq!(grid(View::Compact, 64.0, (1280.0, 800.0)), (5, 4));
        assert_eq!(grid(View::Compact, 80.0, (1280.0, 800.0)), (5, 3));
    }

    fn place() -> Place {
        Place { dock: Rect::new(400.0, 724.0, 480.0, 64.0), mode: DockMode::Floating, button: (840.0, 756.0) }
    }

    fn paint(l: &mut LauncherState, catalog: &[AppEntry]) -> Drawn {
        let theme = cairn_theme::colors::theme_vars(
            cairn_theme::colors::ThemeMode::Dark,
            cairn_theme::colors::Accent::Indigo,
            50,
            true,
        );
        draw(&mut Canvas::new(1280, 800), l, catalog, &theme, &place(), true, &mut crate::desktop_render::NoText)
    }

    #[test]
    fn cada_vista_queda_dentro_de_la_pantalla_y_sobre_el_dock() {
        let catalog = catalog();
        for (view, icon) in [(View::Full, 64.0), (View::Compact, 48.0), (View::Compact, 80.0), (View::Search, 64.0)] {
            let mut l = LauncherState { icon, ..Default::default() };
            l.open(view, &catalog, true);
            if view == View::Search {
                assert!(l.results.is_empty(), "el buscador empieza vacío");
                l.key(LauncherKey::Text("a".into()), &catalog);
                while l.tick(1.0 / 60.0, false) {}
            }
            let drawn = paint(&mut l, &catalog);
            assert!(drawn.hits.iter().filter(|h| matches!(h.1, LauncherHit::App(_))).count() >= 5, "{view:?}");
            let (glass, _) = drawn.glass;
            for (r, hit) in &drawn.hits {
                assert!(r.x >= glass.x && r.x + r.w <= glass.x + glass.w && r.y + r.h <= glass.y + glass.h, "{view:?} {hit:?} {r:?}");
            }
            if view != View::Full {
                assert!(glass.y > 48.0 && glass.y + glass.h < place().dock.y, "{view:?} {glass:?}");
            }
        }
    }

    #[test]
    fn entra_y_sale_de_forma_continua() {
        let catalog = catalog();
        let mut l = LauncherState::default();
        l.open(View::Compact, &catalog, false);
        assert!(l.visible() && l.opacity() == 0.0);
        let mut last = 0.0;
        while l.tick(1.0 / 60.0, false) {
            paint(&mut l, &catalog);
            assert!((l.opacity() - last).abs() < 0.25, "sin saltos");
            last = l.opacity();
        }
        assert_eq!(l.opacity(), 1.0);
        // Al cerrar sigue a la vista, sin zonas que pulsar, hasta desvanecerse.
        l.close(false);
        l.tick(1.0 / 60.0, false);
        assert!(l.visible() && paint(&mut l, &catalog).hits.is_empty());
        let frames = (0..200).take_while(|_| l.tick(1.0 / 60.0, false)).count();
        assert!(!l.visible() && frames < 40, "{frames}");
        assert!(l.layer.is_none(), "no guarda la imagen tras cerrarse");
        // Sin animaciones es inmediato.
        l.open(View::Full, &catalog, true);
        assert_eq!(l.opacity(), 1.0);
        l.close(true);
        assert!(!l.visible());
    }
}
