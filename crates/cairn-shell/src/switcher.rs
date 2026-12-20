//! Selector de ventanas de Alt + Tab: una tira de miniaturas en el centro de
//! la pantalla, de la ventana usada más recientemente a la más antigua.
//! Tab avanza, Mayús + Tab retrocede y soltar Alt activa la elegida (lo
//! avisa el compositor). Aquí solo hay geometría y dibujo.

use crate::desktop_render::{TextPainter, TextStyle, draw_app_icon};
use crate::paint::{Canvas, Color, Rect, Shadow};
use cairn_theme::motion::{MotionSpec, SpringIntegrator};

/// Lado máximo de cada miniatura (se conserva la proporción).
pub const THUMB_W: f32 = 220.0;
pub const THUMB_H: f32 = 140.0;
const PAD: f32 = 18.0;
const GAP: f32 = 14.0;
const CELL_PAD: f32 = 8.0;
const TITLE_H: f32 = 34.0;
const RADIUS: f32 = 22.0;

#[derive(Clone)]
pub struct Item {
    pub window: u64,
    pub app: String,
    pub label: String,
    pub title: String,
    pub minimized: bool,
    pub image: Option<Canvas>,
}

pub struct Switcher {
    pub items: Vec<Item>,
    pub selected: usize,
    /// Fundido de entrada (0 a 1): opacidad de la superficie.
    pub appear: SpringIntegrator,
    /// Posición del resaltado, que se desliza de una celda a otra.
    hx: SpringIntegrator,
    hy: SpringIntegrator,
    placed: bool,
    /// Panel con miniaturas y títulos ya pintado; solo cambia si cambian
    /// las ventanas o llega una captura. Cada cuadro copia esto y el resaltado.
    base: Option<(Canvas, i32, i32)>,
    cells: Vec<Rect>,
}

impl Switcher {
    /// Abre con `items` en orden de uso; `reverse` empieza por la última.
    pub fn new(items: Vec<Item>, reverse: bool) -> Self {
        let n = items.len();
        let selected = match (n, reverse) {
            (0 | 1, _) => 0,
            (_, false) => 1,
            (_, true) => n - 1,
        };
        Self {
            items,
            selected,
            appear: SpringIntegrator::new(0.0, MotionSpec::LAUNCHER),
            hx: SpringIntegrator::new(0.0, MotionSpec::DOCK_REORDER),
            hy: SpringIntegrator::new(0.0, MotionSpec::DOCK_REORDER),
            placed: false,
            base: None,
            cells: Vec::new(),
        }
    }

    pub fn step(&mut self, reverse: bool) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        self.selected = if reverse { (self.selected + n - 1) % n } else { (self.selected + 1) % n };
    }

    pub fn chosen(&self) -> Option<u64> {
        self.items.get(self.selected).map(|i| i.window)
    }

    pub fn remove(&mut self, window: u64) {
        if let Some(i) = self.items.iter().position(|it| it.window == window) {
            self.items.remove(i);
            self.base = None;
            if self.selected > i || self.selected >= self.items.len() {
                self.selected = self.selected.saturating_sub(1);
            }
        }
    }

    /// Guarda la captura ya reducida a su tamaño final, con esquinas redondeadas.
    pub fn set_image(&mut self, window: u64, image: Canvas) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.window == window) else { return false };
        let (iw, ih) = (image.width as f32, image.height as f32);
        let s = (THUMB_W / iw).min(THUMB_H / ih).min(1.0);
        let (w, h) = ((iw * s).round().max(1.0), (ih * s).round().max(1.0));
        let mut small = Canvas::new(w as usize, h as usize);
        small.draw_canvas_scaled(&image, Rect::new(0.0, 0.0, w, h), 1.0);
        small.mask_rounded(Rect::new(0.0, 0.0, w, h), 10.0, 1.0);
        item.image = Some(small);
        self.base = None;
        true
    }

    /// Celda bajo el puntero (tras el primer dibujo).
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.cells.iter().position(|c| x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h)
    }

    /// Avanza las animaciones; `true` mientras algo se mueve.
    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        self.appear.set_target(1.0, reduced);
        let a = self.appear.step(dt, reduced);
        let x = self.hx.step_px(dt, reduced);
        let y = self.hy.step_px(dt, reduced);
        a | x | y
    }
}

/// Panel y celdas: tantas por fila como quepan, filas centradas.
pub fn layout(output: (f32, f32), n: usize) -> (Rect, Vec<Rect>) {
    let (ow, oh) = output;
    let cell_w = THUMB_W + CELL_PAD * 2.0;
    let cell_h = THUMB_H + CELL_PAD * 2.0 + TITLE_H;
    let per_row = (((ow - 80.0 - PAD * 2.0 + GAP) / (cell_w + GAP)).floor() as usize).max(1);
    let n = n.max(1);
    let cols = n.min(per_row);
    let rows = n.div_ceil(cols);
    let w = PAD * 2.0 + cols as f32 * cell_w + (cols - 1) as f32 * GAP;
    let h = PAD * 2.0 + rows as f32 * cell_h + (rows - 1) as f32 * GAP;
    let panel = Rect::new(((ow - w) * 0.5).round(), ((oh - h) * 0.5).round(), w, h);
    let mut cells = Vec::with_capacity(n);
    for row in 0..rows {
        let count = cols.min(n - row * cols);
        let row_w = count as f32 * cell_w + (count - 1) as f32 * GAP;
        let left = panel.x + (w - row_w) * 0.5;
        for k in 0..count {
            cells.push(Rect::new(left + k as f32 * (cell_w + GAP), panel.y + PAD + row as f32 * (cell_h + GAP), cell_w, cell_h));
        }
    }
    (panel, cells)
}

pub fn draw(canvas: &mut Canvas, view: &mut Switcher, accent: Color, text: &mut dyn TextPainter) -> Rect {
    let output = (canvas.width as f32, canvas.height as f32);
    let (panel, cells) = layout(output, view.items.len());
    if view.cells != cells {
        view.cells = cells;
        view.base = None;
    }
    if view.base.is_none() {
        view.base = Some(paint_base(view, panel, text));
    }
    if let Some((base, x, y)) = &view.base {
        canvas.draw_canvas(base, *x, *y);
    }
    // Resaltado: se desliza hasta la celda elegida.
    if let Some(cell) = view.cells.get(view.selected).copied() {
        let reduced = !view.placed;
        view.hx.set_target(cell.x, reduced);
        view.hy.set_target(cell.y, reduced);
        view.placed = true;
        let r = Rect::new(view.hx.value, view.hy.value, cell.w, cell.h);
        canvas.fill_rounded(r, 14.0, Color::WHITE.with_alpha(0.10));
        canvas.stroke_rounded(r, 14.0, 2.0, accent);
    }
    panel
}

/// Sombra, fondo, miniaturas, iconos y títulos en un lienzo del tamaño del panel.
fn paint_base(view: &Switcher, panel: Rect, text: &mut dyn TextPainter) -> (Canvas, i32, i32) {
    const MARGIN: f32 = 44.0;
    let (ox, oy) = ((panel.x - MARGIN).floor(), (panel.y - MARGIN).floor());
    let mut c = Canvas::new((panel.w + MARGIN * 2.0).ceil() as usize, (panel.h + MARGIN * 2.0).ceil() as usize);
    let local = |r: Rect| Rect::new(r.x - ox, r.y - oy, r.w, r.h);
    let p = local(panel);
    c.drop_shadow(p, RADIUS, Shadow { offset_x: 0.0, offset_y: 10.0, blur: 30.0, spread: 0.0, color: Color::BLACK.with_alpha(0.45) });
    c.fill_rounded(p, RADIUS, Color::hex(0x16182e).with_alpha(0.86));
    c.stroke_rounded(p, RADIUS, 1.0, Color::WHITE.with_alpha(0.14));
    for (item, cell) in view.items.iter().zip(&view.cells) {
        let cell = local(*cell);
        let area = Rect::new(cell.x + CELL_PAD, cell.y + CELL_PAD, THUMB_W, THUMB_H);
        match &item.image {
            Some(image) => {
                let (iw, ih) = (image.width as f32, image.height as f32);
                let (x, y) = ((area.x + (area.w - iw) * 0.5).round(), (area.y + (area.h - ih) * 0.5).round());
                if item.minimized {
                    c.draw_canvas_scaled(image, Rect::new(x, y, iw, ih), 0.6);
                } else {
                    c.draw_canvas(image, x as i32, y as i32);
                }
            }
            None => {
                c.fill_rounded(area, 10.0, Color::WHITE.with_alpha(0.06));
                let s = 56.0;
                draw_app_icon(&mut c, Rect::new(area.x + (area.w - s) * 0.5, area.y + (area.h - s) * 0.5, s, s), &item.app, &item.label, text);
            }
        }
        // Icono de la app sobre la esquina y título debajo.
        let icon = 26.0;
        draw_app_icon(&mut c, Rect::new(area.x + area.w - icon + 4.0, area.y + area.h - icon + 4.0, icon, icon), &item.app, &item.label, text);
        let style = TextStyle { size_px: 12.5, weight: 560.0, display: false, color: Color::WHITE.with_alpha(0.9) };
        let title = if item.title.is_empty() { item.label.as_str() } else { item.title.as_str() };
        let label = crate::launcher::fit(title, cell.w - 16.0, style, text);
        let tw = text.measure(&label, style);
        text.draw(&mut c, cell.x + (cell.w - tw) * 0.5, area.y + area.h + 24.0, &label, style);
    }
    (c, ox as i32, oy as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<Item> {
        (0..n as u64)
            .map(|w| Item { window: w, app: "terminal".into(), label: "Terminal".into(), title: format!("v{w}"), minimized: false, image: None })
            .collect()
    }

    #[test]
    fn empieza_en_la_anterior_y_da_la_vuelta() {
        let mut s = Switcher::new(items(3), false);
        assert_eq!(s.chosen(), Some(1));
        s.step(false);
        s.step(false);
        assert_eq!(s.chosen(), Some(0));
        s.step(true);
        assert_eq!(s.chosen(), Some(2));
        assert_eq!(Switcher::new(items(3), true).chosen(), Some(2));
        assert_eq!(Switcher::new(items(1), false).chosen(), Some(0));
        s.remove(2);
        assert_eq!(s.chosen(), Some(1));
    }

    #[test]
    fn panel_centrado_y_dentro_de_la_pantalla() {
        for n in [1, 3, 12] {
            let (panel, cells) = layout((1366.0, 768.0), n);
            assert_eq!(cells.len(), n);
            assert!((panel.x + panel.w * 0.5 - 683.0).abs() < 1.0);
            assert!(panel.x >= 0.0 && panel.x + panel.w <= 1366.0);
            for c in &cells {
                assert!(c.x >= panel.x && c.x + c.w <= panel.x + panel.w + 0.5 && c.y + c.h <= panel.y + panel.h + 0.5);
            }
        }
    }
}

#[cfg(all(test, target_os = "linux", feature = "fonts"))]
mod render_tests {
    use super::*;

    /// Con `CAIRN_SWITCHER_PREVIEW=DIR` deja `DIR/switcher.ppm`.
    #[test]
    fn dibuja_el_selector() {
        let mut text = crate::text::FontText::new().unwrap();
        let back = |c: &mut Canvas| c.fill_rect_vgradient(Rect::new(0.0, 0.0, 1366.0, 768.0), &[(0.0, Color::hex(0x3b3f8f)), (1.0, Color::hex(0x1a1d3d))]);
        let shot = |color: u32| {
            let mut c = Canvas::new(1280, 760);
            c.fill_rect(Rect::new(0.0, 0.0, 1280.0, 760.0), Color::hex(0xf4f5fb));
            c.fill_rect(Rect::new(0.0, 0.0, 1280.0, 80.0), Color::hex(color));
            c
        };
        let items: Vec<Item> = ["Orca", "Imágenes - Thunar", "cesar@cairn: ~"]
            .iter()
            .enumerate()
            .map(|(i, t)| Item { window: i as u64, app: "terminal".into(), label: "Terminal".into(), title: t.to_string(), minimized: false, image: None })
            .collect();
        let mut view = Switcher::new(items, false);
        assert!(view.set_image(0, shot(0x2b2f4a)));
        assert!(view.set_image(1, shot(0x5b60d8)));
        assert!(view.items[0].image.as_ref().is_some_and(|i| i.width as f32 <= THUMB_W && i.height as f32 <= THUMB_H));
        let mut canvas = Canvas::new(1366, 768);
        let panel = draw(&mut canvas, &mut view, Color::hex(0x858ae3), &mut text);
        assert!(panel.w > 3.0 * THUMB_W);
        // Con la base en caché, un cuadro con el resaltado en marcha es barato.
        view.step(false);
        let t = std::time::Instant::now();
        let mut frames = 0;
        while view.tick(1.0 / 60.0, false) && frames < 120 {
            canvas = Canvas::new(1366, 768);
            draw(&mut canvas, &mut view, Color::hex(0x858ae3), &mut text);
            frames += 1;
        }
        let ms = t.elapsed().as_secs_f32() * 1000.0 / frames.max(1) as f32;
        eprintln!("{{\"switcher_frames\":{frames},\"frame_ms\":{ms:.2}}}");
        assert!(frames > 3 && frames < 120, "el resaltado se desliza y se detiene");
        assert_eq!(view.chosen(), Some(2));
        if let Some(dir) = std::env::var_os("CAIRN_SWITCHER_PREVIEW") {
            let mut out = Canvas::new(1366, 768);
            back(&mut out);
            draw(&mut out, &mut view, Color::hex(0x858ae3), &mut text);
            std::fs::write(std::path::Path::new(&dir).join("switcher.ppm"), out.to_ppm()).unwrap();
        }
    }
}
