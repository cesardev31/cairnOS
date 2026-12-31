//! Dibujo de Archivos. Cada zona anota sus botones en `widgets`; el último
//! anotado queda encima.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::list::{self, Entry, Sort, View};
use super::ops::{Answer, Progress, Task};
use super::workers::{self, Preview};
use super::{Act, Confirm, Explorer, Focus, Hit, Modal, bytes, count, is_trash, name_of};
use crate::desktop_render::TextPainter;
use crate::file_dialog::{primary, secondary};
use crate::i18n::{tr, trf};
use crate::icon;
use crate::icon_theme;
use crate::paint::{Canvas, Color, Rect, Shadow};
use crate::settings::{Kit, P, ellipsis, style};

pub(super) const SIDE_W: f32 = 206.;
const HEAD_H: f32 = 56.;
const TABS_H: f32 = 36.;
const FOOT_H: f32 = 30.;
const TITLES_H: f32 = 30.;
const ROW_H: f32 = 34.;
const COLUMN_ROW_H: f32 = 30.;
const CELL_W: f32 = 116.;
const CELL_H: f32 = 130.;
const ART: f32 = 74.;
const DANGER: u32 = 0xe5565f;

pub(super) fn row_height(view: View) -> f32 {
    match view {
        View::Grid => CELL_H,
        View::List => ROW_H,
        View::Columns => COLUMN_ROW_H,
    }
}

/// Dónde cae cada elemento, en coordenadas del contenido (sin desplazar).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Layout {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    columns: usize,
}

impl Layout {
    fn cell(&self, i: usize) -> Rect {
        let n = self.columns.max(1);
        Rect::new(self.x + (i % n) as f32 * self.w, self.y + (i / n) as f32 * self.h, self.w, self.h)
    }
}

/// Recorta por el medio: así se ven el principio y la extensión.
fn middle(t: &mut dyn TextPainter, s: &str, max: f32, size: f32, weight: f32) -> String {
    let st = style(size, weight, Color::BLACK);
    if t.measure(s, st) <= max {
        return s.into();
    }
    let chars: Vec<char> = s.chars().collect();
    let tail = 7.min(chars.len() / 2);
    let end: String = chars[chars.len() - tail..].iter().collect();
    let (mut fits, mut over) = (0, chars.len() - tail);
    while fits + 1 < over {
        let half = (fits + over) / 2;
        let head: String = chars[..half].iter().collect();
        if t.measure(&format!("{head}…{end}"), st) <= max { fits = half } else { over = half }
    }
    let head: String = chars[..fits].iter().collect();
    format!("{}…{end}", head.trim_end())
}

/// Nombre en una o dos líneas, partido donde quepa.
fn two_lines(t: &mut dyn TextPainter, s: &str, max: f32, size: f32, weight: f32) -> (String, Option<String>) {
    let st = style(size, weight, Color::BLACK);
    if t.measure(s, st) <= max {
        return (s.into(), None);
    }
    let mut cut = 0;
    let mut soft = 0;
    for (i, c) in s.char_indices() {
        let next = i + c.len_utf8();
        if t.measure(&s[..next], st) > max {
            break;
        }
        cut = next;
        if matches!(c, ' ' | '-' | '_' | '.') {
            soft = next;
        }
    }
    // Mejor entre palabras, si no deja la primera línea casi vacía.
    let cut = if soft * 2 > cut { soft } else { cut.max(s.chars().next().map_or(0, char::len_utf8)) };
    (s[..cut].trim_end().into(), Some(middle(t, s[cut..].trim_start(), max, size, weight)))
}

/// «hoy, 15:42», «ayer, 9:10» o «12 dic 2026».
pub(crate) fn when(t: Option<SystemTime>, clock_24h: bool) -> String {
    let Some(t) = t else { return "—".into() };
    let unix = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let at = crate::clock::at(unix);
    let now = (crate::clock::now_ms() / 1000) as i64;
    let same = |other: i64| {
        let o = crate::clock::at(other);
        (o.year, o.month, o.day) == (at.year, at.month, at.day)
    };
    if same(now) {
        trf("hoy, {}", &[&crate::clock::time(at, clock_24h)])
    } else if same(now - 86_400) {
        trf("ayer, {}", &[&crate::clock::time(at, clock_24h)])
    } else {
        format!("{} {} {}", at.day, crate::clock::short_month(at.month), at.year)
    }
}

/// «20 s», «3 min», «1 h 5 min».
fn lasts(d: Duration) -> String {
    let s = d.as_secs().max(1);
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s.div_ceil(60)),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

fn overlay_shadow(c: &mut Canvas, r: Rect, radius: f32) {
    c.drop_shadow(r, radius, Shadow { offset_x: 0., offset_y: 10., blur: 32., spread: -6., color: Color::BLACK.with_alpha(0.45) });
}

fn thumb(c: &mut Canvas, picture: &Canvas, r: Rect, opacity: f32) {
    c.draw_canvas_scaled(picture, r, opacity);
}

fn bar(c: &mut Canvas, r: Rect, part: f32, k: &Kit) {
    c.fill_rounded(r, r.h / 2., k.track);
    let w = r.w * part.clamp(0., 1.);
    if w >= 1. {
        c.fill_rounded(Rect::new(r.x, r.y, w.max(r.h), r.h), r.h / 2., k.accent);
    }
}

impl Explorer {
    fn hovered(&self, hit: &Hit) -> bool {
        self.menu.is_none() && self.hover.as_ref() == Some(hit)
    }

    pub(super) fn draw(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let kit = Kit::new(&crate::preferences::theme(&self.prefs));
        let mut c = Canvas::new(w as usize, h as usize);
        let (wf, hf) = (w as f32, h as f32);
        let mut p = P { c: &mut c, t: text, k: &kit };
        self.widgets.clear();
        self.field_chars.clear();
        let mut top = HEAD_H;
        if self.tabs.len() > 1 {
            self.paint_tabs(&mut p, Rect::new(SIDE_W, top, wf - SIDE_W, TABS_H));
            top += TABS_H;
        }
        if self.in_trash() {
            self.paint_trash_note(&mut p, Rect::new(SIDE_W, top, wf - SIDE_W, 44.));
            top += 44.;
        }
        self.area = Rect::new(SIDE_W, top, wf - SIDE_W, hf - top - FOOT_H);
        self.paint_content(&mut p);
        self.paint_foot(&mut p, wf, hf);
        self.paint_head(&mut p, wf);
        self.paint_side(&mut p, hf);
        self.paint_drop(&mut p);
        if let Some(r) = self.band {
            // Sin salirse del contenido.
            let a = self.area;
            let (x0, y0) = (r.x.max(a.x), r.y.max(a.y));
            let (x1, y1) = ((r.x + r.w).min(a.x + a.w), (r.y + r.h).min(a.y + a.h));
            let r = Rect::new(x0, y0, (x1 - x0).max(1.), (y1 - y0).max(1.));
            p.c.fill_rounded(r, 3., kit.accent.with_alpha(0.16));
            p.c.stroke_rounded(r, 3., 1., kit.accent.with_alpha(0.8));
        }
        self.paint_jobs(&mut p, wf, hf);
        self.paint_toast(&mut p, wf, hf);
        if self.quick.is_some() {
            self.paint_quick(&mut p, wf, hf);
        }
        let clash = self.jobs.iter().map(|r| r.job.progress()).find(|j| j.clash.is_some());
        if self.modal.is_some() {
            self.paint_modal(&mut p, wf, hf);
        } else if let Some(progress) = clash {
            self.paint_clash(&mut p, wf, hf, &progress);
        }
        if self.menu.is_some() {
            self.paint_menu(&mut p, wf, hf);
        }
        c
    }

    // ── Alrededores ──────────────────────────────────────────────────────────

    fn paint_side(&mut self, p: &mut P, h: f32) {
        let k = p.k;
        p.c.fill_rect(Rect::new(0., 0., SIDE_W, h), k.side);
        p.c.fill_rect(Rect::new(SIDE_W - 1., 0., 1., h), k.line);
        // Los sitios se desplazan; la papelera queda siempre a la vista abajo.
        let room = h - 48.;
        let mut c = Canvas::new(SIDE_W as usize - 1, room.max(1.) as usize);
        let mut hits = Vec::new();
        let mut y = 10. - self.side_scroll;
        let dir = self.dir().to_path_buf();
        // Marcado el sitio que contiene la carpeta actual, el más cercano.
        let near = self
            .places
            .iter()
            .map(|l| &l.path)
            .chain(self.disks.iter().map(|d| &d.path))
            .filter(|l| dir.starts_with(l))
            .max_by_key(|l| l.components().count())
            .cloned();
        {
            let mut q = P { c: &mut c, t: p.t, k };
            q.spaced(20., y + 15., &tr("Favoritos").to_uppercase(), 10.5, 700., k.muted, 0.6);
            y += 24.;
            for place in &self.places {
                let r = Rect::new(8., y, SIDE_W - 17., 29.);
                self.side_row(&mut q, r, place.icon, &place.label, &place.path, near.as_ref());
                hits.push((r, Hit::Place(place.path.clone())));
                y += 29.;
            }
            y += 10.;
            q.spaced(20., y + 15., &tr("Discos").to_uppercase(), 10.5, 700., k.muted, 0.6);
            y += 24.;
            for disk in &self.disks {
                let r = Rect::new(8., y, SIDE_W - 17., 46.);
                self.side_row(&mut q, r, if disk.removable { "Usb" } else { "HardDrive" }, &disk.label, &disk.path, near.as_ref());
                if let Some((total, free)) = self.space.get(&disk.path) {
                    let used = 1. - *free as f32 / (*total).max(1) as f32;
                    let b = Rect::new(r.x + 35., r.y + 31., r.w - 50., 4.);
                    bar(q.c, b, used, k);
                    if used > 0.9 {
                        // Casi lleno: en rojo.
                        q.c.fill_rounded(Rect::new(b.x, b.y, b.w * used, b.h), 2., Color::hex(DANGER));
                    }
                }
                hits.push((r, Hit::Place(disk.path.clone())));
                y += 48.;
            }
        }
        self.side_h = y + self.side_scroll + 8.;
        self.side_scroll = self.side_scroll.min((self.side_h - room).max(0.));
        p.c.draw_canvas(&c, 0, 0);
        self.widgets.push((Rect::new(0., 0., SIDE_W, h), Hit::Block));
        for (r, hit) in hits {
            let (y0, y1) = (r.y.max(0.), (r.y + r.h).min(room));
            if y1 > y0 {
                self.widgets.push((Rect::new(r.x, y0, r.w, y1 - y0), hit));
            }
        }
        p.c.fill_rect(Rect::new(12., room, SIDE_W - 25., 1.), k.line);
        let r = Rect::new(8., room + 9., SIDE_W - 17., 30.);
        let trash = PathBuf::from(super::TRASH);
        self.side_row(p, r, "Trash2", tr("Papelera"), &trash, Some(&dir));
        if !self.trash.is_empty() {
            p.text_r(r.x + r.w - 10., r.y + 20., &self.trash.len().to_string(), 11.5, 500., k.muted);
        }
        self.widgets.push((r, Hit::Place(trash)));
    }

    fn side_row(&self, p: &mut P, r: Rect, symbol: &str, label: &str, path: &Path, near: Option<&PathBuf>) {
        let k = p.k;
        let on = near.is_some_and(|n| n == path);
        if on {
            p.c.fill_rounded(r, 8., k.accent_soft);
        } else if self.hovered(&Hit::Place(path.into())) {
            p.c.fill_rounded(r, 8., k.card);
        }
        if self.drop.as_ref().is_some_and(|d| d.0 == path) {
            p.c.stroke_rounded(r, 8., 2., k.accent);
        }
        let color = if on { k.accent_text } else { k.fg };
        icon::draw(p.c, symbol, Rect::new(r.x + 10., r.y + 7., 16., 16.), 2., color);
        let label = ellipsis(p.t, label, r.w - 46., 13., 500.);
        p.text(r.x + 35., r.y + 19.5, &label, 13., if on { 600. } else { 500. }, color);
    }

    fn icon_button(&mut self, p: &mut P, r: Rect, symbol: &str, hit: Hit, enabled: bool) {
        let k = p.k;
        if enabled && self.hovered(&hit) {
            p.c.fill_rounded(r, 9., k.card_hover);
        }
        let color = if enabled { k.fg } else { k.muted.with_alpha(0.4) };
        icon::draw(p.c, symbol, Rect::new(r.x + (r.w - 17.) / 2., r.y + (r.h - 17.) / 2., 17., 17.), 2., color);
        self.widgets.push((r, if enabled { hit } else { Hit::Block }));
    }

    fn paint_head(&mut self, p: &mut P, w: f32) {
        let k = p.k;
        p.c.fill_rect(Rect::new(SIDE_W, HEAD_H - 1., w - SIDE_W, 1.), k.line);
        let y = 12.;
        let mut x = SIDE_W + 8.;
        let up = !self.in_trash() && self.dir().parent().is_some();
        let (back, forward) = (!self.t().back.is_empty(), !self.t().forward.is_empty());
        for (symbol, hit, on) in [("ChevronLeft", Hit::Back, back), ("ChevronRight", Hit::Forward, forward), ("ArrowUp", Hit::Up, up)] {
            self.icon_button(p, Rect::new(x, y, 30., 32.), symbol, hit, on);
            x += 30.;
        }
        x += 8.;
        let mut right = w - 10.;
        self.icon_button(p, Rect::new(right - 32., y, 32., 32.), "MoreHorizontal", Hit::More, true);
        right -= 32.;
        if !self.in_trash() {
            self.icon_button(p, Rect::new(right - 32., y, 32., 32.), "Plus", Hit::New, true);
            right -= 32.;
        }
        right -= 6.;
        let look = self.conf.look_for(self.dir());
        let seg = Rect::new(right - 99., y + 1., 99., 30.);
        p.c.fill_rounded(seg, 9., k.track);
        for (i, (symbol, view)) in [("LayoutGrid", View::Grid), ("List", View::List), ("PanelLeft", View::Columns)].into_iter().enumerate() {
            let r = Rect::new(seg.x + 3. + 31. * i as f32, seg.y + 3., 31., 24.);
            let on = look.view == view;
            if on {
                p.c.fill_rounded(r, 7., k.card_solid);
            }
            icon::draw(p.c, symbol, Rect::new(r.x + 8., r.y + 4.5, 15., 15.), 2., if on { k.fg } else { k.muted });
            self.widgets.push((r, Hit::View(view)));
        }
        right = seg.x - 8.;
        let searching = self.focus == Focus::Search || self.searching();
        let narrow = right - x < 380.;
        if narrow && !searching {
            self.icon_button(p, Rect::new(right - 32., y, 32., 32.), "Search", Hit::Search, true);
            right -= 38.;
        } else {
            let sw = if narrow { right - x } else { 190. };
            self.paint_search(p, Rect::new(right - sw, y, sw, 32.));
            right -= sw + 8.;
        }
        if right - x > 60. {
            self.paint_path(p, Rect::new(x, y, right - x, 32.));
        }
    }

    fn paint_search(&mut self, p: &mut P, r: Rect) {
        let k = p.k;
        let focused = self.focus == Focus::Search;
        p.c.fill_rounded(r, 9., k.card);
        p.c.stroke_rounded(r, 9., if focused { 2. } else { 1. }, if focused { k.accent } else { k.line });
        icon::draw(p.c, "Search", Rect::new(r.x + 10., r.y + 9., 14., 14.), 1.8, k.muted);
        self.widgets.push((r, Hit::Search));
        let field = Rect::new(r.x + 31., r.y + 2., r.w - 58., r.h - 4.);
        if focused {
            self.paint_editor(p, field, 13.);
            if self.editor.text.is_empty() {
                let hint = ellipsis(p.t, tr("Buscar en esta carpeta"), field.w - 4., 13., 400.);
                p.text(field.x + 5., r.y + 21., &hint, 13., 400., k.muted.with_alpha(0.75));
            }
        } else {
            let query = self.t().query.clone();
            let (text, color) = if query.is_empty() { (tr("Buscar aquí").to_string(), k.muted.with_alpha(0.75)) } else { (query, k.fg) };
            let text = ellipsis(p.t, &text, field.w, 13., 400.);
            p.text(field.x + 1., r.y + 21., &text, 13., 400., color);
        }
        if focused || self.searching() {
            let x = Rect::new(r.x + r.w - 27., r.y + 4., 24., 24.);
            self.icon_small(p, x, "X", Hit::ClearSearch);
        }
    }

    fn icon_small(&mut self, p: &mut P, r: Rect, symbol: &str, hit: Hit) {
        let k = p.k;
        if self.hovered(&hit) {
            p.c.fill_rounded(r, 7., k.card_hover);
        }
        icon::draw(p.c, symbol, Rect::new(r.x + (r.w - 13.) / 2., r.y + (r.h - 13.) / 2., 13., 13.), 2.2, k.muted);
        self.widgets.push((r, hit));
    }

    /// La ruta: migas en las que se hace clic, o el texto si se está editando.
    fn paint_path(&mut self, p: &mut P, r: Rect) {
        let k = p.k;
        let editing = self.focus == Focus::Path;
        p.c.fill_rounded(r, 9., k.card);
        p.c.stroke_rounded(r, 9., if editing { 2. } else { 1. }, if editing { k.accent } else { k.line });
        self.widgets.push((r, Hit::PathBar));
        if editing {
            return self.paint_editor(p, Rect::new(r.x + 6., r.y + 2., r.w - 12., r.h - 4.), 13.);
        }
        let dir = self.dir().to_path_buf();
        // Desde el sitio que la contiene, no desde «/».
        let base = if dir.starts_with(&self.home) {
            self.home.clone()
        } else {
            self.disks.iter().map(|d| &d.path).filter(|d| dir.starts_with(d)).max_by_key(|d| d.components().count()).cloned().unwrap_or_else(|| dir.clone())
        };
        let mut crumbs: Vec<(PathBuf, String)> = if is_trash(&dir) {
            vec![(dir.clone(), tr("Papelera").into())]
        } else {
            dir.ancestors().take_while(|a| a.starts_with(&base)).map(|a| (a.to_path_buf(), self.label(a))).collect()
        };
        crumbs.reverse();
        let widths: Vec<f32> = crumbs.iter().map(|(_, l)| p.t.measure(l, style(13., 600., k.fg)).min(180.) + 14.).collect();
        // Si no caben, se quitan las primeras.
        let mut first = 0;
        while first + 1 < crumbs.len() && widths[first..].iter().map(|w| w + 14.).sum::<f32>() + if first > 0 { 20. } else { 0. } > r.w - 8. {
            first += 1;
        }
        let mut x = r.x + 4.;
        if first > 0 {
            x = p.text(x + 5., r.y + 21., "…", 13., 500., k.muted) + 4.;
        }
        for (i, (path, label)) in crumbs.iter().enumerate().skip(first) {
            let last = i + 1 == crumbs.len();
            if i > first || first > 0 {
                icon::draw(p.c, "ChevronRight", Rect::new(x + 1., r.y + 10., 12., 12.), 2., k.muted.with_alpha(0.7));
                x += 14.;
            }
            let label = ellipsis(p.t, label, 180.0_f32.min(r.x + r.w - x - 16.), 13., 600.);
            let cw = p.t.measure(&label, style(13., 600., k.fg)) + 14.;
            let c = Rect::new(x, r.y + 4., cw, 24.);
            let hit = Hit::Crumb(path.clone());
            if self.drop.as_ref().is_some_and(|d| d.0 == *path) && !last {
                p.c.stroke_rounded(c, 7., 2., k.accent);
            } else if !last && self.hovered(&hit) {
                p.c.fill_rounded(c, 7., k.card_hover);
            }
            p.text(x + 7., r.y + 21., &label, 13., if last { 600. } else { 500. }, if last { k.fg } else { k.muted });
            // La última no lleva a ningún sitio: ahí se edita la ruta.
            if !last {
                self.widgets.push((c, hit));
            }
            x += cw;
        }
    }

    /// Texto que se está escribiendo: selección, cursor y desplazamiento propio.
    fn paint_editor(&mut self, p: &mut P, r: Rect, size: f32) {
        let k = p.k;
        let st = style(size, 500., k.fg);
        let text = self.editor.text.clone();
        let mut chars = vec![(0, 0.)];
        for (i, c) in text.char_indices() {
            let next = i + c.len_utf8();
            chars.push((next, p.t.measure(&text[..next], st)));
        }
        let at = |pos: usize| chars.iter().find(|c| c.0 >= pos).map_or(0., |c| c.1);
        let cursor = at(self.editor.cursor);
        let shift = (cursor - (r.w - 10.)).max(0.);
        let mut c = Canvas::new(r.w.max(1.) as usize, r.h.max(1.) as usize);
        let mid = r.h / 2.;
        if let Some((a, b)) = self.editor.selection() {
            let (a, b) = (at(a) - shift + 4., at(b) - shift + 4.);
            c.fill_rounded(Rect::new(a, mid - size * 0.75, b - a, size * 1.5), 3., k.accent.with_alpha(0.35));
        }
        p.t.draw(&mut c, 4. - shift, mid + size * 0.36, &text, st);
        c.fill_rect(Rect::new(cursor - shift + 4., mid - size * 0.7, 1.5, size * 1.4), k.accent);
        p.c.draw_canvas(&c, r.x as i32, r.y as i32);
        self.field_x = r.x + 4. - shift;
        self.field_chars = chars;
        self.widgets.push((r, Hit::Field));
    }

    fn paint_tabs(&mut self, p: &mut P, r: Rect) {
        let k = p.k;
        p.c.fill_rect(Rect::new(r.x, r.y + r.h - 1., r.w, 1.), k.line);
        let n = self.tabs.len() as f32;
        let tw = ((r.w - 44.) / n).min(210.);
        for i in 0..self.tabs.len() {
            let t = Rect::new(r.x + 6. + tw * i as f32, r.y + 4., tw - 4., r.h - 9.);
            let on = i == self.tab;
            let hot = matches!(&self.hover, Some(Hit::Tab(j) | Hit::CloseTab(j)) if *j == i);
            if on {
                p.c.fill_rounded(t, 8., k.accent_soft);
            } else if hot {
                p.c.fill_rounded(t, 8., k.card);
            }
            if self.drop.as_ref().is_some_and(|d| d.0 == self.tabs[i].dir) && !on {
                p.c.stroke_rounded(t, 8., 2., k.accent);
            }
            let label = self.label(&self.tabs[i].dir);
            let label = ellipsis(p.t, &label, t.w - 50., 12.5, 600.);
            p.text_c(t.x + t.w / 2., t.y + 18., &label, 12.5, if on { 600. } else { 500. }, if on { k.accent_text } else { k.muted });
            self.widgets.push((t, Hit::Tab(i)));
            if on || hot {
                self.icon_small(p, Rect::new(t.x + t.w - 24., t.y + 3.5, 20., 20.), "X", Hit::CloseTab(i));
            }
        }
        self.icon_button(p, Rect::new(r.x + 8. + tw * n, r.y + 3., 28., 28.), "Plus", Hit::NewTab, true);
    }

    fn paint_trash_note(&mut self, p: &mut P, r: Rect) {
        let k = p.k;
        p.c.fill_rect(Rect::new(r.x, r.y + r.h - 1., r.w, 1.), k.line);
        let label = tr("Vaciar la papelera");
        let bw = p.t.measure(label, style(13.5, 600., k.fg)) + 28.;
        let b = Rect::new(r.x + r.w - bw - 10., r.y + 7., bw, 30.);
        if self.trash.is_empty() {
            p.c.fill_rounded(b, 11., k.track);
            p.text_c(b.x + b.w / 2., b.y + 20., label, 13.5, 600., k.muted.with_alpha(0.6));
        } else {
            secondary(p, b, label, self.hovered(&Hit::EmptyTrash));
            self.widgets.push((b, Hit::EmptyTrash));
        }
        let note = ellipsis(p.t, tr("Lo que hay aquí sigue ocupando espacio hasta que la vacíes."), b.x - r.x - 26., 12.5, 400.);
        p.text(r.x + 16., r.y + 27., &note, 12.5, 400., k.muted);
    }

    fn paint_foot(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let y = h - FOOT_H;
        p.c.fill_rect(Rect::new(SIDE_W, y, w - SIDE_W, 1.), k.line);
        self.widgets.push((Rect::new(SIDE_W, y, w - SIDE_W, FOOT_H), Hit::Block));
        let mut right = w - 14.;
        let disk = self.disks.iter().filter(|d| self.dir().starts_with(&d.path)).max_by_key(|d| d.path.components().count());
        if let Some((_, free)) = disk.and_then(|d| self.space.get(&d.path)) {
            let text = trf("{} libres", &[&bytes(*free)]);
            p.text_r(right, y + 20., &text, 12., 400., k.muted);
            right -= p.t.measure(&text, style(12., 400., k.muted)) + 16.;
        }
        let chosen = self.chosen();
        let mut text = if chosen.is_empty() {
            let n = self.shown.len();
            if self.searching() {
                match n {
                    1 => tr("1 resultado").into(),
                    workers::LIMIT.. => trf("Los primeros {} resultados", &[&n]),
                    _ => trf("{} resultados", &[&n]),
                }
            } else {
                count(n)
            }
        } else if chosen.len() == 1 {
            tr("1 seleccionado").into()
        } else {
            trf("{} seleccionados", &[&chosen.len()])
        };
        if self.search.running || self.search_at.is_some() {
            text = format!("{text} · {}", tr("Buscando…"));
        } else if !chosen.is_empty() {
            // De las carpetas se suma lo que ya se sabe.
            let total: u64 = chosen.iter().map(|e| if e.is_dir { self.sizes.known.get(&e.path).copied().unwrap_or(0) } else { e.size }).sum();
            let unknown = chosen.iter().any(|e| e.is_dir && !self.sizes.known.contains_key(&e.path));
            if !unknown {
                text = format!("{text} · {}", bytes(total));
            }
        }
        if let Some((order, _)) = self.archives.first() {
            text = format!("{text} · {}", tr(if *order == "compress" { "Comprimiendo…" } else { "Extrayendo…" }));
        }
        let text = ellipsis(p.t, &text, right - SIDE_W - 16., 12., 400.);
        p.text(SIDE_W + 16., y + 20., &text, 12., 400., k.muted);
    }

    // ── Contenido ────────────────────────────────────────────────────────────

    /// Los que toca un rectángulo de la ventana.
    pub(super) fn entries_in(&self, r: Rect) -> Vec<PathBuf> {
        let top = r.y - self.area.y + self.t().scroll;
        let left = r.x - self.area.x;
        self.shown
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                let c = self.layout.cell(*i);
                c.x + 6. < left + r.w && left < c.x + c.w - 6. && c.y + 4. < top + r.h && top < c.y + c.h - 4.
            })
            .map(|(_, e)| e.path.clone())
            .collect()
    }

    fn paint_content(&mut self, p: &mut P) {
        let view = if self.in_trash() && self.look().view == View::Columns { View::List } else { self.look().view };
        let empty = self.message();
        if empty.is_some() && (view != View::Columns || self.searching()) {
            self.content_h = 0.;
            self.tabs[self.tab].scroll = 0.;
            return self.paint_message(p, empty, self.area);
        }
        match view {
            View::Grid => self.paint_grid(p),
            View::List => self.paint_list(p),
            View::Columns => self.paint_columns(p, empty),
        }
    }

    /// Por qué no hay nada que enseñar.
    fn message(&self) -> Option<(&'static str, String)> {
        if !self.shown.is_empty() {
            return None;
        }
        if self.searching() {
            if self.search.running || self.search_at.is_some() {
                return Some(("Search", tr("Buscando…").into()));
            }
            return Some(("Search", trf("Nada se llama «{}» aquí.", &[&self.t().query.trim()])));
        }
        match self.lists.get(self.dir()) {
            None => Some(("LoaderCircle", tr("Cargando…").into())),
            Some(Err(why)) => Some(("Lock", why.clone())),
            Some(Ok(_)) if self.in_trash() => Some(("Trash2", tr("La papelera está vacía.").into())),
            Some(Ok(all)) if all.is_empty() => Some(("FolderOpen", tr("Esta carpeta está vacía.").into())),
            Some(Ok(_)) => Some(("EyeOff", tr("Aquí solo hay archivos ocultos.").into())),
        }
    }

    fn paint_message(&self, p: &mut P, message: Option<(&'static str, String)>, r: Rect) {
        let k = p.k;
        let Some((symbol, text)) = message else { return };
        let (cx, cy) = (r.x + r.w / 2., r.y + r.h / 2.);
        icon::draw(p.c, symbol, Rect::new(cx - 20., cy - 44., 40., 40.), 1.5, k.muted);
        let text = ellipsis(p.t, &text, r.w - 24., 13.5, 500.);
        p.text_c(cx, cy + 22., &text, 13.5, 500., k.muted);
    }

    /// Ajusta el desplazamiento y deja a la vista el elemento actual.
    fn settle(&mut self, view_h: f32) {
        let ensure = std::mem::take(&mut self.ensure);
        let current = self.t().current.as_ref().and_then(|c| self.index(c));
        let cell = current.map(|i| self.layout.cell(i));
        let max = (self.content_h - view_h).max(0.);
        let tab = &mut self.tabs[self.tab];
        if ensure && let Some(c) = cell {
            tab.scroll = tab.scroll.min(c.y - 6.).max(c.y + c.h + 6. - view_h);
        }
        tab.scroll = tab.scroll.clamp(0., max);
    }

    /// Dibujo de carpeta o documento, o la miniatura.
    fn paint_art(&mut self, c: &mut Canvas, e: &Entry, r: Rect, opacity: f32) {
        let opacity = opacity * if self.cut.contains(&e.path) { 0.45 } else if e.hidden() { 0.65 } else { 1. };
        if let Some(picture) = self.thumbs.get(e) {
            return thumb(c, picture, r, opacity);
        }
        const S: usize = 96;
        let art = if e.is_dir {
            self.folder_art.get_or_insert_with(|| {
                let mut c = Canvas::new(S, S);
                icon_theme::folder(&mut c, S as f32, None);
                c
            })
        } else {
            self.file_art.entry(crate::mime::glyph(&e.name)).or_insert_with_key(|glyph| {
                let (inner, color) = icon_theme::document_style(glyph);
                let mut c = Canvas::new(S, S);
                icon_theme::document(&mut c, S as f32, inner, color);
                c
            })
        };
        c.draw_canvas_scaled(art, r, opacity);
        if e.link {
            // Marca de enlace, abajo a la izquierda.
            let s = (r.w * 0.34).max(11.);
            let b = Rect::new(r.x, r.y + r.h - s, s, s);
            c.fill_rounded(b, s * 0.3, Color::WHITE.with_alpha(0.95 * opacity));
            let color = if e.broken { Color::hex(DANGER) } else { Color::hex(0x30344e) };
            icon::draw(c, if e.broken { "X" } else { "ArrowUpRight" }, Rect::new(b.x + s * 0.15, b.y + s * 0.15, s * 0.7, s * 0.7), 2.6, color);
        }
    }

    /// Anota lo que se ve de cada elemento, recortado a la zona.
    fn push_hits(&mut self, hits: Vec<(Rect, PathBuf)>, view: Rect) {
        for (r, path) in hits {
            let (y0, y1) = (r.y.max(0.), (r.y + r.h).min(view.h));
            if y1 > y0 {
                self.widgets.push((Rect::new(r.x + view.x, y0 + view.y, r.w, y1 - y0), Hit::Entry(path)));
            }
        }
    }

    fn range(&self, view_h: f32, scroll: f32) -> std::ops::Range<usize> {
        let l = self.layout;
        let first = ((scroll - l.y) / l.h).max(0.) as usize * l.columns;
        let rows = (view_h / l.h) as usize + 2;
        first.min(self.shown.len())..(first + rows * l.columns).min(self.shown.len())
    }

    fn paint_grid(&mut self, p: &mut P) {
        let k = p.k;
        let area = self.area;
        let pad = 12.;
        let columns = ((area.w - pad * 2.) / CELL_W).floor().max(1.);
        self.columns = columns as usize;
        self.layout = Layout { x: pad, y: 8., w: (area.w - pad * 2.) / columns, h: CELL_H, columns: self.columns };
        self.content_h = (self.shown.len() as f32 / columns).ceil() * CELL_H + 16.;
        self.settle(area.h);
        let scroll = self.t().scroll;
        let mut c = Canvas::new(area.w as usize, area.h as usize);
        let mut hits = Vec::new();
        let mut rename = None;
        for i in self.range(area.h, scroll) {
            let e = self.shown[i].clone();
            let cell = self.layout.cell(i);
            let r = Rect::new(cell.x + 3., cell.y - scroll + 2., cell.w - 6., cell.h - 4.);
            let on = self.t().selected.contains(&e.path);
            let mid = r.x + r.w / 2.;
            if self.drop.as_ref().is_some_and(|d| d.0 == e.path) {
                c.fill_rounded(r, 12., k.accent_soft);
                c.stroke_rounded(r, 12., 2.5, k.accent);
            } else if on {
                c.fill_rounded(r, 12., k.accent_soft);
                c.stroke_rounded(r, 12., 1.5, k.accent.with_alpha(0.7));
            } else if self.hovered(&Hit::Entry(e.path.clone())) {
                c.fill_rounded(r, 12., k.card);
            }
            self.paint_art(&mut c, &e, Rect::new(mid - ART / 2., r.y + 5., ART, ART), 1.);
            let mut q = P { c: &mut c, t: p.t, k };
            if self.renaming.as_ref() == Some(&e.path) {
                rename = Some(Rect::new(area.x + r.x + 1., area.y + r.y + 82., r.w - 2., 26.));
            } else {
                let (one, two) = two_lines(q.t, &e.name, r.w - 10., 12.5, 550.);
                q.text_c(mid, r.y + 96., &one, 12.5, 550., k.fg);
                if let Some(two) = two {
                    q.text_c(mid, r.y + 112., &two, 12.5, 550., k.fg);
                }
            }
            hits.push((r, e.path));
        }
        self.scrollbar(&mut c, area.h, k);
        p.c.draw_canvas(&c, area.x as i32, area.y as i32);
        self.push_hits(hits, area);
        self.paint_rename(p, rename);
    }

    fn paint_rename(&mut self, p: &mut P, r: Option<Rect>) {
        let Some(r) = r else { return };
        if r.y + r.h <= self.area.y || r.y >= self.area.y + self.area.h {
            return;
        }
        p.c.fill_rounded(r, 7., p.k.card_solid);
        p.c.stroke_rounded(r, 7., 2., p.k.accent);
        self.paint_editor(p, Rect::new(r.x + 3., r.y + 2., r.w - 6., r.h - 4.), 12.5);
    }

    fn scrollbar(&self, c: &mut Canvas, view_h: f32, k: &Kit) {
        if self.content_h <= view_h {
            return;
        }
        let length = (view_h * view_h / self.content_h).max(28.);
        let y = self.t().scroll / (self.content_h - view_h) * (view_h - length - 6.) + 3.;
        c.fill_rounded(Rect::new(c.width as f32 - 8., y, 4., length), 2., k.muted.with_alpha(0.45));
    }

    fn paint_list(&mut self, p: &mut P) {
        let k = p.k;
        let whole = self.area;
        let (searching, trash) = (self.searching(), self.in_trash());
        // Columnas que caben, de derecha a izquierda.
        let last = if searching { 200. } else if trash { 190. } else { 130. };
        let mut columns: Vec<(&str, Option<Sort>, f32)> = vec![(tr("Tamaño"), Some(Sort::Size), 84.)];
        if whole.w > 440. {
            columns.push((if trash { tr("Eliminado") } else { tr("Modificado") }, Some(Sort::Modified), 128.));
        }
        if whole.w > 600. {
            columns.push(match (searching, trash) {
                (true, _) => (tr("Dónde está"), None, last),
                (_, true) => (tr("Dónde estaba"), None, last),
                _ => (tr("Tipo"), Some(Sort::Kind), last),
            });
        }
        let aside: f32 = columns.iter().map(|c| c.2).sum();
        let name_w = whole.w - aside - 20.;
        let look = self.look();
        // Cabecera fija para ordenar.
        let mut x = whole.x + 10.;
        let titles: Vec<(&str, Option<Sort>, f32)> = std::iter::once((tr("Nombre"), Some(Sort::Name), name_w)).chain(columns.iter().copied()).collect();
        for (i, (title, sort, w)) in titles.iter().enumerate() {
            let r = Rect::new(x, whole.y, *w, TITLES_H);
            let on = Some(look.sort) == *sort;
            let hot = sort.is_some_and(|s| self.hovered(&Hit::Header(s)));
            let color = if on || hot { k.fg } else { k.muted };
            let tx = x + if i == 0 { 10. } else { 4. };
            let end = p.text(tx, whole.y + 20., title, 12., if on { 600. } else { 500. }, color);
            if on {
                icon::draw(p.c, if look.descending { "ChevronDown" } else { "ChevronUp" }, Rect::new(end + 4., whole.y + 9., 12., 12.), 2.4, color);
            }
            self.widgets.push((r, sort.map_or(Hit::Block, Hit::Header)));
            x += w;
        }
        p.c.fill_rect(Rect::new(whole.x, whole.y + TITLES_H - 1., whole.w, 1.), k.line);
        let area = Rect::new(whole.x, whole.y + TITLES_H, whole.w, whole.h - TITLES_H);
        self.area = area;
        self.columns = 1;
        self.layout = Layout { x: 8., y: 5., w: area.w - 16., h: ROW_H, columns: 1 };
        self.content_h = self.shown.len() as f32 * ROW_H + 40.;
        self.settle(area.h);
        let scroll = self.t().scroll;
        if look.sort == Sort::Size && !searching {
            for e in self.shown.iter().filter(|e| e.is_dir && !e.link) {
                self.sizes.ask(&e.path);
            }
        }
        let mut c = Canvas::new(area.w as usize, area.h as usize);
        let mut hits = Vec::new();
        let mut rename = None;
        for i in self.range(area.h, scroll) {
            let e = self.shown[i].clone();
            let cell = self.layout.cell(i);
            let r = Rect::new(cell.x, cell.y - scroll, cell.w, cell.h);
            let on = self.t().selected.contains(&e.path);
            if self.drop.as_ref().is_some_and(|d| d.0 == e.path) {
                c.fill_rounded(r, 8., k.accent_soft);
                c.stroke_rounded(r, 8., 2., k.accent);
            } else if on {
                c.fill_rounded(r, 8., k.accent_soft);
            } else if self.hovered(&Hit::Entry(e.path.clone())) {
                c.fill_rounded(r, 8., k.card);
            } else if i % 2 == 1 {
                c.fill_rounded(r, 8., k.hover);
            }
            self.paint_art(&mut c, &e, Rect::new(r.x + 8., r.y + 4., 26., 26.), 1.);
            if self.renaming.as_ref() == Some(&e.path) {
                rename = Some(Rect::new(area.x + r.x + 38., area.y + r.y + 4., (name_w - 50.).min(420.), 26.));
            }
            // Una carpeta pesa lo que lleva dentro; se mide sin bloquear.
            let size = if !e.is_dir {
                bytes(e.size)
            } else if e.link {
                "—".into()
            } else {
                self.sizes.ask(&e.path);
                self.sizes.known.get(&e.path).map_or_else(|| "…".into(), |s| bytes(*s))
            };
            let card = self.trash.iter().find(|t| trash && t.file == e.path);
            let mut q = P { c: &mut c, t: p.t, k };
            if rename.is_none() || self.renaming.as_ref() != Some(&e.path) {
                let name = middle(q.t, &e.name, name_w - 52., 13., 500.);
                q.text(r.x + 42., r.y + 22., &name, 13., 500., if on { k.accent_text } else { k.fg });
            }
            let mut x = 10. + name_w + 4.;
            for (title, sort, w) in &columns {
                let text = match sort {
                    Some(Sort::Size) => size.clone(),
                    Some(Sort::Modified) => when(e.modified, self.prefs.clock_24h),
                    Some(_) => list::kind_label(&e),
                    None => {
                        let parent = card.map_or(e.path.as_path(), |t| t.original.as_path()).parent().unwrap_or(Path::new("/"));
                        let near = parent.strip_prefix(self.dir()).ok().filter(|_| *title == tr("Dónde está"));
                        match near {
                            Some(n) if n.as_os_str().is_empty() => tr("En esta carpeta").into(),
                            Some(n) => n.to_string_lossy().into_owned(),
                            None => parent.strip_prefix(&self.home).map_or_else(|_| parent.display().to_string(), |n| if n.as_os_str().is_empty() { tr("Inicio").into() } else { n.display().to_string() }),
                        }
                    }
                };
                let text = middle(q.t, &text, w - 12., 12., 400.);
                q.text(x, r.y + 21.5, &text, 12., 400., k.muted);
                x += w;
            }
            hits.push((r, e.path));
        }
        self.scrollbar(&mut c, area.h, k);
        p.c.draw_canvas(&c, area.x as i32, area.y as i32);
        self.push_hits(hits, area);
        self.paint_rename(p, rename);
    }

    /// Una columna por carpeta, de la que la contiene a la que se asoma.
    fn paint_columns(&mut self, p: &mut P, message: Option<(&'static str, String)>) {
        let k = p.k;
        let whole = self.area;
        let dir = self.dir().to_path_buf();
        let fit = (whole.w / 210.).floor().clamp(2., 6.) as usize;
        let cw = whole.w / fit as f32;
        let mut before: Vec<PathBuf> = dir.ancestors().skip(1).filter(|a| self.lists.contains_key(*a)).take(fit - 2).map(Path::to_path_buf).collect();
        before.reverse();
        let mut x = whole.x;
        for (i, parent) in before.iter().enumerate() {
            let open = before.get(i + 1).unwrap_or(&dir).clone();
            let entries = match self.lists.get(parent) {
                Some(Ok(all)) => self.sorted(all, parent),
                _ => Vec::new(),
            };
            let r = Rect::new(x, whole.y, cw, whole.h);
            let at = entries.iter().position(|e| e.path == open).unwrap_or(0) as f32;
            let max = (entries.len() as f32 * COLUMN_ROW_H + 10. - r.h).max(0.);
            let scroll = (at * COLUMN_ROW_H - r.h / 2.).clamp(0., max);
            self.paint_column(p, r, &entries, scroll, &[open]);
            x += cw;
        }
        // La actual: la única que se desplaza y selecciona.
        let r = Rect::new(x, whole.y, cw, whole.h);
        self.columns = 1;
        self.layout = Layout { x: x - whole.x, y: 5., w: cw, h: COLUMN_ROW_H, columns: 1 };
        self.content_h = self.shown.len() as f32 * COLUMN_ROW_H + 40.;
        self.settle(whole.h);
        if message.is_some() {
            self.paint_message(p, message, r);
        } else {
            let shown = std::mem::take(&mut self.shown);
            let marked: Vec<PathBuf> = self.t().selected.iter().cloned().collect();
            self.paint_column(p, r, &shown, self.t().scroll, &marked);
            self.shown = shown;
        }
        p.c.fill_rect(Rect::new(x + cw - 1., whole.y, 1., whole.h), k.line);
        if let Some(i) = self.renaming.as_ref().and_then(|r| self.index(r)) {
            let cell = self.layout.cell(i);
            self.paint_rename(p, Some(Rect::new(x + 32., whole.y + cell.y - self.t().scroll + 2., cw - 42., 26.)));
        }
        x += cw;
        let rest = Rect::new(x, whole.y, whole.x + whole.w - x, whole.h);
        let Some(e) = self.only().cloned() else { return };
        if e.is_dir {
            match self.lists.get(&e.path) {
                Some(Ok(all)) => {
                    let entries = self.sorted(all, &e.path);
                    if entries.is_empty() {
                        self.paint_message(p, Some(("FolderOpen", tr("Esta carpeta está vacía.").into())), rest);
                    }
                    self.paint_column(p, Rect { w: cw.min(rest.w), ..rest }, &entries, 0., &[]);
                }
                Some(Err(why)) => self.paint_message(p, Some(("Lock", why.clone())), rest),
                None => {}
            }
        } else {
            self.paint_details(p, rest, &e);
        }
    }

    fn paint_column(&mut self, p: &mut P, r: Rect, entries: &[Entry], scroll: f32, marked: &[PathBuf]) {
        let k = p.k;
        let mut c = Canvas::new(r.w as usize, r.h as usize);
        let mut hits = Vec::new();
        let first = ((scroll - 5.) / COLUMN_ROW_H).max(0.) as usize;
        let current = r.x - self.area.x == self.layout.x;
        for (i, e) in entries.iter().enumerate().skip(first).take((r.h / COLUMN_ROW_H) as usize + 2) {
            let row = Rect::new(6., 5. + i as f32 * COLUMN_ROW_H - scroll, r.w - 13., COLUMN_ROW_H);
            let on = marked.contains(&e.path);
            if self.drop.as_ref().is_some_and(|d| d.0 == e.path) {
                c.stroke_rounded(row, 7., 2., k.accent);
            } else if on {
                c.fill_rounded(row, 7., if current { k.accent_soft } else { k.card_hover });
            } else if self.hovered(&Hit::Entry(e.path.clone())) {
                c.fill_rounded(row, 7., k.card);
            }
            self.paint_art(&mut c, e, Rect::new(row.x + 5., row.y + 4., 22., 22.), 1.);
            let mut q = P { c: &mut c, t: p.t, k };
            if self.renaming.as_ref() != Some(&e.path) {
                let name = middle(q.t, &e.name, row.w - if e.is_dir { 52. } else { 38. }, 13., 500.);
                q.text(row.x + 32., row.y + 20., &name, 13., 500., if on && current { k.accent_text } else { k.fg });
            }
            if e.is_dir {
                icon::draw(q.c, "ChevronRight", Rect::new(row.x + row.w - 18., row.y + 9., 12., 12.), 2., k.muted.with_alpha(0.7));
            }
            hits.push((row, e.path.clone()));
        }
        c.fill_rect(Rect::new(r.w.floor() - 1., 0., 1., r.h), k.line);
        p.c.draw_canvas(&c, r.x as i32, r.y as i32);
        self.push_hits(hits, r);
    }

    /// Ficha del archivo seleccionado al final de las columnas.
    fn paint_details(&mut self, p: &mut P, r: Rect, e: &Entry) {
        let k = p.k;
        let cx = r.x + r.w / 2.;
        let side = (r.w - 60.).min(150.).min(r.h * 0.4);
        let mut c = Canvas::new(r.w as usize, r.h as usize);
        self.paint_art(&mut c, e, Rect::new((r.w - side) / 2., 24., side, side), 1.);
        p.c.draw_canvas(&c, r.x as i32, r.y as i32);
        let mut y = r.y + side + 52.;
        let (one, two) = two_lines(p.t, &e.name, r.w - 28., 14., 650.);
        p.text_c(cx, y, &one, 14., 650., k.fg);
        if let Some(two) = two {
            y += 18.;
            p.text_c(cx, y, &two, 14., 650., k.fg);
        }
        for line in [list::kind_label(e), bytes(e.size), when(e.modified, self.prefs.clock_24h)] {
            y += 20.;
            p.text_c(cx, y, &line, 12.5, 400., k.muted);
        }
    }

    // ── Encima ───────────────────────────────────────────────────────────────

    /// A dónde irá lo que se arrastra, junto al puntero.
    fn paint_drop(&mut self, p: &mut P) {
        let k = p.k;
        let label = match &self.drop {
            Some((to, moving)) => {
                if to == self.dir() {
                    let a = Rect::new(self.area.x + 3., self.area.y + 2., self.area.w - 6., self.area.h - 4.);
                    p.c.stroke_rounded(a, 10., 2., k.accent);
                }
                if is_trash(to) {
                    tr("Mover a la papelera").to_string()
                } else {
                    trf(if *moving { "Mover a «{}»" } else { "Copiar en «{}»" }, &[&self.label(to)])
                }
            }
            None if !self.dragging.is_empty() => match &self.dragging[..] {
                [one] => name_of(one),
                many => count(many.len()),
            },
            None => return,
        };
        let symbol = match &self.drop {
            Some((to, _)) if is_trash(to) => "Trash2",
            Some((_, false)) => "Copy",
            _ => "ArrowRight",
        };
        let label = ellipsis(p.t, &label, 300., 12.5, 600.);
        let w = p.t.measure(&label, style(12.5, 600., k.fg)) + 42.;
        let x = (self.mouse.0 + 16.).min(p.c.width as f32 - w - 4.);
        let y = (self.mouse.1 + 18.).min(p.c.height as f32 - 34.);
        let r = Rect::new(x, y, w, 28.);
        overlay_shadow(p.c, r, 14.);
        p.c.fill_rounded(r, 14., if self.drop.is_some() { k.accent } else { k.menu });
        let color = if self.drop.is_some() { Color::WHITE } else { k.fg };
        icon::draw(p.c, symbol, Rect::new(x + 11., y + 7., 14., 14.), 2.2, color);
        p.text(x + 31., y + 18.5, &label, 12.5, 600., color);
    }

    fn paint_menu(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let Some(menu) = self.menu.clone() else { return };
        let keys = |keys: &'static str| if keys.is_empty() { "" } else { tr(keys) };
        let width = menu
            .items
            .iter()
            .flatten()
            .map(|i| p.t.measure(&i.label, style(13., 500., k.fg)) + if i.keys.is_empty() { 0. } else { p.t.measure(keys(i.keys), style(11.5, 400., k.fg)) + 26. })
            .fold(150., f32::max)
            + 50.;
        let height: f32 = menu.items.iter().map(|i| if i.is_some() { 29. } else { 9. }).sum::<f32>() + 10.;
        let x = menu.x.min(w - width - 6.).max(6.);
        let y = menu.y.min(h - height - 6.).max(6.);
        let r = Rect::new(x, y, width, height);
        overlay_shadow(p.c, r, 11.);
        p.c.fill_rounded(r, 11., k.menu);
        p.c.stroke_rounded(r, 11., 1., k.line_strong);
        self.widgets.push((Rect::new(0., 0., w, h), Hit::Block));
        let mut y = y + 5.;
        for (i, item) in menu.items.iter().enumerate() {
            let Some(item) = item else {
                p.c.fill_rect(Rect::new(x + 12., y + 4., width - 24., 1.), k.line);
                y += 9.;
                continue;
            };
            let row = Rect::new(x + 5., y, width - 10., 29.);
            let danger = matches!(item.act, Act::Delete | Act::EmptyTrash);
            let color = if !item.on { k.muted.with_alpha(0.5) } else if danger { Color::hex(DANGER) } else { k.fg };
            if item.on && self.hover == Some(Hit::Menu(i)) {
                p.c.fill_rounded(row, 7., k.accent_soft);
            }
            if item.checked {
                icon::draw(p.c, "Check", Rect::new(row.x + 8., row.y + 7.5, 14., 14.), 2.4, k.accent_text);
            }
            p.text(row.x + 29., row.y + 19., &item.label, 13., 500., color);
            if !item.keys.is_empty() {
                p.text_r(row.x + row.w - 11., row.y + 19., keys(item.keys), 11.5, 400., k.muted);
            }
            self.widgets.push((row, Hit::Menu(i)));
            y += 29.;
        }
    }

    fn paint_toast(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let Some(t) = &self.toast else { return };
        let undo = t.undo;
        let action = tr("Deshacer");
        let aw = if undo { p.t.measure(action, style(13., 700., k.fg)) + 24. } else { 0. };
        let text = middle(p.t, &t.text, w - SIDE_W - 80. - aw, 13., 500.);
        let tw = p.t.measure(&text, style(13., 500., k.fg)) + 32. + aw;
        let r = Rect::new(SIDE_W + (w - SIDE_W - tw) / 2., h - FOOT_H - 52., tw, 38.);
        overlay_shadow(p.c, r, 19.);
        p.c.fill_rounded(r, 19., k.menu);
        p.c.stroke_rounded(r, 19., 1., k.line_strong);
        self.widgets.push((r, Hit::Block));
        p.text(r.x + 17., r.y + 24., &text, 13., 500., k.fg);
        if undo {
            let b = Rect::new(r.x + r.w - aw - 5., r.y + 5., aw, 28.);
            if self.hovered(&Hit::Undo) {
                p.c.fill_rounded(b, 14., k.accent_soft);
            }
            p.text_c(b.x + b.w / 2., b.y + 18.5, action, 13., 700., k.accent_text);
            self.widgets.push((b, Hit::Undo));
        }
    }

    fn paint_jobs(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        // Lo que tarda un parpadeo no enseña nada.
        let jobs: Vec<(usize, Progress, String, f32)> = self
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.job.started.elapsed() > Duration::from_millis(450))
            .map(|(i, r)| (i, r.job.progress(), self.job_title(&r.job.task), r.speed))
            .collect();
        let cw = 340.0_f32.min(w - SIDE_W - 24.);
        let mut y = h - FOOT_H - 12.;
        for (i, j, title, speed) in jobs.into_iter().rev().take(4) {
            y -= 88.;
            let r = Rect::new(w - cw - 14., y, cw, 80.);
            overlay_shadow(p.c, r, 14.);
            p.c.fill_rounded(r, 14., k.menu);
            p.c.stroke_rounded(r, 14., 1., k.line_strong);
            self.widgets.push((r, Hit::Block));
            let title = middle(p.t, &title, cw - 88., 13., 600.);
            p.text(r.x + 15., r.y + 25., &title, 13., 600., k.fg);
            self.icon_small(p, Rect::new(r.x + cw - 62., r.y + 9., 25., 25.), if j.paused { "Play" } else { "Pause" }, Hit::Pause(i));
            self.icon_small(p, Rect::new(r.x + cw - 35., r.y + 9., 25., 25.), "X", Hit::CancelJob(i));
            let part = if j.total_bytes > 0 { j.bytes as f32 / j.total_bytes as f32 } else { j.items as f32 / j.total_items.max(1) as f32 };
            bar(p.c, Rect::new(r.x + 15., r.y + 40., cw - 30., 6.), if j.counting { 0. } else { part }, k);
            let detail = if j.paused {
                tr("En pausa").to_string()
            } else if j.counting {
                tr("Contando…").into()
            } else if j.flushing {
                tr("Terminando de escribir en el disco…").into()
            } else if j.total_bytes > 0 {
                let mut text = trf("{} de {}", &[&bytes(j.bytes), &bytes(j.total_bytes)]);
                if speed > 1. {
                    let left = Duration::from_secs_f32((j.total_bytes.saturating_sub(j.bytes)) as f32 / speed);
                    text = format!("{text} · {}/s · {}", bytes(speed as u64), trf("quedan {}", &[&lasts(left)]));
                }
                text
            } else {
                trf("{} de {}", &[&j.items, &j.total_items])
            };
            let detail = ellipsis(p.t, &detail, cw - 30., 12., 400.);
            p.text(r.x + 15., r.y + 66., &detail, 12., 400., k.muted);
        }
    }

    fn job_title(&self, task: &Task) -> String {
        let what = |list: &[PathBuf]| if list.len() == 1 { format!("«{}»", name_of(&list[0])) } else { count(list.len()) };
        match task {
            Task::Copy { from, .. } => trf("Copiando {}", &[&what(from)]),
            Task::Move { from, .. } => trf("Moviendo {}", &[&what(from)]),
            Task::Trash(_) => tr("Moviendo a la papelera").into(),
            Task::Restore(_) => tr("Recuperando de la papelera").into(),
            Task::Delete(_) | Task::Purge(_) => tr("Eliminando").into(),
            Task::Undo(_) => tr("Deshaciendo").into(),
        }
    }

    // ── Ventanas de aviso ────────────────────────────────────────────────────

    /// Fondo oscuro y tarjeta centrada; lo de atrás deja de responder.
    fn card(&mut self, p: &mut P, w: f32, h: f32, cw: f32, ch: f32) -> Rect {
        let k = p.k;
        p.c.fill_rect(Rect::new(0., 0., w, h), Color::BLACK.with_alpha(0.45));
        self.widgets.push((Rect::new(0., 0., w, h), Hit::Block));
        let (cw, ch) = (cw.min(w - 24.), ch.min(h - 16.));
        let r = Rect::new(((w - cw) / 2.).round(), ((h - ch) / 2.).round(), cw, ch);
        overlay_shadow(p.c, r, 18.);
        p.c.fill_rounded(r, 18., k.menu);
        p.c.stroke_rounded(r, 18., 1., k.line_strong);
        r
    }

    /// Botones de derecha a izquierda; el primero es el principal.
    fn buttons(&mut self, p: &mut P, card: Rect, all: &[(&str, Hit, Option<u32>)]) {
        let mut right = card.x + card.w - 18.;
        for (i, (label, hit, color)) in all.iter().enumerate() {
            let bw = (p.t.measure(label, style(13.5, 600., Color::WHITE)) + 30.).max(88.);
            let r = Rect::new(right - bw, card.y + card.h - 52., bw, 34.);
            let hover = self.hovered(hit);
            if let Some(color) = color {
                let base = Color::hex(*color);
                p.c.fill_rounded(r, 11., if hover { base.mix(Color::WHITE, 0.88) } else { base });
                p.text_c(r.x + r.w / 2., r.y + 22., label, 13.5, 600., Color::WHITE);
            } else if i == 0 {
                primary(p, r, label, None, true, hover);
            } else {
                secondary(p, r, label, hover);
            }
            self.widgets.push((r, hit.clone()));
            right = r.x - 8.;
        }
    }

    fn paint_modal(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let Some(modal) = self.modal.take() else { return };
        match &modal {
            Modal::Confirm(what) => {
                let r = self.card(p, w, h, 430., 178.);
                let (title, body, action) = match what {
                    Confirm::Close => (
                        tr("Hay copias en marcha").to_string(),
                        tr("Si cierras ahora se cancelan. Lo que ya se copió se queda.").to_string(),
                        tr("Cancelar y cerrar"),
                    ),
                    Confirm::Delete(list) => (
                        if list.len() == 1 { trf("¿Eliminar «{}» para siempre?", &[&name_of(&list[0])]) } else { trf("¿Eliminar {} elementos para siempre?", &[&list.len()]) },
                        tr("No pasa por la papelera y no se puede deshacer.").to_string(),
                        tr("Eliminar"),
                    ),
                    Confirm::Purge(list) => (
                        if list.len() == 1 { trf("¿Eliminar «{}» para siempre?", &[&name_of(&list[0].original)]) } else { trf("¿Eliminar {} elementos para siempre?", &[&list.len()]) },
                        tr("Esto no se puede deshacer.").to_string(),
                        tr("Eliminar"),
                    ),
                };
                let y = p.wrap_bold(r.x + 22., r.y + 38., r.w - 44., &title);
                p.wrap(r.x + 22., y + 4., r.w - 44., &body, 13., k.muted, 18.);
                self.buttons(p, r, &[(action, Hit::Confirm, Some(DANGER)), (tr("Cancelar"), Hit::Dismiss, None)]);
            }
            Modal::Notice { title, lines } => {
                let r = self.card(p, w, h, 460., 130. + lines.len() as f32 * 36.);
                let mut y = p.wrap_bold(r.x + 22., r.y + 38., r.w - 44., title) + 4.;
                for line in lines {
                    y = p.wrap(r.x + 22., y, r.w - 44., line, 13., k.muted, 18.);
                }
                self.buttons(p, r, &[(tr("Entendido"), Hit::Dismiss, None)]);
            }
            Modal::OpenWith { files, apps, chosen, top, always, .. } => {
                let rows = apps.len().min(super::APPS_SHOWN);
                let r = self.card(p, w, h, 400., 176. + rows as f32 * 42.);
                let title = if files.len() == 1 { trf("Abrir «{}» con", &[&name_of(&files[0])]) } else { trf("Abrir {} con", &[&count(files.len())]) };
                let title = middle(p.t, &title, r.w - 44., 16., 700.);
                p.text(r.x + 22., r.y + 38., &title, 16., 700., k.fg);
                let mut y = r.y + 56.;
                for (i, app) in apps.iter().enumerate().skip(*top).take(rows) {
                    let row = Rect::new(r.x + 14., y, r.w - 28., 40.);
                    if i == *chosen {
                        p.c.fill_rounded(row, 10., k.accent_soft);
                        p.c.stroke_rounded(row, 10., 1.5, k.accent);
                    } else if self.hovered(&Hit::App(i)) {
                        p.c.fill_rounded(row, 10., k.card);
                    }
                    let slot = Rect::new(row.x + 9., row.y + 6., 28., 28.);
                    match crate::app_icons::image(&app.icon, 56) {
                        Some(image) => p.c.draw_canvas_scaled(&image, slot, 1.),
                        None => {
                            icon::draw(p.c, "LayoutGrid", Rect::new(slot.x + 4., slot.y + 4., 20., 20.), 1.8, k.muted);
                        }
                    }
                    let name = ellipsis(p.t, &app.name, row.w - 60., 13.5, 500.);
                    p.text(row.x + 48., row.y + 25., &name, 13.5, 500., k.fg);
                    self.widgets.push((row, Hit::App(i)));
                    y += 42.;
                }
                self.checkbox(p, Rect::new(r.x + 20., y + 10., r.w - 40., 26.), tr("Usar siempre esta app para este tipo"), *always, Hit::Always);
                self.buttons(p, r, &[(tr("Abrir"), Hit::Confirm, None), (tr("Cancelar"), Hit::Dismiss, None)]);
            }
            Modal::Info { entry, owner, items } => self.paint_info(p, w, h, entry, owner, *items),
        }
        self.modal = Some(modal);
    }

    fn checkbox(&mut self, p: &mut P, r: Rect, label: &str, on: bool, hit: Hit) {
        let k = p.k;
        let b = Rect::new(r.x + 2., r.y + 4., 18., 18.);
        p.c.fill_rounded(b, 5., if on { k.accent } else { k.track });
        if on {
            icon::draw(p.c, "Check", Rect::new(b.x + 3., b.y + 3., 12., 12.), 3., Color::WHITE);
        } else {
            p.c.stroke_rounded(b, 5., 1., k.line_strong);
        }
        let label = ellipsis(p.t, label, r.w - 34., 13., 500.);
        p.text(r.x + 30., r.y + 18., &label, 13., 500., k.fg);
        self.widgets.push((r, hit));
    }

    fn paint_info(&mut self, p: &mut P, w: f32, h: f32, e: &Entry, owner: &str, items: usize) {
        let k = p.k;
        let mut rows = vec![(tr("Tipo"), list::kind_label(e))];
        if e.is_dir {
            let size = self.sizes.known.get(&e.path).map_or_else(|| tr("Midiendo…").into(), |s| bytes(*s));
            rows.push((tr("Tamaño"), format!("{size} · {}", count(items))));
        } else {
            rows.push((tr("Tamaño"), bytes(e.size)));
        }
        let trashed = self.trash.iter().find(|t| t.file == e.path);
        let place = trashed.map_or(&e.path, |t| &t.original).parent().unwrap_or(Path::new("/")).display().to_string();
        rows.push((if trashed.is_some() { tr("Dónde estaba") } else { tr("Dónde está") }, place));
        if let Ok(target) = std::fs::read_link(&e.path) {
            rows.push((tr("Enlace a"), target.display().to_string()));
        }
        rows.push((if trashed.is_some() { tr("Eliminado") } else { tr("Modificado") }, when(e.modified, self.prefs.clock_24h)));
        if !owner.is_empty() {
            rows.push((tr("Pertenece a"), owner.into()));
        }
        let may = |shift: u32| match (e.mode >> shift) & 6 {
            6 => tr("leer y escribir"),
            4 => tr("solo leer"),
            2 => tr("solo escribir"),
            _ => tr("nada"),
        };
        rows.push((tr("Permisos"), trf("Dueño: {} · Los demás: {}", &[&may(6), &may(0)])));
        let runnable = !e.is_dir && trashed.is_none();
        let r = self.card(p, w, h, 460., 178. + rows.len() as f32 * 25. + if runnable { 32. } else { 0. });
        let mut c = Canvas::new(60, 60);
        self.paint_art(&mut c, e, Rect::new(0., 0., 60., 60.), 1.);
        p.c.draw_canvas(&c, r.x as i32 + 20, r.y as i32 + 20);
        let (one, two) = two_lines(p.t, &e.name, r.w - 120., 16., 700.);
        let y = r.y + if two.is_some() { 45. } else { 56. };
        p.text(r.x + 94., y, &one, 16., 700., k.fg);
        if let Some(two) = two {
            p.text(r.x + 94., y + 21., &two, 16., 700., k.fg);
        }
        let mut y = r.y + 112.;
        for (title, value) in rows {
            p.text_r(r.x + 118., y, title, 12.5, 500., k.muted);
            let value = middle(p.t, &value, r.w - 152., 12.5, 500.);
            p.text(r.x + 132., y, &value, 12.5, 500., k.fg);
            y += 25.;
        }
        if runnable {
            self.checkbox(p, Rect::new(r.x + 130., y - 12., r.w - 150., 26.), tr("Se puede ejecutar como programa"), e.mode & 0o111 != 0, Hit::Executable);
        }
        self.buttons(p, r, &[(tr("Listo"), Hit::Dismiss, None)]);
    }

    fn paint_clash(&mut self, p: &mut P, w: f32, h: f32, progress: &Progress) {
        let k = p.k;
        let Some(clash) = &progress.clash else { return };
        let more = progress.more_clashes;
        let r = self.card(p, w, h, 520., 292. + if more > 0 { 34. } else { 0. });
        let title = trf("Ya hay un «{}» en «{}»", &[&name_of(&clash.to), &self.label(clash.to.parent().unwrap_or(Path::new("/")))]);
        let title = middle(p.t, &title, r.w - 44., 16., 700.);
        p.text(r.x + 22., r.y + 38., &title, 16., 700., k.fg);
        p.text(r.x + 22., r.y + 60., tr("Si lo reemplazas, el de antes va a la papelera."), 13., 400., k.muted);
        let pair = [Entry::read(clash.from.clone()), Entry::read(clash.to.clone())];
        let time = |i: usize| pair[i].as_ref().and_then(|e| e.modified);
        let half = (r.w - 54.) / 2.;
        for (i, title) in [tr("El que llega"), tr("El que ya está")].into_iter().enumerate() {
            let b = Rect::new(r.x + 22. + (half + 10.) * i as f32, r.y + 78., half, 134.);
            p.c.fill_rounded(b, 12., k.card);
            p.text(b.x + 14., b.y + 24., title, 12.5, 600., k.muted);
            let Some(e) = &pair[i] else { continue };
            let mut c = Canvas::new(52, 52);
            self.paint_art(&mut c, e, Rect::new(0., 0., 52., 52.), 1.);
            p.c.draw_canvas(&c, b.x as i32 + 12, b.y as i32 + 38);
            let size = if e.is_dir { tr("Carpeta").into() } else { bytes(e.size) };
            p.text(b.x + 76., b.y + 60., &size, 13., 600., k.fg);
            let date = ellipsis(p.t, &when(e.modified, self.prefs.clock_24h), b.w - 86., 12.5, 400.);
            p.text(b.x + 76., b.y + 80., &date, 12.5, 400., k.muted);
            if time(i) > time(1 - i) {
                p.text(b.x + 14., b.y + 118., tr("Más reciente"), 12., 600., k.accent_text);
            } else if i == 0 && time(0) == time(1) && pair[1].as_ref().is_some_and(|o| o.size == e.size) && !e.is_dir {
                p.text(b.x + 14., b.y + 118., tr("Parecen iguales"), 12., 600., k.accent_text);
            }
        }
        if more > 0 {
            let label = if more == 1 { tr("Hacer lo mismo con el otro").into() } else { trf("Hacer lo mismo con los otros {}", &[&more]) };
            self.checkbox(p, Rect::new(r.x + 20., r.y + 222., r.w - 40., 26.), &label, self.all_clashes, Hit::SameForAll);
        }
        self.buttons(
            p,
            r,
            &[
                (tr("Reemplazar"), Hit::Answer(Answer::Replace), None),
                (tr("Conservar los dos"), Hit::Answer(Answer::KeepBoth), None),
                (tr("Omitir"), Hit::Answer(Answer::Skip), None),
            ],
        );
    }

    fn paint_quick(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let Some(mut quick) = self.quick.take() else { return };
        let e = quick.entry.clone();
        let (max_w, max_h) = (w - 60., h - 44.);
        // Una foto manda en el tamaño de la tarjeta.
        let (cw, ch) = match &quick.content {
            Some(Preview::Image(c, _)) => {
                let scale = ((max_w - 24.) / c.width as f32).min((max_h - 64.) / c.height as f32).min(1.);
                ((c.width as f32 * scale).max(340.) + 24., (c.height as f32 * scale).max(120.) + 64.)
            }
            Some(Preview::Text(_)) => (max_w.min(820.), max_h),
            _ => (460., 270.),
        };
        let r = self.card(p, w, h, cw, ch);
        // Un clic fuera la cierra.
        self.widgets.push((Rect::new(0., 0., w, h), Hit::Dismiss));
        self.widgets.push((r, Hit::Block));
        self.icon_small(p, Rect::new(r.x + 10., r.y + 11., 28., 28.), "X", Hit::Dismiss);
        let mut right = r.x + r.w - 12.;
        if !self.in_trash() {
            let label = tr("Abrir");
            let bw = p.t.measure(label, style(13.5, 600., k.fg)) + 28.;
            let b = Rect::new(right - bw, r.y + 10., bw, 30.);
            secondary(p, b, label, self.hovered(&Hit::QuickOpen));
            self.widgets.push((b, Hit::QuickOpen));
            right = b.x - 8.;
        }
        let title = middle(p.t, &e.name, right - r.x - 52., 14., 650.);
        p.text(r.x + 46., r.y + 30., &title, 14., 650., k.fg);
        let body = Rect::new(r.x, r.y + 50., r.w, r.h - 52.);
        let photo = Rect::new(r.x + 12., r.y + 52., r.w - 24., r.h - 64.);
        match &quick.content {
            Some(Preview::Image(c, (iw, ih))) => {
                let scale = (photo.w / c.width as f32).min(photo.h / c.height as f32).min(1.);
                let (iw2, ih2) = (c.width as f32 * scale, c.height as f32 * scale);
                p.c.draw_canvas_scaled(c, Rect::new(photo.x + (photo.w - iw2) / 2., photo.y + (photo.h - ih2) / 2., iw2, ih2), 1.);
                corner_note(p, photo, &format!("{iw} × {ih}"));
            }
            Some(Preview::Text(lines)) => {
                let lh = 18.;
                quick.scroll = quick.scroll.min((lines.len() as f32 * lh + 24. - body.h).max(0.));
                let mut c = Canvas::new(body.w as usize, body.h as usize);
                let first = (quick.scroll / lh) as usize;
                for (i, line) in lines.iter().enumerate().skip(first).take((body.h / lh) as usize + 2) {
                    let y = 20. + i as f32 * lh - quick.scroll;
                    p.t.draw(&mut c, 18., y, &line.replace('\t', "    "), style(12.5, 420., k.fg));
                }
                p.c.draw_canvas(&c, body.x as i32, body.y as i32);
            }
            other => {
                let mut c = Canvas::new(112, 112);
                self.paint_art(&mut c, &e, Rect::new(0., 0., 112., 112.), 1.);
                p.c.draw_canvas(&c, r.x as i32 + 30, r.y as i32 + 92);
                let x = r.x + 170.;
                let mut lines = vec![list::kind_label(&e)];
                match other {
                    Some(Preview::Folder { dirs, files, bytes: b }) => {
                        lines.push(bytes(*b));
                        lines.push(if *dirs == 1 { tr("1 carpeta").into() } else { trf("{} carpetas", &[dirs]) });
                        lines.push(if *files == 1 { tr("1 archivo").into() } else { trf("{} archivos", &[files]) });
                    }
                    Some(_) => lines.push(bytes(e.size)),
                    None => lines.push(tr("Cargando…").into()),
                }
                lines.push(when(e.modified, self.prefs.clock_24h));
                let mut y = r.y + 160. - lines.len() as f32 * 11.;
                for (i, line) in lines.iter().enumerate() {
                    let (size, color) = if i == 0 { (14.5, k.fg) } else { (13., k.muted) };
                    p.text(x, y, line, size, if i == 0 { 600. } else { 450. }, color);
                    y += 23.;
                }
            }
        }
        self.quick = Some(quick);
    }
}

/// Nota pequeña en una esquina de la foto.
fn corner_note(p: &mut P, r: Rect, text: &str) {
    let w = p.t.measure(text, style(11.5, 500., Color::WHITE)) + 16.;
    let b = Rect::new(r.x + r.w - w - 10., r.y + r.h - 30., w, 21.);
    p.c.fill_rounded(b, 7., Color::BLACK.with_alpha(0.55));
    p.text(b.x + 8., b.y + 14.5, text, 11.5, 500., Color::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    #[test]
    fn los_nombres_largos_conservan_la_extension() {
        let cut = middle(&mut NoText, "informe anual de resultados 2026.pdf", 120., 12., 400.);
        assert!(cut.ends_with("026.pdf") && cut.contains('…') && cut.starts_with("inf"), "{cut}");
        assert_eq!(middle(&mut NoText, "corto.txt", 200., 12., 400.), "corto.txt");
        let (one, two) = two_lines(&mut NoText, "vacaciones en la playa.jpg", 100., 12., 400.);
        assert_eq!((one.as_str(), two.as_deref()), ("vacaciones en", Some("la playa.jpg")));
        // Una sola letra más ancha que el hueco no se queda en bucle ni vacía.
        assert_eq!(two_lines(&mut NoText, "ññ", 1., 12., 400.).0, "ñ");
    }

    #[test]
    fn tiempo_que_falta() {
        assert_eq!(lasts(Duration::from_secs(20)), "20 s");
        assert_eq!(lasts(Duration::from_secs(61)), "2 min");
        assert_eq!(lasts(Duration::from_secs(3900)), "1 h 5 min");
    }
}
