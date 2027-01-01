//! Ventana de Juegos: el último jugado en grande, listo para seguir, y debajo
//! las portadas de todos. Se maneja igual con el ratón que con las flechas.
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use super::shelf::{Kind, Shelf};
use super::{Game, Places, Source};
use crate::app_window::{AppUi, Cursor, Key};
use crate::apps::{AppEntry, normalize};
use crate::desktop_render::TextPainter;
use crate::file_dialog::{primary, secondary};
use crate::i18n::{tr, trf};
use crate::icon;
use crate::paint::{Canvas, Color, Rect, Shadow};
use crate::preferences::Desktop;
use crate::settings::{Kit, P, ellipsis, style};

pub const APP_ID: &str = "org.cairnos.Games";
const HEAD_H: f32 = 60.;
const PAD: f32 = 24.;
const GAP: f32 = 20.;
/// Bajo la portada: nombre y cuándo se jugó.
const LABEL_H: f32 = 46.;
const ROW_H: f32 = 52.;
/// Lo que un juego tarda en dar señales: mientras, el botón dice que está abriendo.
const OPENING: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, PartialEq)]
enum Hit {
    Search,
    ClearSearch,
    Filter(Option<Source>),
    Add,
    /// El modo consola.
    Console,
    Play(String),
    More(String),
    Card(usize),
    Menu(usize),
    Row(usize),
    Undo,
    CloseSheet,
    Store,
    /// Tapa lo de debajo sin hacer nada.
    Block,
}

#[derive(Debug, Clone, PartialEq)]
enum Act {
    Play(String),
    Folder(PathBuf),
    NotGame(String),
}

struct Menu {
    at: (f32, f32),
    items: Vec<(&'static str, &'static str, Act)>,
}

/// Hoja «Añadir un juego»: apps que no se declaran juego y las que se quitaron.
struct Sheet {
    rows: Vec<(String, String, bool)>,
    query: String,
    scroll: f32,
    max: f32,
}

pub struct Games {
    places: Places,
    prefs: Desktop,
    stamp: Option<SystemTime>,
    read_at: Option<SystemTime>,
    all: Vec<Game>,
    /// Los que pasan el filtro y la búsqueda, por orden.
    shown: Vec<usize>,
    filter: Option<Source>,
    query: String,
    searching: bool,
    selected: String,
    /// El foco está en las portadas y no en el juego grande.
    in_grid: bool,
    columns: usize,
    scroll: f32,
    target: f32,
    max: f32,
    /// Alto a la vista y sitio de cada portada, para desplazarse hasta ella.
    view_h: f32,
    cards: Vec<(f32, f32)>,
    /// Cuánto se levanta cada portada (0 a 1).
    lift: HashMap<String, f32>,
    /// Juego que se va del cuadro grande y cuánto ha entrado el nuevo.
    leaving: Option<String>,
    entering: f32,
    shelf: Shelf,
    widgets: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    menu: Option<Menu>,
    sheet: Option<Sheet>,
    toast: Option<(String, Option<String>, Instant)>,
    opening: Option<(String, Instant)>,
    checked: Instant,
    ticked: Instant,
    dirty: bool,
    closed: bool,
}

/// «Hace 2 h», «ayer, 21:10», «12 dic 2026» o nada si no se ha jugado.
pub(crate) fn last_time(at: u64, clock_24h: bool) -> Option<String> {
    let now = crate::clock::now_ms() / 1000;
    match at {
        0 => None,
        _ if now.saturating_sub(at) < 6 * 3600 => Some(crate::clipboard::relative_time(at * 1000, now * 1000)),
        _ => Some(crate::explorer::when(Some(SystemTime::UNIX_EPOCH + Duration::from_secs(at)), clock_24h)),
    }
}

/// Acerca `value` a `goal` sin pasarse, igual de rápido a cualquier ritmo.
pub(crate) fn approach(value: &mut f32, goal: f32, dt: f32, speed: f32) -> bool {
    if (*value - goal).abs() < 0.004 * goal.abs().max(1.) {
        let moved = *value != goal;
        *value = goal;
        return moved;
    }
    *value += (goal - *value) * (1. - (-speed * dt).exp());
    true
}

impl Games {
    pub fn new(places: Places, prefs: Desktop) -> Self {
        let mut ui = Self {
            places, prefs, stamp: crate::preferences::stamp(), read_at: None, all: Vec::new(), shown: Vec::new(), filter: None,
            query: String::new(), searching: false, selected: String::new(), in_grid: false, columns: 1, scroll: 0., target: 0., max: 0.,
            view_h: 0., cards: Vec::new(), lift: HashMap::new(), leaving: None, entering: 1., shelf: Shelf::new(), widgets: Vec::new(),
            hover: None, menu: None, sheet: None, toast: None, opening: None, checked: Instant::now(), ticked: Instant::now(),
            dirty: true, closed: false,
        };
        ui.reload();
        ui
    }

    fn reload(&mut self) {
        self.read_at = std::fs::metadata(self.places.library()).and_then(|m| m.modified()).ok();
        self.all = super::library(&self.places);
        self.shelf.forget();
        self.arrange();
    }

    fn visible(&self) -> impl Iterator<Item = &Game> {
        self.all.iter().filter(|g| !g.hidden)
    }

    /// Tiendas con algún juego: con una sola no hace falta filtrar.
    fn sources(&self) -> Vec<Source> {
        Source::ALL.into_iter().filter(|s| self.visible().any(|g| g.source == *s)).collect()
    }

    fn arrange(&mut self) {
        if self.filter.is_some_and(|f| !self.sources().contains(&f)) {
            self.filter = None;
        }
        let words = normalize(self.query.trim());
        self.shown = (0..self.all.len())
            .filter(|i| {
                let g = &self.all[*i];
                let name = normalize(&g.name);
                !g.hidden && self.filter.is_none_or(|f| g.source == f) && words.split_whitespace().all(|w| name.contains(w))
            })
            .collect();
        if !self.shown.iter().any(|i| self.all[*i].id == self.selected) {
            self.selected = self.shown.first().map(|i| self.all[*i].id.clone()).unwrap_or_default();
            self.in_grid = false;
            self.leaving = None;
            self.entering = 1.;
        }
        self.dirty = true;
    }

    fn game(&self, id: &str) -> Option<&Game> {
        self.all.iter().find(|g| g.id == id)
    }

    fn position(&self) -> usize {
        self.shown.iter().position(|i| self.all[*i].id == self.selected).unwrap_or(0)
    }

    fn select(&mut self, index: usize) {
        let Some(id) = self.shown.get(index).map(|i| self.all[*i].id.clone()) else { return };
        if id != self.selected {
            self.leaving = Some(std::mem::replace(&mut self.selected, id));
            self.entering = if self.prefs.reduced_motion { 1. } else { 0. };
        }
        self.dirty = true;
    }

    fn reveal(&mut self) {
        if !self.in_grid {
            self.target = 0.;
        } else if let Some((top, height)) = self.cards.get(self.position()) {
            self.target = self.target.clamp((top + height + 12. - self.view_h).max(0.), (top - 12.).max(0.)).min(self.max);
        }
        self.dirty = true;
    }

    fn play(&mut self, id: &str) {
        if self.opening.as_ref().is_some_and(|(o, at)| o == id && at.elapsed() < OPENING) {
            return;
        }
        let Some(game) = self.game(id).cloned() else { return };
        let args: Vec<OsString> = game.exec.iter().map(OsString::from).collect();
        match crate::launch::run_args(&game.id, &args) {
            Ok(_) => {
                super::note_played(&self.places, id);
                self.opening = Some((id.to_string(), Instant::now()));
            }
            Err(e) => {
                eprintln!("cairn-games: {e}");
                self.toast = Some((trf("No se pudo abrir {}", &[&game.name]), None, Instant::now()));
            }
        }
        self.dirty = true;
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Play(id) => self.play(&id),
            Act::Folder(dir) => {
                if let Err(e) = crate::launch::run_args("archivos", &["cairn-files".into(), dir.into_os_string()]) {
                    eprintln!("cairn-games: {e}");
                }
            }
            Act::NotGame(id) => {
                let name = self.game(&id).map(|g| g.name.clone()).unwrap_or_default();
                self.mark(&id, false);
                self.toast = Some((trf("{} ya no sale en Juegos", &[&name]), Some(id), Instant::now()));
            }
        }
    }

    /// Apunta la decisión. Si ya se conocía el juego se ve al momento; una app
    /// nueva aparece cuando termina de prepararse su portada.
    fn mark(&mut self, id: &str, game: bool) {
        if let Err(e) = super::choose(&self.places, id, game) {
            eprintln!("cairn-games: {e}");
        }
        self.reload();
        #[cfg(not(test))]
        super::refresh(true);
    }

    fn open_menu(&mut self, id: &str, at: (f32, f32)) {
        let Some(game) = self.game(id) else { return };
        let mut items = vec![("Jugar", "Play", Act::Play(id.into()))];
        if let Some(dir) = &game.dir {
            items.push(("Abrir carpeta", "FolderOpen", Act::Folder(dir.clone())));
        }
        items.push(("No es un juego", "EyeOff", Act::NotGame(id.into())));
        self.menu = Some(Menu { at, items });
        self.dirty = true;
    }

    fn open_sheet(&mut self) {
        let catalog = crate::apps::catalog_in(&self.places.applications(), &crate::apps::language());
        crate::app_icons::register_catalog(&catalog);
        let known: Vec<&str> = self.visible().map(|g| g.id.as_str()).collect();
        let mut rows: Vec<_> = self.all.iter().filter(|g| g.hidden).map(|g| (g.id.clone(), g.name.clone(), true)).collect();
        let plain = |a: &&AppEntry| crate::launch::desktop_id(&a.id).is_none() && !super::LAUNCHERS.contains(&a.id.as_str()) && !known.contains(&a.id.as_str()) && !super::shortcut(a);
        for a in catalog.iter().filter(plain) {
            if !rows.iter().any(|r| r.0 == a.id) {
                rows.push((a.id.clone(), a.name.clone(), false));
            }
        }
        self.sheet = Some(Sheet { rows, query: String::new(), scroll: 0., max: 0. });
        self.menu = None;
        self.dirty = true;
    }

    fn sheet_rows(sheet: &Sheet) -> Vec<usize> {
        let words = normalize(sheet.query.trim());
        (0..sheet.rows.len()).filter(|i| normalize(&sheet.rows[*i].1).contains(&words)).collect()
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.widgets.iter().rev().find(|(r, _)| r.contains(x, y)).map(|w| w.1.clone())
    }

    fn hot(&self, hit: &Hit) -> bool {
        self.hover.as_ref() == Some(hit)
    }

    // ── Dibujo ───────────────────────────────────────────────────────────────

    fn draw(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let kit = Kit::new(&crate::preferences::theme(&self.prefs));
        let mut c = Canvas::new(w as usize, h as usize);
        let (wf, hf) = (w as f32, h as f32);
        self.widgets.clear();
        self.shelf.begin();
        self.cards.clear();
        self.view_h = hf - HEAD_H;
        let empty = self.visible().next().is_none();
        // El contenido se pinta aparte para que no asome sobre la cabecera.
        let mut body = Canvas::new(w as usize, self.view_h.max(1.) as usize);
        let mut p = P { c: &mut body, t: text, k: &kit };
        if empty {
            self.paint_empty(&mut p, wf, self.view_h);
        } else {
            self.paint_body(&mut p, wf);
        }
        for (r, _) in &mut self.widgets {
            // Nada de lo que quede bajo la cabecera recibe clics.
            let cut = (-r.y).max(0.).min(r.h);
            *r = Rect::new(r.x, r.y + cut + HEAD_H, r.w, r.h - cut);
        }
        c.draw_canvas(&body, 0, HEAD_H as i32);
        let mut p = P { c: &mut c, t: text, k: &kit };
        self.paint_head(&mut p, wf, empty);
        self.paint_toast(&mut p, wf, hf);
        if self.sheet.is_some() {
            self.paint_sheet(&mut p, wf, hf);
        }
        self.paint_menu(&mut p, wf, hf);
        c
    }

    fn field(&mut self, p: &mut P, r: Rect, query: &str, hint: &str, focused: bool) {
        let k = p.k;
        p.c.fill_rounded(r, 10., k.card);
        p.c.stroke_rounded(r, 10., if focused { 2. } else { 1. }, if focused { k.accent } else { k.line });
        icon::draw(p.c, "Search", Rect::new(r.x + 11., r.y + r.h / 2. - 7.5, 15., 15.), 1.8, k.muted);
        let (x, base) = (r.x + 34., r.y + r.h / 2. + 4.7);
        if query.is_empty() {
            let hint = ellipsis(p.t, hint, r.w - 44., 13., 400.);
            p.text(x + 4., base, &hint, 13., 400., k.muted.with_alpha(0.75));
        }
        // Si no cabe se ve el final, que es donde se escribe.
        let mut shown = query;
        while p.t.measure(shown, style(13., 500., k.fg)) > r.w - 70. && !shown.is_empty() {
            shown = shown.chars().next().map_or("", |c| &shown[c.len_utf8()..]);
        }
        let end = p.text(x, base, shown, 13., 500., k.fg);
        if focused {
            p.c.fill_rect(Rect::new(end + 1., r.y + r.h / 2. - 8.5, 1.5, 17.), k.accent);
        }
    }

    fn paint_head(&mut self, p: &mut P, w: f32, empty: bool) {
        let k = p.k;
        let add = Rect::new(w - PAD - 36., 12., 36., 36.);
        if self.hot(&Hit::Add) {
            p.c.fill_rounded(add, 10., k.card_hover);
        }
        icon::draw(p.c, "Plus", Rect::new(add.x + 9., add.y + 9., 18., 18.), 2., k.fg);
        self.widgets.push((add, Hit::Add));
        if empty {
            return;
        }
        // Con sitio lleva su nombre; si no, solo el dibujo.
        let name = tr("Modo consola");
        let wide = if w > 940. { p.t.measure(name, style(13., 600., k.fg)) + 50. } else { 36. };
        let console = Rect::new(add.x - 8. - wide, 12., wide, 36.);
        p.c.fill_rounded(console, 10., if self.hot(&Hit::Console) { k.card_hover } else { k.card });
        icon::draw(p.c, "Gamepad2", Rect::new(console.x + 9., console.y + 9., 18., 18.), 1.9, k.fg);
        if wide > 36. {
            p.text(console.x + 35., console.y + 22.6, name, 13., 600., k.fg);
        }
        self.widgets.push((console, Hit::Console));
        let search = Rect::new(console.x - 10. - 220., 12., 220., 36.);
        let query = self.query.clone();
        self.field(p, search, &query, tr("Buscar un juego"), self.searching && self.sheet.is_none());
        self.widgets.push((search, Hit::Search));
        if !query.is_empty() {
            let x = Rect::new(search.x + search.w - 32., search.y + 4., 28., 28.);
            icon::draw(p.c, "X", Rect::new(x.x + 7., x.y + 7., 14., 14.), 2., k.muted);
            self.widgets.push((x, Hit::ClearSearch));
        }
        let sources = self.sources();
        if sources.len() < 2 {
            p.text(PAD, 37., tr("Juegos"), 19., 700., k.fg);
            return;
        }
        let mut x = PAD;
        for f in std::iter::once(None).chain(sources.into_iter().map(Some)) {
            let label = match f {
                None => tr("Todos"),
                Some(s) => s.store().unwrap_or_else(|| tr("Otros")),
            };
            let on = self.filter == f;
            let r = Rect::new(x, 13., p.t.measure(label, style(13., 600., k.fg)) + 28., 34.);
            if r.x + r.w > search.x - 8. {
                break;
            }
            let back = if on { k.accent_soft } else if self.hot(&Hit::Filter(f)) { k.card_hover } else { Color::hex(0).with_alpha(0.) };
            p.c.fill_rounded(r, 17., back);
            p.text(r.x + 14., r.y + 22., label, 13., 600., if on { k.accent_text } else { k.muted });
            self.widgets.push((r, Hit::Filter(f)));
            x += r.w + 4.;
        }
    }

    fn paint_body(&mut self, p: &mut P, w: f32) {
        let k = p.k;
        let mut y = 4. - self.scroll;
        let top = y;
        if self.shown.is_empty() {
            p.text_c(w / 2., 120., &trf("Ningún juego se llama «{}»", &[&self.query.trim()]), 15., 600., k.muted);
            self.max = 0.;
            return;
        }
        // Al buscar solo interesan los resultados.
        if self.query.trim().is_empty() {
            let r = Rect::new(PAD, y, w - 2. * PAD, (self.view_h * 0.52).clamp(230., 380.));
            self.paint_hero(p, r);
            y += r.h + 34.;
        } else {
            y += 18.;
        }
        let count = self.shown.len();
        let title = match self.filter {
            None if self.query.trim().is_empty() => tr("Todos los juegos"),
            None => tr("Resultados"),
            Some(s) => s.store().unwrap_or_else(|| tr("Otros")),
        };
        let end = p.text(PAD, y, title, 16., 700., k.fg);
        p.text(end + 9., y, &count.to_string(), 13., 500., k.muted);
        y += 18.;
        let inner = w - 2. * PAD;
        let columns = ((inner + GAP) / (158. + GAP)).floor().max(2.);
        self.columns = columns as usize;
        let cw = ((inner + GAP) / columns - GAP).floor();
        let ch = (cw * 1.5).round();
        for n in 0..count {
            let (col, row) = ((n % self.columns) as f32, (n / self.columns) as f32);
            let r = Rect::new(PAD + col * (cw + GAP), y + row * (ch + LABEL_H + GAP), cw, ch);
            self.cards.push((r.y - top, ch + LABEL_H));
            // Las que no se ven ni se piden.
            if r.y + ch + LABEL_H > -40. && r.y < self.view_h + 40. {
                self.paint_card(p, n, r);
            }
        }
        let rows = count.div_ceil(self.columns) as f32;
        self.max = (y + rows * (ch + LABEL_H + GAP) + 8. - top - self.view_h).max(0.);
    }

    /// Hueco de una imagen: neutro mientras llega y, si el juego no tiene, un
    /// color estable a partir de su id.
    pub(crate) fn plain_cover(p: &mut P, game: &Game, picture: &Option<PathBuf>, r: Rect, radius: f32) {
        if picture.is_some() {
            return p.c.fill_rounded(r, radius, Color::hex(0x15182b));
        }
        let hue = crate::desktop_render::app_hue(&game.id);
        let dark = hue.mix(Color::hex(0x0d0f1c), 0.38);
        p.c.fill_rounded_with(r, radius, |t| hue.mix(dark, 1. - t));
    }

    fn paint_card(&mut self, p: &mut P, n: usize, r: Rect) {
        let k = p.k;
        let game = self.all[self.shown[n]].clone();
        let lift = self.lift.get(&game.id).copied().unwrap_or(0.);
        let grow = lift * r.w * 0.022;
        let big = Rect::new(r.x - grow, r.y - grow * 1.5 - lift * 2., r.w + 2. * grow, r.h + 3. * grow);
        p.c.drop_shadow(big, 12., Shadow { offset_x: 0., offset_y: 6. + 8. * lift, blur: 18. + 14. * lift, spread: -6., color: Color::BLACK.with_alpha(0.32 + 0.18 * lift) });
        let picture = game.art.cover.as_ref().and_then(|c| self.shelf.get(c, Kind::Cover, (r.w as u32, r.h as u32)));
        let seen = picture.as_ref().map_or(0., |x| x.1);
        if seen < 1. {
            Self::plain_cover(p, &game, &game.art.cover, big, 12.);
        }
        if let Some((picture, seen)) = picture {
            p.c.draw_canvas_scaled(picture, big, seen);
        } else if game.art.cover.is_none() {
            let mut y = big.y + big.h / 2. - 6.;
            for line in lines(p.t, &game.name, big.w - 28., 17., 700., 3) {
                p.text_c(big.x + big.w / 2., y, &line, 17., 700., Color::WHITE);
                y += 22.;
            }
        }
        p.c.stroke_rounded(big, 12., 1., Color::WHITE.with_alpha(0.09));
        if self.in_grid && game.id == self.selected {
            let o = 4.;
            p.c.stroke_rounded(Rect::new(big.x - o, big.y - o, big.w + 2. * o, big.h + 2. * o), 12. + o, 2.5, k.accent);
        }
        self.widgets.push((Rect::new(r.x, r.y, r.w, r.h + LABEL_H - 6.), Hit::Card(n)));
        let hover = matches!(&self.hover, Some(Hit::Card(i)) if *i == n) || matches!(&self.hover, Some(Hit::Play(id)) if *id == game.id && self.selected != *id);
        if lift > 0.05 && hover {
            let b = Rect::new(big.x + big.w - 52., big.y + big.h - 52., 40., 40.);
            p.c.fill_rounded(b, 20., k.accent.with_alpha(lift));
            icon::draw(p.c, "Play", Rect::new(b.x + 12.5, b.y + 12., 16., 16.), 2.2, Color::WHITE.with_alpha(lift));
            self.widgets.push((b, Hit::Play(game.id.clone())));
        }
        let name = ellipsis(p.t, &game.name, r.w, 13., 600.);
        p.text(r.x, r.y + r.h + 22., &name, 13., 600., k.fg);
        let when = last_time(game.last_played, self.prefs.clock_24h).unwrap_or_else(|| tr("Sin jugar").into());
        let when = ellipsis(p.t, &when, r.w, 11.5, 400.);
        p.text(r.x, r.y + r.h + 38., &when, 11.5, 400., k.muted);
    }

    fn paint_hero(&mut self, p: &mut P, r: Rect) {
        let k = p.k;
        let Some(game) = self.game(&self.selected).cloned() else { return };
        let old = self.leaving.as_ref().filter(|_| self.entering < 1.).and_then(|id| self.game(id)).cloned();
        let enter = self.entering;
        p.c.drop_shadow(r, 20., Shadow { offset_x: 0., offset_y: 10., blur: 30., spread: -10., color: Color::BLACK.with_alpha(0.4) });
        let size = (r.w.round() as u32, r.h.round() as u32);
        for (game, part) in old.iter().map(|g| (g, 1.)).chain([(&game, enter)]) {
            let picture = game.art.hero.as_ref().and_then(|h| self.shelf.get(h, Kind::Hero, size));
            if picture.as_ref().is_none_or(|x| x.1 < 1.) && part >= 1. {
                Self::plain_cover(p, game, &game.art.hero, r, 20.);
            }
            if let Some((picture, seen)) = picture {
                p.c.draw_canvas_scaled(picture, r, seen * part);
            }
        }
        p.c.stroke_rounded(r, 20., 1., Color::WHITE.with_alpha(0.08));
        // El texto entra con la imagen, deslizándose un poco.
        let ink = Color::WHITE.with_alpha(enter);
        let x = r.x + 34. + (1. - enter) * 14.;
        let room = (r.w * 0.52).min(520.);
        let bottom = r.y + r.h - 32.;
        let button = Rect::new(x, bottom - 44., 0., 44.);

        let mut facts: Vec<String> = game.source.store().map(str::to_string).into_iter().collect();
        facts.extend(last_time(game.last_played, self.prefs.clock_24h));
        if game.size > 0 {
            facts.push(crate::settings::fmt_bytes(game.size));
        }
        let facts = ellipsis(p.t, &facts.join("  ·  "), room, 13., 500.);
        p.text(x, button.y - 18., &facts, 13., 500., ink.with_alpha(0.78 * enter));

        let floor = button.y - 44.;
        let small = tr(if game.last_played > 0 { "Seguir jugando" } else { "Listo para jugar" });
        let logo = game.art.logo.as_ref().and_then(|l| self.shelf.get(l, Kind::Logo, (room.min(340.) as u32, (r.h * 0.34) as u32)));
        let head = if let Some((logo, seen)) = logo {
            let at = Rect::new(x, floor - logo.height as f32, logo.width as f32, logo.height as f32);
            p.c.draw_canvas_scaled(logo, at, seen * enter);
            at.y
        } else {
            let size = if r.h > 290. { 36. } else { 29. };
            // Sin logo, la imagen suele llevar el título a la derecha: que no se toquen.
            let lines = lines(p.t, &game.name, room.min(r.w * 0.4), size, 700., 3);
            let mut y = floor - (lines.len() as f32 - 1.) * size * 1.12 - 6.;
            let head = y - size * 0.8;
            for line in &lines {
                p.text(x, y, line, size, 700., ink);
                y += size * 1.12;
            }
            head
        };
        p.text(x, head - 14., small, 13., 700., Color::hex(0xb8bcff).with_alpha(enter));

        let opening = self.opening.as_ref().is_some_and(|(id, at)| *id == game.id && at.elapsed() < OPENING);
        let label = if opening { tr("Abriendo…") } else { tr("Jugar") };
        let bw = (p.t.measure(label, style(13.5, 600., k.fg)) + 62.).max(132.);
        let play = Rect::new(x, button.y, bw, 44.);
        let hit = Hit::Play(game.id.clone());
        primary(p, play, label, (!opening).then_some("Play"), true, self.hot(&hit));
        if !self.in_grid && !self.searching {
            p.c.stroke_rounded(Rect::new(play.x - 4., play.y - 4., play.w + 8., play.h + 8.), 15., 2., Color::WHITE.with_alpha(0.85 * enter));
        }
        self.widgets.push((play, hit));
        let more = Rect::new(play.x + play.w + 14., play.y, 44., 44.);
        let hit = Hit::More(game.id.clone());
        p.c.fill_rounded(more, 11., Color::WHITE.with_alpha(if self.hot(&hit) { 0.26 } else { 0.15 } * enter));
        icon::draw(p.c, "MoreHorizontal", Rect::new(more.x + 13., more.y + 13., 18., 18.), 2., ink);
        self.widgets.push((more, hit));
    }

    fn paint_empty(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        self.max = 0.;
        let cy = h / 2. - 100.;
        p.c.fill_rounded(Rect::new(w / 2. - 44., cy - 44., 88., 88.), 26., k.accent_soft);
        icon::draw(p.c, "Gamepad2", Rect::new(w / 2. - 22., cy - 22., 44., 44.), 1.8, k.accent_text);
        p.text_c(w / 2., cy + 84., tr("Aún no hay juegos"), 21., 700., k.fg);
        let mut y = cy + 112.;
        for line in lines(p.t, tr("Los que instales con Steam, Epic Games o Xbox aparecen aquí solos."), w.min(560.) - 40., 14., 400., 3) {
            p.text_c(w / 2., y, &line, 14., 400., k.muted);
            y += 21.;
        }
        let labels = [(tr("Abrir la Tienda"), Hit::Store), (tr("Añadir un juego"), Hit::Add)];
        let widths = labels.each_ref().map(|(l, _)| p.t.measure(l, style(13.5, 600., k.fg)) + 40.);
        let mut x = (w - widths[0] - widths[1] - 12.) / 2.;
        for (i, ((label, hit), bw)) in labels.into_iter().zip(widths).enumerate() {
            let r = Rect::new(x, y + 14., bw, 40.);
            let hot = self.hot(&hit);
            if i == 0 { primary(p, r, label, None, true, hot) } else { secondary(p, r, label, hot) }
            self.widgets.push((r, hit));
            x += bw + 12.;
        }
    }

    fn paint_menu(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let Some(menu) = &self.menu else { return };
        let width = menu.items.iter().map(|i| p.t.measure(tr(i.0), style(13., 500., k.fg))).fold(140., f32::max) + 62.;
        let height = menu.items.len() as f32 * 34. + 12.;
        let r = Rect::new(menu.at.0.min(w - width - 8.).max(8.), menu.at.1.min(h - height - 8.).max(8.), width, height);
        float(p, r, 12.);
        self.widgets.push((Rect::new(0., 0., w, h), Hit::Block));
        for (i, (label, symbol, _)) in menu.items.iter().enumerate() {
            let row = Rect::new(r.x + 6., r.y + 6. + 34. * i as f32, r.w - 12., 34.);
            if self.hover == Some(Hit::Menu(i)) {
                p.c.fill_rounded(row, 8., k.accent_soft);
            }
            icon::draw(p.c, symbol, Rect::new(row.x + 11., row.y + 9.5, 15., 15.), 2., k.muted);
            p.text(row.x + 37., row.y + 22., tr(label), 13., 500., k.fg);
            self.widgets.push((row, Hit::Menu(i)));
        }
    }

    fn paint_toast(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let Some((text, undo, _)) = &self.toast else { return };
        let action = tr("Deshacer");
        let aw = if undo.is_some() { p.t.measure(action, style(13., 700., k.fg)) + 26. } else { 0. };
        let text = ellipsis(p.t, text, w - 120. - aw, 13., 500.);
        let tw = p.t.measure(&text, style(13., 500., k.fg)) + 34. + aw;
        let r = Rect::new((w - tw) / 2., h - 60., tw, 40.);
        float(p, r, 20.);
        p.text(r.x + 17., r.y + 25., &text, 13., 500., k.fg);
        self.widgets.push((r, Hit::Block));
        if undo.is_some() {
            let b = Rect::new(r.x + r.w - aw - 5., r.y + 5., aw, 30.);
            if self.hover == Some(Hit::Undo) {
                p.c.fill_rounded(b, 15., k.accent_soft);
            }
            p.text_c(b.x + b.w / 2., b.y + 20., action, 13., 700., k.accent_text);
            self.widgets.push((b, Hit::Undo));
        }
    }

    fn paint_sheet(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let Some(mut sheet) = self.sheet.take() else { return };
        p.c.fill_rect(Rect::new(0., 0., w, h), Color::BLACK.with_alpha(0.42));
        self.widgets.push((Rect::new(0., 0., w, h), Hit::CloseSheet));
        let r = Rect::new(((w - 460.) / 2.).round(), 28., 460., (h - 56.).min(600.));
        float(p, r, 18.);
        self.widgets.push((r, Hit::Block));
        p.text(r.x + 22., r.y + 38., tr("Añadir un juego"), 18., 700., k.fg);
        let close = Rect::new(r.x + r.w - 48., r.y + 14., 34., 34.);
        if self.hot(&Hit::CloseSheet) {
            p.c.fill_rounded(close, 10., k.card_hover);
        }
        icon::draw(p.c, "X", Rect::new(close.x + 9., close.y + 9., 16., 16.), 2., k.muted);
        self.widgets.push((close, Hit::CloseSheet));
        let hint = ellipsis(p.t, tr("Elige la app que quieres ver entre tus juegos."), r.w - 44., 13., 400.);
        p.text(r.x + 22., r.y + 62., &hint, 13., 400., k.muted);
        self.field(p, Rect::new(r.x + 22., r.y + 78., r.w - 44., 38.), &sheet.query, tr("Buscar aplicaciones"), true);

        let area = Rect::new(r.x + 14., r.y + 128., r.w - 28., r.h - 142.);
        let rows = Self::sheet_rows(&sheet);
        sheet.max = (rows.len() as f32 * ROW_H - area.h).max(0.);
        sheet.scroll = sheet.scroll.clamp(0., sheet.max);
        let mut list = Canvas::new(area.w as usize, area.h.max(1.) as usize);
        for (n, row) in rows.iter().enumerate() {
            let (id, name, removed) = &sheet.rows[*row];
            let y = n as f32 * ROW_H - sheet.scroll;
            if y + ROW_H < 0. || y > area.h {
                continue;
            }
            let hit = Hit::Row(*row);
            if self.hover.as_ref() == Some(&hit) {
                list.fill_rounded(Rect::new(0., y, area.w, ROW_H - 4.), 10., k.card_hover);
            }
            crate::desktop_render::draw_app_icon(&mut list, Rect::new(8., y + 7., 34., 34.), id, name, p.t);
            let label = tr(if *removed { "Volver a mostrar" } else { "Añadir" });
            let lw = p.t.measure(label, style(12.5, 600., k.fg));
            let shown = ellipsis(p.t, name, area.w - lw - 80., 13.5, 500.);
            p.t.draw(&mut list, 54., y + 28.5, &shown, style(13.5, 500., k.fg));
            p.t.draw(&mut list, area.w - lw - 14., y + 28.5, label, style(12.5, 600., k.accent_text));
            let (y0, y1) = (y.max(0.), (y + ROW_H - 4.).min(area.h));
            self.widgets.push((Rect::new(area.x, area.y + y0, area.w, (y1 - y0).max(0.)), hit));
        }
        p.c.draw_canvas(&list, area.x as i32, area.y as i32);
        if rows.is_empty() {
            p.text_c(r.x + r.w / 2., area.y + 60., tr("Sin resultados."), 13.5, 500., k.muted);
        }
        self.sheet = Some(sheet);
    }
}

#[cfg(test)]
impl Games {
    pub fn selected_name(&self) -> String {
        self.game(&self.selected).map(|g| g.name.clone()).unwrap_or_default()
    }
    /// Centro del último botón pintado cuyo nombre empieza así.
    pub fn middle_of(&self, name: &str) -> (f32, f32) {
        let r = self.widgets.iter().rev().find(|(_, h)| format!("{h:?}").starts_with(name)).unwrap_or_else(|| panic!("{name}")).0;
        (r.x + r.w / 2., r.y + r.h / 2.)
    }
    /// Deja las animaciones terminadas y las imágenes cargadas.
    pub fn settle(&mut self) {
        self.shelf.wait();
        self.scroll = self.target;
        self.entering = 1.;
    }
}

/// Panel flotante: sombra, fondo y borde.
fn float(p: &mut P, r: Rect, radius: f32) {
    p.c.drop_shadow(r, radius, Shadow { offset_x: 0., offset_y: 10., blur: 32., spread: -6., color: Color::BLACK.with_alpha(0.45) });
    p.c.fill_rounded(r, radius, p.k.menu);
    p.c.stroke_rounded(r, radius, 1., p.k.line_strong);
}

/// Reparte `text` en `max` líneas como mucho; la última se recorta.
pub(crate) fn lines(t: &mut dyn TextPainter, text: &str, width: f32, size: f32, weight: f32, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        let joined = out.last().map(|l| format!("{l} {word}"));
        match joined {
            Some(l) if out.len() == max || t.measure(&l, style(size, weight, Color::WHITE)) <= width => *out.last_mut().unwrap() = l,
            _ => out.push(word.to_string()),
        }
    }
    out.iter().map(|l| ellipsis(t, l, width, size, weight)).collect()
}

impl AppUi for Games {
    fn title(&self) -> String {
        tr("Juegos").into()
    }
    fn app_id(&self) -> &str {
        APP_ID
    }
    fn size(&self) -> (u32, u32) {
        (1120, 740)
    }
    fn min_size(&self) -> (u32, u32) {
        (680, 520)
    }
    fn paint(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let canvas = self.draw(w, h, text);
        // Al cambiar de tamaño puede sobrar desplazamiento.
        if self.target > self.max {
            self.target = self.max;
            self.scroll = self.scroll.min(self.max);
            return self.draw(w, h, text);
        }
        canvas
    }

    fn pointer(&mut self, x: f32, y: f32) -> Cursor {
        let hover = self.hit(x, y);
        let cursor = match &hover {
            Some(Hit::Search) => Cursor::Text,
            Some(Hit::Block) | None => Cursor::Default,
            Some(Hit::CloseSheet) if !self.widgets.iter().rev().any(|(r, h)| *h == Hit::CloseSheet && r.w < 50. && r.contains(x, y)) => Cursor::Default,
            Some(_) => Cursor::Pointer,
        };
        if hover != self.hover {
            self.hover = hover;
            self.dirty = true;
        }
        cursor
    }

    fn press(&mut self, x: f32, y: f32, double: bool, _: bool) {
        self.dirty = true;
        let hit = self.hit(x, y);
        if let Some(menu) = self.menu.take() {
            if let Some(Hit::Menu(i)) = hit {
                self.act(menu.items[i].2.clone());
            }
            return;
        }
        self.searching = false;
        match hit {
            Some(Hit::Search) => self.searching = true,
            Some(Hit::ClearSearch) => {
                self.query.clear();
                self.arrange();
            }
            Some(Hit::Filter(f)) => {
                self.filter = f;
                self.target = 0.;
                self.arrange();
            }
            Some(Hit::Add) => self.open_sheet(),
            Some(Hit::Console) => {
                crate::hotkeys::send(crate::hotkeys::Hotkey::Console);
            }
            Some(Hit::Play(id)) => self.play(&id),
            Some(Hit::More(id)) => self.open_menu(&id, (x, y)),
            Some(Hit::Card(n)) => {
                self.in_grid = true;
                self.select(n);
                if double {
                    self.play(&self.selected.clone());
                }
            }
            Some(Hit::Row(row)) => {
                if let Some((id, name, _)) = self.sheet.take().and_then(|s| s.rows.into_iter().nth(row)) {
                    self.mark(&id, true);
                    self.toast = Some((trf("{} ya está entre tus juegos", &[&name]), None, Instant::now()));
                }
            }
            Some(Hit::CloseSheet) => self.sheet = None,
            Some(Hit::Undo) => {
                if let Some((_, Some(id), _)) = self.toast.take() {
                    self.mark(&id, true);
                }
            }
            Some(Hit::Store) => {
                if let Err(e) = crate::launch::launch("tienda") {
                    eprintln!("cairn-games: {e}");
                }
            }
            Some(Hit::Menu(_) | Hit::Block) | None => {}
        }
    }

    fn context(&mut self, x: f32, y: f32) {
        self.menu = None;
        self.dirty = true;
        if let Some(Hit::Card(n)) = self.hit(x, y).or_else(|| self.hover.clone()) {
            self.in_grid = true;
            self.select(n);
            self.open_menu(&self.selected.clone(), (x, y));
        }
    }

    fn scroll(&mut self, dy: f32) {
        self.menu = None;
        if let Some(sheet) = &mut self.sheet {
            sheet.scroll = (sheet.scroll + dy).clamp(0., sheet.max);
        } else {
            self.target = (self.target + dy).clamp(0., self.max);
        }
        self.dirty = true;
    }

    fn key(&mut self, key: Key) {
        self.dirty = true;
        if self.menu.take().is_some() && key == Key::Escape {
            return;
        }
        let edit = |text: &mut String| match &key {
            Key::Text(s) => {
                text.push_str(s);
                true
            }
            Key::Backspace => text.pop().is_some(),
            _ => false,
        };
        if let Some(sheet) = &mut self.sheet {
            if edit(&mut sheet.query) {
                sheet.scroll = 0.;
            } else if key == Key::Escape {
                self.sheet = None;
            }
            return;
        }
        let spaces = self.query.is_empty() && key == Key::Text(" ".into());
        if !spaces && edit(&mut self.query) {
            self.searching = true;
            self.target = 0.;
            return self.arrange();
        }
        let (at, last, big) = (self.position(), self.shown.len().saturating_sub(1), self.query.trim().is_empty());
        match key {
            Key::Escape if !self.query.is_empty() => {
                self.query.clear();
                self.searching = false;
                self.arrange();
            }
            Key::Escape => self.searching = false,
            Key::Ctrl('f') => self.searching = true,
            Key::Enter => self.play(&self.selected.clone()),
            Key::Down if !self.in_grid || self.searching => {
                self.in_grid = true;
                self.reveal();
            }
            Key::Down if at / self.columns < last / self.columns => {
                self.select((at + self.columns).min(last));
                self.reveal();
            }
            Key::Up if self.in_grid => {
                if at >= self.columns {
                    self.select(at - self.columns);
                } else if big {
                    self.in_grid = false;
                }
                self.reveal();
            }
            Key::Left => {
                self.select(at.saturating_sub(1));
                self.reveal();
            }
            Key::Right => {
                self.select((at + 1).min(last));
                self.reveal();
            }
            Key::PageDown => self.scroll(self.view_h * 0.85),
            Key::PageUp => self.scroll(-self.view_h * 0.85),
            Key::Home => self.target = 0.,
            Key::End => self.target = self.max,
            _ => {}
        }
        if matches!(key, Key::Down | Key::Up | Key::Left | Key::Right) {
            self.searching = false;
        }
    }

    fn tick(&mut self) {
        let dt = self.ticked.elapsed().as_secs_f32().min(0.1);
        self.ticked = Instant::now();
        let still = self.prefs.reduced_motion;
        self.dirty |= self.shelf.poll() | self.shelf.moving();
        let speed = if still { 1e4 } else { 16. };
        self.dirty |= approach(&mut self.scroll, self.target, dt, speed);
        self.dirty |= approach(&mut self.entering, 1., dt, if still { 1e4 } else { 9. });
        let raised = match &self.hover {
            Some(Hit::Card(n)) => self.shown.get(*n).map(|i| self.all[*i].id.clone()),
            // El botón de jugar de una portada: sigue siendo la misma.
            Some(Hit::Play(id)) if self.lift.contains_key(id) => Some(id.clone()),
            _ => None,
        };
        if let Some(id) = &raised {
            self.lift.entry(id.clone()).or_insert(0.);
        }
        for (id, v) in &mut self.lift {
            self.dirty |= approach(v, if raised.as_ref() == Some(id) { 1. } else { 0. }, dt, speed);
        }
        self.lift.retain(|id, v| *v > 0. || raised.as_ref() == Some(id));
        if self.toast.as_ref().is_some_and(|t| t.2.elapsed() > Duration::from_secs(6)) {
            self.toast = None;
            self.dirty = true;
        }
        if self.opening.as_ref().is_some_and(|o| o.1.elapsed() > OPENING) {
            self.opening = None;
            self.dirty = true;
        }
        if self.checked.elapsed() > Duration::from_millis(400) {
            self.checked = Instant::now();
            if std::fs::metadata(self.places.library()).and_then(|m| m.modified()).ok() != self.read_at {
                self.reload();
            }
            if crate::preferences::stamp() != self.stamp {
                self.stamp = crate::preferences::stamp();
                self.prefs = crate::preferences::load().unwrap_or_default();
                crate::i18n::set(&self.prefs.language);
                self.dirty = true;
            }
        }
    }
    fn animating(&self) -> bool {
        self.scroll != self.target || self.entering < 1. || self.shelf.moving() || self.lift.values().any(|v| *v > 0. && *v < 1.)
    }
    fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
    fn finished(&self) -> bool {
        self.closed
    }
    fn close(&mut self) {
        self.closed = true;
    }
}

/// `cairn-games` abre la ventana; con `--scan` solo busca y guarda.
pub fn run(args: Vec<OsString>) -> Result<(), String> {
    let places = Places::user().ok_or("Falta HOME")?;
    let prefs = crate::preferences::load().unwrap_or_default();
    crate::i18n::set(&prefs.language);
    match args.first().and_then(|a| a.to_str()) {
        Some("--scan") => {
            let count = super::scan(&places).map_err(|e| e.to_string())?;
            println!("{{\"games\":{count}}}");
            return Ok(());
        }
        Some("--list") => {
            for g in super::library(&places) {
                println!("{}", serde_json::json!({"id": g.id, "name": g.name, "source": g.source.id(), "exec": g.exec, "hidden": g.hidden, "played": g.last_played, "size": g.size, "windows": g.windows}));
            }
            return Ok(());
        }
        Some(a) => return Err(format!("{a}: opción desconocida")),
        None => {}
    }
    super::refresh(true);
    crate::app_window::run(Games::new(places, prefs)).map(|_| ())
}
