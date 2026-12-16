//! Lanzador de aplicaciones: todas las apps instaladas en una cuadrícula a
//! pantalla completa sobre el escritorio desenfocado, con buscador.
//!
//! Se abre con el botón Aplicaciones del dock. Teclado: escribir filtra (sin
//! tildes ni mayúsculas), flechas mueven la selección, Intro abre, Escape
//! cierra. La rueda o RePág/AvPág cambian de página. Clic derecho en una app:
//! añadirla al dock o quitarla.

use crate::i18n::{tr, trf};
use crate::apps::AppEntry;
use crate::desktop_render::{TextPainter, TextStyle, draw_app_icon};
use crate::paint::{Canvas, Color, Rect};

const FIELD_H: f32 = 44.0;
const FIELD_TOP: f32 = 64.0;
const TILE_W: f32 = 128.0;
const TILE_H: f32 = 118.0;
const ICON: f32 = 64.0;
/// Margen inferior que se deja libre para el dock.
const BOTTOM_SPACE: f32 = 120.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherHit {
    /// Índice dentro del catálogo.
    App(usize),
    Page(usize),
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
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct LauncherState {
    pub open: bool,
    pub query: String,
    /// Posición seleccionada dentro de los resultados.
    pub selected: usize,
    pub page: usize,
    /// Índices del catálogo que coinciden con la búsqueda, ya ordenados.
    pub results: Vec<usize>,
    /// Columnas y filas de la última composición (para las flechas).
    pub grid: (usize, usize),
}

impl LauncherState {
    pub fn open(&mut self, catalog: &[AppEntry]) {
        self.open = true;
        self.query.clear();
        self.page = 0;
        self.filter(catalog);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
    }

    pub fn filter(&mut self, catalog: &[AppEntry]) {
        let mut results: Vec<usize> = (0..catalog.len())
            .filter(|&i| catalog[i].matches(&self.query))
            .collect();
        results.sort_by_key(|&i| catalog[i].rank(&self.query));
        self.results = results;
        self.selected = 0;
        self.page = 0;
    }

    pub fn page_size(&self) -> usize {
        (self.grid.0 * self.grid.1).max(1)
    }

    pub fn pages(&self) -> usize {
        self.results.len().div_ceil(self.page_size()).max(1)
    }

    fn select(&mut self, index: usize) {
        if self.results.is_empty() {
            return;
        }
        self.selected = index.min(self.results.len() - 1);
        self.page = self.selected / self.page_size();
    }

    pub fn turn_page(&mut self, forward: bool) {
        let pages = self.pages();
        self.page = if forward { (self.page + 1).min(pages - 1) } else { self.page.saturating_sub(1) };
        self.selected = (self.page * self.page_size()).min(self.results.len().saturating_sub(1));
    }

    pub fn key(&mut self, key: LauncherKey, catalog: &[AppEntry]) -> LauncherCommand {
        let cols = self.grid.0.max(1);
        match key {
            LauncherKey::Escape if !self.query.is_empty() => {
                self.query.clear();
                self.filter(catalog);
            }
            LauncherKey::Escape => return LauncherCommand::Close,
            LauncherKey::Enter => {
                return match self.results.get(self.selected) {
                    Some(&index) => LauncherCommand::Launch(index),
                    None => LauncherCommand::None,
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
            LauncherKey::Left => self.select(self.selected.saturating_sub(1)),
            LauncherKey::Right => self.select(self.selected + 1),
            LauncherKey::Up => self.select(self.selected.saturating_sub(cols)),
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

    /// Columnas y filas que caben en la salida.
    pub fn grid_for(output: (f32, f32)) -> (usize, usize) {
        let cols = ((output.0 - 160.0) / TILE_W).floor().clamp(1.0, 7.0) as usize;
        let rows = ((output.1 - FIELD_TOP - FIELD_H - 48.0 - BOTTOM_SPACE) / TILE_H)
            .floor()
            .clamp(1.0, 5.0) as usize;
        (cols, rows)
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

/// Dibuja el lanzador y devuelve sus zonas pulsables.
pub fn draw(
    canvas: &mut Canvas,
    state: &mut LauncherState,
    catalog: &[AppEntry],
    pinned: &[String],
    text: &mut dyn TextPainter,
) -> Vec<(Rect, LauncherHit)> {
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let mut hits = Vec::new();
    canvas.fill_rect_vgradient(
        Rect::new(0.0, 0.0, w, h),
        &[(0.0, Color::new(10.0 / 255.0, 12.0 / 255.0, 32.0 / 255.0, 0.62)), (1.0, Color::new(10.0 / 255.0, 12.0 / 255.0, 32.0 / 255.0, 0.5))],
    );
    state.grid = LauncherState::grid_for((w, h));

    // Buscador.
    let field_w = (w - 80.0).min(520.0);
    let field = Rect::new((w - field_w) * 0.5, FIELD_TOP, field_w, FIELD_H);
    canvas.fill_rounded(field, 14.0, Color::WHITE.with_alpha(0.12));
    canvas.stroke_rounded(field, 14.0, 1.0, Color::WHITE.with_alpha(0.2));
    crate::icon::draw(
        canvas,
        "Search",
        Rect::new(field.x + 14.0, field.y + 13.0, 18.0, 18.0),
        2.0,
        Color::hex(0x9aa0d6),
    );
    let input = style(15.0, 500.0, Color::hex(0xf2f3ff));
    let tx = field.x + 44.0;
    let baseline = field.y + 28.0;
    let caret_x = if state.query.is_empty() {
        let hint = style(15.0, 450.0, Color::hex(0x9aa0d6));
        text.draw(canvas, tx, baseline, tr("Buscar aplicaciones"), hint);
        tx
    } else {
        let shown = fit(&state.query, field.w - 60.0, input, text);
        tx + text.draw(canvas, tx, baseline, &shown, input)
    };
    canvas.fill_rounded(Rect::new(caret_x + 1.0, field.y + 12.0, 1.6, 20.0), 0.8, Color::hex(0xb8bcff));

    // Cuadrícula de la página actual.
    let (cols, rows) = state.grid;
    let per_page = cols * rows;
    let grid_w = cols as f32 * TILE_W;
    let x0 = (w - grid_w) * 0.5;
    let y0 = field.y + FIELD_H + 40.0;
    if state.results.is_empty() {
        let s = style(14.0, 500.0, Color::hex(0x9aa0d6));
        let message = trf("Sin resultados para «{}»", &[&state.query]);
        let mw = text.measure(&message, s);
        text.draw(canvas, (w - mw) * 0.5, y0 + 60.0, &message, s);
        return hits;
    }
    let start = state.page * per_page;
    for (slot, &index) in state.results.iter().skip(start).take(per_page).enumerate() {
        let app = &catalog[index];
        let (col, row) = ((slot % cols) as f32, (slot / cols) as f32);
        let tile = Rect::new(x0 + col * TILE_W, y0 + row * TILE_H, TILE_W, TILE_H);
        if start + slot == state.selected {
            canvas.fill_rounded(
                Rect::new(tile.x + 8.0, tile.y, tile.w - 16.0, tile.h - 8.0),
                18.0,
                Color::WHITE.with_alpha(0.12),
            );
        }
        let icon = Rect::new(tile.x + (TILE_W - ICON) * 0.5, tile.y + 12.0, ICON, ICON);
        draw_app_icon(canvas, icon, &app.id, &app.name, text);
        if pinned.contains(&app.id) {
            canvas.fill_circle(icon.x + ICON - 4.0, icon.y + 4.0, 5.0, Color::hex(0x0e102c));
            canvas.fill_circle(icon.x + ICON - 4.0, icon.y + 4.0, 3.5, Color::hex(0xb8bcff));
        }
        let s = style(12.5, 500.0, Color::hex(0xf2f3ff));
        let name = fit(&app.name, TILE_W - 16.0, s, text);
        let nw = text.measure(&name, s);
        text.draw(canvas, tile.x + (TILE_W - nw) * 0.5, tile.y + 12.0 + ICON + 22.0, &name, s);
        hits.push((tile, LauncherHit::App(index)));
    }

    // Puntos de página.
    let pages = state.pages();
    if pages > 1 {
        let y = y0 + rows as f32 * TILE_H + 16.0;
        let total = pages as f32 * 16.0;
        for page in 0..pages {
            let cx = (w - total) * 0.5 + page as f32 * 16.0 + 8.0;
            let on = page == state.page;
            canvas.fill_circle(cx, y, 3.5, Color::WHITE.with_alpha(if on { 0.9 } else { 0.35 }));
            hits.push((Rect::new(cx - 8.0, y - 8.0, 16.0, 16.0), LauncherHit::Page(page)));
        }
    }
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
        l.open(&catalog);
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
    fn flechas_y_paginas() {
        let catalog = catalog();
        let mut l = LauncherState::default();
        l.open(&catalog);
        l.grid = (2, 2);
        assert_eq!(l.pages(), 2);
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
        assert_eq!(LauncherState::grid_for((1920.0, 1080.0)), (7, 5));
        assert_eq!(LauncherState::grid_for((1280.0, 800.0)), (7, 4));
    }
}
