//! Preguntas del sistema en nombre de una app: permitir algo, o con qué abrir.

use crate::app_window::{AppUi, Cursor, Key};
use crate::apps::AppEntry;
use crate::desktop_render::TextPainter;
use crate::file_dialog::{primary, secondary};
use crate::paint::{Canvas, Rect};
use crate::preferences::Desktop;
use crate::settings::{Kit, P, ellipsis, toggle};

#[derive(Debug, Clone)]
pub struct Choice {
    /// Valor que se devuelve.
    pub id: String,
    pub title: String,
    pub detail: String,
    pub art: Art,
}

#[derive(Debug, Clone)]
pub enum Art {
    /// Icono de una app por su id del catálogo.
    App(String),
    /// Glifo lucide.
    Glyph(String),
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub title: String,
    pub heading: String,
    pub body: String,
    pub icon: String,
    pub accept: String,
    pub deny: String,
    /// Sin opciones es una pregunta de sí o no.
    pub choices: Vec<Choice>,
    pub multiple: bool,
    pub selected: Vec<usize>,
    /// Texto del interruptor («Usar siempre»), si lo hay.
    pub remember: Option<String>,
    /// Intro acepta aunque no haya opciones: solo si lo pidió la propia persona.
    pub enter: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    Choice(usize),
    Remember,
    Deny,
    Accept,
}

pub struct Prompt {
    req: Request,
    prefs: Desktop,
    remember: bool,
    widgets: Vec<(Rect, Action)>,
    hover: Option<Action>,
    scroll: f32,
    max_scroll: f32,
    dirty: bool,
    finished: bool,
    accepted: bool,
}

const ROW: f32 = 56.;

impl Prompt {
    pub fn new(req: Request, prefs: Desktop) -> Self {
        Self {
            req,
            prefs,
            remember: false,
            widgets: Vec::new(),
            hover: None,
            scroll: 0.,
            max_scroll: 0.,
            dirty: true,
            finished: false,
            accepted: false,
        }
    }

    /// Ids elegidos y si se pidió recordarlo; `None` si se rechazó.
    pub fn result(&self) -> Option<(Vec<&str>, bool)> {
        self.accepted.then(|| {
            (self.req.selected.iter().map(|i| self.req.choices[*i].id.as_str()).collect(), self.remember)
        })
    }

    fn ready(&self) -> bool {
        self.req.choices.is_empty() || !self.req.selected.is_empty()
    }

    fn finish(&mut self, accepted: bool) {
        if !accepted || self.ready() {
            self.accepted = accepted;
            self.finished = true;
        }
    }

    fn pick(&mut self, i: usize) {
        if !self.req.multiple {
            self.req.selected = vec![i];
        } else if let Some(at) = self.req.selected.iter().position(|s| *s == i) {
            self.req.selected.remove(at);
        } else {
            self.req.selected.push(i);
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<&Action> {
        self.widgets
            .iter()
            .rev()
            .find(|(r, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            .map(|(_, a)| a)
    }

    fn paint_choices(&mut self, p: &mut P, area: Rect) {
        let k = p.k;
        let total = self.req.choices.len() as f32 * (ROW + 6.);
        self.max_scroll = (total - area.h).max(0.);
        self.scroll = self.scroll.clamp(0., self.max_scroll);
        let mut view = Canvas::new(area.w as usize, area.h as usize);
        for (i, choice) in self.req.choices.iter().enumerate() {
            let r = Rect::new(0., i as f32 * (ROW + 6.) - self.scroll, area.w, ROW);
            if r.y > area.h || r.y + r.h < 0. {
                continue;
            }
            let on = self.req.selected.contains(&i);
            let mut q = P { c: &mut view, t: p.t, k };
            q.c.fill_rounded(r, 14., if on { k.accent_soft } else if self.hover == Some(Action::Choice(i)) { k.card_hover } else { k.card });
            if on {
                q.c.stroke_rounded(r, 14., 1.5, k.accent);
            }
            let tile = Rect::new(r.x + 10., r.y + 9., 38., 38.);
            match &choice.art {
                Art::App(id) => crate::desktop_render::draw_app_icon(q.c, tile, id, &choice.title, q.t),
                Art::Glyph(name) => {
                    q.c.fill_rounded(tile, 11., k.accent_soft);
                    crate::icon::draw(q.c, name, Rect::new(tile.x + 9.5, tile.y + 9.5, 19., 19.), 2., k.accent_text);
                }
            }
            let title = ellipsis(q.t, &choice.title, r.w - 110., 14., 600.);
            let base = if choice.detail.is_empty() { r.y + 33. } else { r.y + 25. };
            q.text(r.x + 60., base, &title, 14., 600., k.fg);
            let detail = ellipsis(q.t, &choice.detail, r.w - 110., 12., 400.);
            q.text(r.x + 60., r.y + 42., &detail, 12., 400., k.muted);
            if on {
                crate::icon::draw(q.c, "Check", Rect::new(r.x + r.w - 32., r.y + 19., 18., 18.), 2.4, k.accent_text);
            }
            let (y0, y1) = (r.y.max(0.), (r.y + r.h).min(area.h));
            self.widgets.push((Rect::new(area.x, area.y + y0, area.w, y1 - y0), Action::Choice(i)));
        }
        p.c.draw_canvas(&view, area.x as i32, area.y as i32);
        if self.max_scroll > 0. {
            let bar = (area.h * area.h / total).max(28.);
            let y = area.y + (area.h - bar) * self.scroll / self.max_scroll;
            p.c.fill_rounded(Rect::new(area.x + area.w + 6., y, 4., bar), 2., k.line_strong);
        }
    }
}

/// Opciones «Abrir con» a partir del catálogo; `ids` limita y ordena.
pub fn app_choices(catalog: &[AppEntry], ids: &[String]) -> Vec<Choice> {
    ids.iter()
        .filter_map(|id| catalog.iter().find(|a| a.desktop_id == *id))
        .map(|a| Choice { id: a.desktop_id.clone(), title: a.name.clone(), detail: a.generic.clone(), art: Art::App(a.id.clone()) })
        .collect()
}

impl AppUi for Prompt {
    fn title(&self) -> String {
        self.req.title.clone()
    }
    fn app_id(&self) -> &str {
        crate::DIALOG_APP_ID
    }
    fn size(&self) -> (u32, u32) {
        if self.req.choices.is_empty() {
            return (440, 210);
        }
        let rows = self.req.choices.len().clamp(2, 5) as u32;
        (480, 190 + rows * (ROW as u32 + 6) + if self.req.remember.is_some() { 44 } else { 0 })
    }
    fn min_size(&self) -> (u32, u32) {
        self.size()
    }
    fn paint(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let theme = crate::preferences::theme(&self.prefs);
        let k = Kit::new(&theme);
        let (wf, hf) = (w as f32, h as f32);
        let mut c = Canvas::new(w as usize, h as usize);
        self.widgets.clear();
        let mut p = P { c: &mut c, t: text, k: &k };
        let x = 24.;
        let tile = Rect::new(x, 22., 48., 48.);
        p.c.fill_rounded(tile, 14., k.accent_soft);
        crate::icon::draw(p.c, &self.req.icon, Rect::new(tile.x + 12., tile.y + 12., 24., 24.), 2., k.accent_text);
        let tx = tile.x + 64.;
        let tw = wf - tx - 24.;
        let end = if self.req.choices.is_empty() {
            let y = p.wrap_bold(tx, 40., tw, &self.req.heading);
            p.wrap(tx, y + 4., tw, &self.req.body, 13.5, k.muted, 20.)
        } else {
            let heading = ellipsis(p.t, &self.req.heading, tw, 16., 700.);
            p.text(tx, 42., &heading, 16., 700., k.fg);
            let body = ellipsis(p.t, &self.req.body, tw, 13., 400.);
            p.text(tx, 62., &body, 13., 400., k.muted);
            88.
        };
        let foot = hf - 56.;
        let mut bottom = foot - 10.;
        if let Some(label) = self.req.remember.clone() {
            let r = Rect::new(x, foot - 44., wf - 2. * x, 32.);
            let label = ellipsis(p.t, &label, r.w - 60., 13.5, 500.);
            p.text(r.x, r.y + 21., &label, 13.5, 500., k.fg);
            toggle(p.c, Rect::new(r.x + r.w - 42., r.y + 4., 42., 24.), self.remember, &k);
            self.widgets.push((r, Action::Remember));
            bottom = r.y - 8.;
        }
        if !self.req.choices.is_empty() {
            self.paint_choices(&mut p, Rect::new(x, end, wf - 2. * x, (bottom - end).max(1.)));
        }
        let half = (wf - 2. * x - 10.) / 2.;
        let r = Rect::new(x, foot, half, 38.);
        secondary(&mut p, r, &self.req.deny, self.hover == Some(Action::Deny));
        self.widgets.push((r, Action::Deny));
        let r = Rect::new(x + half + 10., foot, half, 38.);
        primary(&mut p, r, &self.req.accept, None, self.ready(), self.hover == Some(Action::Accept));
        if self.ready() {
            self.widgets.push((r, Action::Accept));
        }
        c
    }
    fn pointer(&mut self, x: f32, y: f32) -> Cursor {
        let hover = self.hit(x, y).cloned();
        if hover != self.hover {
            self.hover = hover;
            self.dirty = true;
        }
        if self.hover.is_some() { Cursor::Pointer } else { Cursor::Default }
    }
    fn press(&mut self, x: f32, y: f32, double: bool, _: bool) {
        self.dirty = true;
        match self.hit(x, y).cloned() {
            Some(Action::Choice(i)) if double && !self.req.multiple => {
                self.pick(i);
                self.finish(true);
            }
            Some(Action::Choice(i)) => self.pick(i),
            Some(Action::Remember) => self.remember = !self.remember,
            Some(Action::Deny) => self.finish(false),
            Some(Action::Accept) => self.finish(true),
            None => {}
        }
    }
    fn scroll(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).clamp(0., self.max_scroll);
        self.dirty = true;
    }
    fn key(&mut self, key: Key) {
        self.dirty = true;
        let n = self.req.choices.len();
        match key {
            Key::Escape => self.finish(false),
            // Un permiso no se concede por accidente con Intro.
            Key::Enter if n > 0 || self.req.enter => self.finish(true),
            Key::Up | Key::Down if n > 0 && !self.req.multiple => {
                let next = match self.req.selected.first() {
                    Some(i) if key == Key::Up => i.saturating_sub(1),
                    Some(i) => (i + 1).min(n - 1),
                    None => 0,
                };
                self.req.selected = vec![next];
                let top = next as f32 * (ROW + 6.);
                self.scroll = self.scroll.min(top).max(top - 3. * (ROW + 6.));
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
        self.finish(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    fn click(p: &mut Prompt, a: Action) {
        let (w, h) = p.size();
        p.paint(w, h, &mut NoText);
        let r = p.widgets.iter().find(|(_, x)| *x == a).unwrap_or_else(|| panic!("falta {a:?}")).0;
        assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= w as f32 && r.y + r.h <= h as f32);
        p.press(r.x + r.w / 2., r.y + r.h / 2., false, false);
    }

    #[test]
    fn permission_needs_a_click() {
        let req = Request { accept: "Permitir".into(), deny: "No permitir".into(), ..Request::default() };
        let mut p = Prompt::new(req.clone(), Desktop::default());
        p.key(Key::Enter);
        assert!(!p.finished());
        click(&mut p, Action::Accept);
        assert!(p.result().is_some());
        let mut p = Prompt::new(req, Desktop::default());
        p.key(Key::Escape);
        assert!(p.finished() && p.result().is_none());
    }

    #[test]
    fn picks_one_and_remembers() {
        let choice = |id: &str| Choice { id: id.into(), title: id.into(), detail: String::new(), art: Art::Glyph("Globe".into()) };
        let req = Request { choices: vec![choice("a"), choice("b")], remember: Some("Siempre".into()), ..Request::default() };
        let mut p = Prompt::new(req, Desktop::default());
        p.key(Key::Enter);
        assert!(!p.finished(), "sin elegir no se acepta");
        click(&mut p, Action::Choice(0));
        click(&mut p, Action::Choice(1));
        click(&mut p, Action::Remember);
        click(&mut p, Action::Accept);
        assert_eq!(p.result(), Some((vec!["b"], true)));
    }
}
