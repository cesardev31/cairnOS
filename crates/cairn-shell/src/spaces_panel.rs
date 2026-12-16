//! Panel de escritorios: popover de vidrio que nace del selector de la barra.
//!
//! Muestra cada escritorio como una miniatura real (fondo + capturas de sus
//! ventanas en su posición) y la lista de ventanas del escritorio activo con
//! sus acciones. Geometría, dibujo y zonas de clic salen del mismo cálculo.

use crate::i18n::tr;
use cairn_theme::motion::{MotionSpec, SpringIntegrator};

use crate::desktop_render::{TextPainter, TextStyle};
use crate::paint::{Canvas, Color, Rect, Shadow};

const PAD: f32 = 18.0;
const RADIUS: f32 = 22.0;
const HEADER_H: f32 = 34.0;
const CARD_W: f32 = 176.0;
const CARD_GAP: f32 = 12.0;
const LABEL_H: f32 = 26.0;
const SECTION_H: f32 = 22.0;
const ROW_H: f32 = 40.0;
const ROW_GAP: f32 = 4.0;
const ACTION: f32 = 28.0;
const MAX_ROWS: usize = 6;
const MIN_W: f32 = 460.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Focus,
    Move,
    Maximize,
    Minimize,
    Close,
}

const ACTIONS: [(RowAction, &str); 4] = [
    (RowAction::Move, "ArrowRight"),
    (RowAction::Maximize, "Maximize2"),
    (RowAction::Minimize, "Minus"),
    (RowAction::Close, "X"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelHit {
    New,
    Activate(usize),
    Remove(usize),
    Row(usize, RowAction),
    Inside,
    Outside,
}

/// Geometría en coordenadas locales del panel (origen en su esquina).
#[derive(Debug, Clone, PartialEq)]
pub struct PanelLayout {
    /// Rectángulo del panel en la salida.
    pub rect: Rect,
    /// Punto de la salida desde el que crece (centro del selector).
    pub anchor: (f32, f32),
    pub new_button: Rect,
    pub thumbs: Vec<Rect>,
    pub removes: Vec<Rect>,
    pub section_y: f32,
    pub rows: Vec<Rect>,
    pub actions: Vec<[Rect; 4]>,
}

pub fn layout(output: (f32, f32), switcher: Rect, spaces: usize, rows: usize) -> PanelLayout {
    let (ow, oh) = output;
    let n = spaces.max(1) as f32;
    let max_w = (ow - 24.0).max(MIN_W.min(ow));
    let card_w = CARD_W.min((max_w - PAD * 2.0 - (n - 1.0) * CARD_GAP) / n).max(96.0);
    let thumb_h = (card_w * oh / ow.max(1.0)).round();
    let w = (PAD * 2.0 + n * card_w + (n - 1.0) * CARD_GAP).max(MIN_W).min(max_w);
    let shown = rows.clamp(1, MAX_ROWS) as f32;
    let cards_y = PAD + HEADER_H + 8.0;
    let section_y = cards_y + thumb_h + LABEL_H + 14.0;
    let rows_y = section_y + SECTION_H + 6.0;
    let h = rows_y + shown * ROW_H + (shown - 1.0) * ROW_GAP + PAD;
    let x = (switcher.x + switcher.w * 0.5 - w * 0.5).clamp(12.0, (ow - w - 12.0).max(12.0));
    let rect = Rect::new(x, switcher.y + switcher.h + 14.0, w, h);
    let thumbs: Vec<Rect> = (0..spaces.max(1))
        .map(|i| Rect::new(PAD + i as f32 * (card_w + CARD_GAP), cards_y, card_w, thumb_h))
        .collect();
    let removes = thumbs
        .iter()
        .map(|t| Rect::new(t.x + t.w - 24.0, t.y + 6.0, 18.0, 18.0))
        .collect();
    let rows_rects: Vec<Rect> = (0..rows.min(MAX_ROWS))
        .map(|i| Rect::new(PAD, rows_y + i as f32 * (ROW_H + ROW_GAP), w - PAD * 2.0, ROW_H))
        .collect();
    let actions = rows_rects
        .iter()
        .map(|r| {
            std::array::from_fn(|k| {
                let x = r.x + r.w - 6.0 - (4 - k) as f32 * (ACTION + 2.0) + 2.0;
                Rect::new(x, r.y + (ROW_H - ACTION) * 0.5, ACTION, ACTION)
            })
        })
        .collect();
    PanelLayout {
        rect,
        anchor: (switcher.x + switcher.w * 0.5, switcher.y + switcher.h * 0.5),
        new_button: Rect::new(w - PAD - 92.0, PAD + 2.0, 92.0, 30.0),
        thumbs,
        removes,
        section_y,
        rows: rows_rects,
        actions,
    }
}

fn inside(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

impl PanelLayout {
    /// Zona bajo el punto `(x, y)` de la salida.
    pub fn hit(&self, x: f32, y: f32, can_remove: bool, can_move: bool) -> PanelHit {
        if !inside(&self.rect, x, y) {
            return PanelHit::Outside;
        }
        let (x, y) = (x - self.rect.x, y - self.rect.y);
        if inside(&self.new_button, x, y) {
            return PanelHit::New;
        }
        for (i, thumb) in self.thumbs.iter().enumerate() {
            if can_remove && inside(&self.removes[i], x, y) {
                return PanelHit::Remove(i);
            }
            let card = Rect::new(thumb.x, thumb.y, thumb.w, thumb.h + LABEL_H);
            if inside(&card, x, y) {
                return PanelHit::Activate(i);
            }
        }
        for (i, row) in self.rows.iter().enumerate() {
            if !inside(row, x, y) {
                continue;
            }
            for (k, (action, _)) in ACTIONS.iter().enumerate() {
                if (can_move || *action != RowAction::Move) && inside(&self.actions[i][k], x, y) {
                    return PanelHit::Row(i, *action);
                }
            }
            return PanelHit::Row(i, RowAction::Focus);
        }
        PanelHit::Inside
    }
}

/// Ventana dentro de una miniatura.
pub struct ThumbWindow<'a> {
    /// Posición y tamaño en la salida.
    pub rect: Rect,
    pub image: Option<&'a Canvas>,
    pub app: &'a str,
}

pub struct PanelSpace<'a> {
    pub name: &'a str,
    pub active: bool,
    pub windows: Vec<ThumbWindow<'a>>,
}

pub struct PanelRow<'a> {
    /// Identificador del catálogo para el icono.
    pub id: &'a str,
    pub name: &'a str,
    pub title: &'a str,
}

pub struct PanelModel<'a> {
    pub output: (f32, f32),
    pub spaces: Vec<PanelSpace<'a>>,
    pub rows: Vec<PanelRow<'a>>,
    pub active_name: &'a str,
}

/// Apertura y resalte animados del panel.
#[derive(Debug, Clone)]
pub struct PanelAnim {
    pub open: bool,
    pub progress: SpringIntegrator,
    pub hover: PanelHit,
    pub hover_t: SpringIntegrator,
}

impl Default for PanelAnim {
    fn default() -> Self {
        Self {
            open: false,
            progress: SpringIntegrator::new(0.0, MotionSpec::DESKTOP_PANEL),
            hover: PanelHit::Outside,
            hover_t: SpringIntegrator::new(0.0, MotionSpec::TOGGLE),
        }
    }
}

impl PanelAnim {
    pub fn set_open(&mut self, open: bool, reduced: bool) {
        self.open = open;
        self.progress.set_target(if open { 1.0 } else { 0.0 }, reduced);
        if !open {
            self.hover = PanelHit::Outside;
        }
    }

    pub fn set_hover(&mut self, hit: PanelHit, reduced: bool) -> bool {
        if hit == self.hover {
            return false;
        }
        self.hover = hit;
        self.hover_t.value = 0.0;
        self.hover_t.velocity = 0.0;
        self.hover_t.set_target(1.0, reduced);
        true
    }

    /// Sigue visible mientras se cierra.
    pub fn visible(&self) -> bool {
        self.open || self.progress.value > 0.01
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let a = self.progress.step(dt, reduced);
        let b = self.hover_t.step(dt, reduced);
        a || b
    }
}

fn style(size: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px: size, weight, display: false, color }
}

fn ellipsize(text: &mut dyn TextPainter, value: &str, s: TextStyle, limit: f32) -> String {
    if text.measure(value, s) <= limit {
        return value.to_owned();
    }
    let mut chars: Vec<char> = value.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let c = chars.iter().collect::<String>().trim_end().to_owned() + "…";
        if text.measure(&c, s) <= limit {
            return c;
        }
    }
    String::new()
}

/// Dibuja el panel en `canvas` (la salida completa). Devuelve el rectángulo y
/// el radio actuales para la región de desenfoque.
pub fn draw(
    canvas: &mut Canvas,
    layout: &PanelLayout,
    model: &PanelModel,
    anim: &PanelAnim,
    accent: Color,
    wallpaper: &Canvas,
    text: &mut dyn TextPainter,
) -> (Rect, f32) {
    let p = anim.progress.value.clamp(0.0, 1.05);
    let alpha = p.min(1.0);
    // Velo ligero: el escritorio sigue a la vista.
    canvas.fill_rect_vgradient(
        Rect::new(0.0, 0.0, canvas.width as f32, canvas.height as f32),
        &[(0.0, Color::new(0.01, 0.01, 0.05, 0.22 * alpha)), (1.0, Color::new(0.01, 0.01, 0.05, 0.10 * alpha))],
    );
    let r = layout.rect;
    let mut panel = Canvas::new(r.w.ceil() as usize + 1, r.h.ceil() as usize + 1);
    let local = Rect::new(0.0, 0.0, r.w, r.h);
    draw_body(&mut panel, local, layout, model, anim, p, accent, wallpaper, text);
    // Crece desde el selector: escala y opacidad con muelle.
    let scale = 0.86 + 0.14 * p;
    let (ax, ay) = layout.anchor;
    let shown = Rect::new(
        ax + (r.x - ax) * scale,
        ay + (r.y - ay) * scale,
        r.w * scale,
        r.h * scale,
    );
    let radius = RADIUS * scale;
    canvas.drop_shadow(
        shown,
        radius,
        Shadow { offset_x: 0.0, offset_y: 28.0, blur: 64.0, spread: -10.0, color: Color::BLACK.with_alpha(0.50 * alpha) },
    );
    canvas.drop_shadow(
        shown,
        radius,
        Shadow { offset_x: 0.0, offset_y: 2.0, blur: 6.0, spread: 0.0, color: Color::BLACK.with_alpha(0.25 * alpha) },
    );
    let shown_px = Rect::new(shown.x, shown.y, panel.width as f32 * scale, panel.height as f32 * scale);
    canvas.draw_canvas_scaled(&panel, shown_px, alpha);
    (shown, radius)
}

#[allow(clippy::too_many_arguments)]
fn draw_body(
    c: &mut Canvas,
    r: Rect,
    layout: &PanelLayout,
    model: &PanelModel,
    anim: &PanelAnim,
    p: f32,
    accent: Color,
    wallpaper: &Canvas,
    text: &mut dyn TextPainter,
) {
    let top = Color::new(0.12, 0.13, 0.30, 0.80);
    let bottom = Color::new(0.05, 0.055, 0.15, 0.88);
    c.fill_rounded_with(r, RADIUS, |t| bottom.mix(top, t));
    c.inset_highlight(r, RADIUS, Color::WHITE.with_alpha(0.22));
    c.stroke_rounded(r, RADIUS, 1.0, Color::WHITE.with_alpha(0.12));
    // Reflejo suave del acento en la esquina superior.
    c.radial_glow(r.w * 0.18, 0.0, r.w * 0.5, accent.with_alpha(0.16), &[(0.0, 1.0), (1.0, 0.0)]);
    c.mask_rounded(r, RADIUS, 1.0);

    let white = Color::WHITE;
    let hover_t = anim.hover_t.value.clamp(0.0, 1.0);
    let content = ((p - 0.2) / 0.8).clamp(0.0, 1.0);
    let ink = |a: f32| white.with_alpha(a * content);

    // Cabecera.
    text.draw(c, PAD, PAD + 21.0, tr("Escritorios"), TextStyle { size_px: 17.0, weight: 700.0, display: true, color: ink(1.0) });
    let title_w = text.measure(tr("Escritorios"), TextStyle { size_px: 17.0, weight: 700.0, display: true, color: white });
    text.draw(c, PAD + title_w + 10.0, PAD + 21.0, "Ctrl+Alt+← →", style(11.0, 500.0, ink(0.45)));
    let nb = layout.new_button;
    let nh = if anim.hover == PanelHit::New { hover_t } else { 0.0 };
    c.drop_shadow(nb, nb.h * 0.5, Shadow { offset_x: 0.0, offset_y: 4.0, blur: 14.0, spread: -2.0, color: accent.with_alpha((0.45 + nh * 0.25) * content) });
    let light = accent.mix(white, 0.62 - nh * 0.12);
    c.fill_rounded_with(nb, nb.h * 0.5, |t| accent.mix(light, t).with_alpha(content));
    c.inset_highlight(nb, nb.h * 0.5, white.with_alpha(0.35 * content));
    crate::icon::draw(c, "Plus", Rect::new(nb.x + 12.0, nb.y + 8.0, 14.0, 14.0), 2.2, ink(1.0));
    text.draw(c, nb.x + 32.0, nb.y + 19.5, tr("Nuevo"), style(12.5, 650.0, ink(1.0)));

    // Miniaturas con entrada escalonada.
    let n = model.spaces.len();
    for (i, space) in model.spaces.iter().enumerate() {
        let t = ((p * 1.3 - i as f32 * 0.07 - 0.15) / 0.85).clamp(0.0, 1.0);
        if t <= 0.0 {
            continue;
        }
        let hovered = matches!(anim.hover, PanelHit::Activate(k) | PanelHit::Remove(k) if k == i);
        let h = if hovered { hover_t } else { 0.0 };
        let lift = (1.0 - t) * 12.0 - h * 2.0;
        let base = layout.thumbs[i];
        let thumb = Rect::new(base.x, base.y + lift, base.w, base.h);
        let mut mini = Canvas::new(thumb.w as usize, thumb.h as usize);
        mini.draw_canvas_scaled(wallpaper, Rect::new(0.0, 0.0, thumb.w, thumb.h), 1.0);
        let s = thumb.w / model.output.0.max(1.0);
        for win in &space.windows {
            let wr = Rect::new(win.rect.x * s, win.rect.y * s, (win.rect.w * s).max(6.0), (win.rect.h * s).max(4.0));
            mini.drop_shadow(wr, 3.0, Shadow { offset_x: 0.0, offset_y: 2.0, blur: 6.0, spread: 0.0, color: Color::BLACK.with_alpha(0.45) });
            match win.image {
                Some(img) => mini.draw_canvas_scaled(img, wr, 1.0),
                None => {
                    let tint = crate::desktop_render::app_hue(win.app);
                    mini.fill_rounded_with(wr, 3.0, |t| tint.mix(Color::new(0.10, 0.11, 0.20, 1.0), 0.25 - t * 0.15));
                    mini.fill_rounded(Rect::new(wr.x, wr.y, wr.w, (wr.h * 0.16).clamp(3.0, 7.0)), 3.0, Color::WHITE.with_alpha(0.18));
                }
            }
        }
        if !space.active {
            mini.fill_rect_vgradient(Rect::new(0.0, 0.0, thumb.w, thumb.h), &[(0.0, Color::BLACK.with_alpha(0.18 - h * 0.12))]);
        }
        mini.mask_rounded(Rect::new(0.0, 0.0, thumb.w, thumb.h), 12.0, 1.0);
        if space.active {
            c.drop_shadow(thumb, 12.0, Shadow { offset_x: 0.0, offset_y: 0.0, blur: 18.0, spread: 1.0, color: accent.with_alpha(0.55 * t) });
        } else {
            c.drop_shadow(thumb, 12.0, Shadow { offset_x: 0.0, offset_y: 6.0 + h * 4.0, blur: 16.0, spread: -4.0, color: Color::BLACK.with_alpha((0.35 + h * 0.15) * t) });
        }
        c.draw_canvas_scaled(&mini, thumb, t * content.max(t));
        if space.active {
            c.stroke_rounded(Rect::new(thumb.x - 3.0, thumb.y - 3.0, thumb.w + 6.0, thumb.h + 6.0), 15.0, 2.0, accent.mix(white, 0.7).with_alpha(t));
        } else {
            c.stroke_rounded(thumb, 12.0, 1.0, white.with_alpha((0.14 + h * 0.30) * t));
        }
        // Etiqueta y número de ventanas.
        let label_y = thumb.y + thumb.h + 18.0;
        let name_style = style(12.0, if space.active { 700.0 } else { 550.0 }, white.with_alpha((if space.active { 1.0 } else { 0.78 }) * t));
        let count = space.windows.len().to_string();
        let badge_w = 8.0 + text.measure(&count, style(10.5, 650.0, white));
        let name = ellipsize(text, space.name, name_style, thumb.w - badge_w - 10.0);
        text.draw(c, thumb.x + 2.0, label_y, &name, name_style);
        let badge = Rect::new(thumb.x + thumb.w - badge_w, label_y - 12.0, badge_w, 16.0);
        c.fill_rounded(badge, 8.0, if space.active { accent.with_alpha(0.85 * t) } else { white.with_alpha(0.12 * t) });
        text.draw(c, badge.x + 4.0, label_y - 0.5, &count, style(10.5, 650.0, white.with_alpha(t)));
        // Quitar: aparece al señalar la tarjeta.
        if n > 1 && h > 0.01 {
            let rm = layout.removes[i];
            let rm = Rect::new(rm.x, rm.y + lift, rm.w, rm.h);
            let over = anim.hover == PanelHit::Remove(i);
            c.fill_circle(rm.x + 9.0, rm.y + 9.0, 9.0, if over { Color::hex(0xef4444).with_alpha(h) } else { Color::new(0.05, 0.05, 0.12, 0.85 * h) });
            crate::icon::draw(c, "X", Rect::new(rm.x + 4.5, rm.y + 4.5, 9.0, 9.0), 2.2, white.with_alpha(h));
        }
    }

    // Ventanas del escritorio activo.
    let sy = layout.section_y;
    c.fill_rect_vgradient(Rect::new(PAD, sy - 7.0, r.w - PAD * 2.0, 1.0), &[(0.0, white.with_alpha(0.08 * content))]);
    let section = format!("{} · {}", tr("Ventanas").to_uppercase(), model.active_name.to_uppercase());
    text.draw(c, PAD, sy + 14.0, &section, style(10.5, 700.0, ink(0.45)));
    if layout.rows.is_empty() {
        let y = sy + SECTION_H + 6.0;
        text.draw(c, PAD + 4.0, y + 25.0, tr("Este escritorio no tiene ventanas"), style(12.5, 500.0, ink(0.50)));
    }
    let can_move = n > 1;
    for (i, (row, data)) in layout.rows.iter().zip(&model.rows).enumerate() {
        let t = ((p * 1.3 - 0.25 - i as f32 * 0.05) / 0.8).clamp(0.0, 1.0);
        let row = Rect::new(row.x, row.y + (1.0 - t) * 8.0, row.w, row.h);
        let hovered = matches!(anim.hover, PanelHit::Row(k, _) if k == i);
        let h = if hovered { hover_t } else { 0.0 };
        c.fill_rounded(row, 12.0, white.with_alpha((0.04 + h * 0.05) * t));
        if h > 0.0 {
            c.inset_highlight(row, 12.0, white.with_alpha(0.10 * h * t));
        }
        let icon = Rect::new(row.x + 8.0, row.y + 8.0, 24.0, 24.0);
        crate::desktop_render::draw_app_icon(c, icon, data.id, data.name, text);
        let name_s = style(13.0, 650.0, white.with_alpha(t));
        let actions_x = layout.actions[i][if can_move { 0 } else { 1 }].x - row.x;
        let name = ellipsize(text, data.name, name_s, (actions_x - 60.0) * 0.5);
        let nw = text.draw(c, row.x + 42.0, row.y + 25.0, &name, name_s);
        if !data.title.is_empty() && data.title != data.name {
            let title_s = style(12.0, 500.0, white.with_alpha(0.5 * t));
            let title = ellipsize(text, data.title, title_s, actions_x - 42.0 - nw - 24.0);
            text.draw(c, row.x + 42.0 + nw + 10.0, row.y + 25.0, &title, title_s);
        }
        for (k, (action, icon_name)) in ACTIONS.iter().enumerate() {
            if *action == RowAction::Move && !can_move {
                continue;
            }
            let b = layout.actions[i][k];
            let b = Rect::new(b.x, b.y + (1.0 - t) * 8.0, b.w, b.h);
            let over = anim.hover == PanelHit::Row(i, *action);
            if over {
                let bg = if *action == RowAction::Close { Color::hex(0xef4444).with_alpha(0.85 * h) } else { white.with_alpha(0.14 * h) };
                c.fill_rounded(b, 9.0, bg);
            }
            let a = if hovered { 0.55 + h * 0.4 } else { 0.38 };
            crate::icon::draw(c, icon_name, Rect::new(b.x + 7.0, b.y + 7.0, 14.0, 14.0), 1.9, white.with_alpha((if over { 1.0 } else { a }) * t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn switcher() -> Rect {
        Rect::new(200.0, 11.0, 80.0, 26.0)
    }

    #[test]
    fn panel_grows_from_the_switcher_and_fits_its_content() {
        let one = layout((1280.0, 800.0), switcher(), 1, 1);
        let three = layout((1280.0, 800.0), switcher(), 3, 4);
        assert!(one.rect.y > switcher().y + switcher().h);
        assert!(three.rect.h > one.rect.h, "más filas, más alto");
        assert!(one.rect.h < 800.0 * 0.6, "sin medio panel vacío");
        assert_eq!(one.anchor, (240.0, 24.0));
        // Muchos escritorios: las tarjetas encogen y el panel cabe en pantalla.
        let many = layout((1280.0, 800.0), switcher(), 9, 2);
        assert!(many.rect.x >= 12.0 && many.rect.x + many.rect.w <= 1280.0 - 12.0 + 0.5);
        let last = many.thumbs.last().unwrap();
        assert!(last.x + last.w <= many.rect.w - PAD + 0.5);
    }

    #[test]
    fn hits_match_the_drawn_geometry() {
        let l = layout((1280.0, 800.0), switcher(), 2, 2);
        let at = |r: Rect| (l.rect.x + r.x + r.w * 0.5, l.rect.y + r.y + r.h * 0.5);
        let (x, y) = at(l.new_button);
        assert_eq!(l.hit(x, y, true, true), PanelHit::New);
        let (x, y) = at(l.thumbs[1]);
        assert_eq!(l.hit(x, y, true, true), PanelHit::Activate(1));
        let (x, y) = at(l.removes[0]);
        assert_eq!(l.hit(x, y, true, true), PanelHit::Remove(0));
        assert_eq!(l.hit(x, y, false, true), PanelHit::Activate(0), "el último escritorio no se borra");
        let (x, y) = at(l.actions[1][3]);
        assert_eq!(l.hit(x, y, true, true), PanelHit::Row(1, RowAction::Close));
        let (x, y) = at(l.actions[0][0]);
        assert_eq!(l.hit(x, y, true, false), PanelHit::Row(0, RowAction::Focus), "sin otro escritorio no se mueve");
        let (x, y) = at(l.rows[0]);
        assert_eq!(l.hit(x - 100.0, y, true, true), PanelHit::Row(0, RowAction::Focus));
        assert_eq!(l.hit(5.0, 790.0, true, true), PanelHit::Outside);
    }

    #[test]
    fn opens_with_a_spring_and_keeps_drawing_while_closing() {
        let mut anim = PanelAnim::default();
        anim.set_open(true, false);
        for _ in 0..90 {
            anim.tick(1.0 / 60.0, false);
        }
        assert!((anim.progress.value - 1.0).abs() < 0.01);
        anim.set_open(false, false);
        anim.tick(1.0 / 60.0, false);
        assert!(anim.visible(), "se ve cerrarse");
        for _ in 0..90 {
            anim.tick(1.0 / 60.0, false);
        }
        assert!(!anim.visible());
        let mut reduced = PanelAnim::default();
        reduced.set_open(true, true);
        assert_eq!(reduced.progress.value, 1.0);
    }

    #[test]
    fn draws_a_translucent_panel_with_thumbnails() {
        let l = layout((1280.0, 800.0), switcher(), 2, 1);
        let mut wall = Canvas::new(64, 40);
        crate::desktop_render::draw_wallpaper(&mut wall, crate::desktop_render::current_wallpaper());
        let model = PanelModel {
            output: (1280.0, 800.0),
            spaces: vec![
                PanelSpace { name: "Escritorio 1", active: true, windows: vec![ThumbWindow { rect: Rect::new(100.0, 100.0, 600.0, 400.0), image: None, app: "terminal" }] },
                PanelSpace { name: "Escritorio 2", active: false, windows: vec![] },
            ],
            rows: vec![PanelRow { id: "terminal", name: "Terminal", title: "~" }],
            active_name: "Escritorio 1",
        };
        let mut anim = PanelAnim::default();
        anim.set_open(true, true);
        let mut canvas = Canvas::new(1280, 800);
        let (shown, _) = draw(&mut canvas, &l, &model, &anim, Color::hex(0x6366f1), &wall, &mut crate::desktop_render::NoText);
        assert_eq!(shown, l.rect);
        let px = |x: f32, y: f32| canvas.data[y as usize * 1280 + x as usize];
        let body = px(l.rect.x + l.rect.w - 30.0, l.rect.y + l.rect.h - 6.0);
        assert!(body[3] > 0.6 && body[3] < 0.99, "vidrio translúcido: {body:?}");
        let thumb = l.thumbs[0];
        let inside = px(l.rect.x + thumb.x + 4.0, l.rect.y + thumb.y + thumb.h - 4.0);
        assert!(inside[3] > 0.95, "la miniatura es opaca");
    }
}
