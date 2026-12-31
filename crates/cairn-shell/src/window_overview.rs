//! Vista de ventanas: tres dedos hacia arriba (o Super + ↑) muestra todas las
//! ventanas del escritorio activo a la vez, en miniaturas grandes sobre el
//! fondo oscurecido, para elegir una con un clic. Cada miniatura sale de la
//! posición real de su ventana y vuelve a ella al cerrar.
//!
//! Aquí solo hay geometría, dibujo y zonas de clic; las capturas las pide el
//! escritorio al compositor (`ext-image-copy-capture-v1`).

use cairn_theme::motion::{MotionSpec, SpringIntegrator};

use crate::desktop_render::{TextPainter, TextStyle, draw_app_icon};
use crate::i18n::tr;
use crate::paint::{Canvas, Color, Rect, Shadow};

/// Márgenes de la zona de miniaturas: barra arriba y dock abajo.
const TOP: f32 = 76.0;
const BOTTOM: f32 = 112.0;
const SIDE: f32 = 56.0;
const GAP: f32 = 36.0;
const TITLE_H: f32 = 34.0;
const RADIUS: f32 = 12.0;
/// Una ventana sola no ocupa más que esto de su tamaño real.
pub const MAX_SCALE: f32 = 0.72;
const CLOSE: f32 = 28.0;

#[derive(Clone)]
pub struct Item {
    /// Identificador de la ventana en el shell (para activarla o cerrarla).
    pub window: u64,
    /// Id de dock de la app (icono) y su nombre.
    pub app: String,
    pub label: String,
    pub title: String,
    pub minimized: bool,
    /// Rectángulo real de la ventana en la salida (de donde sale la miniatura).
    pub source: Rect,
    /// Captura reducida y con las esquinas redondeadas; `None` mientras llega.
    pub image: Option<Canvas>,
}

/// Margen alrededor de la miniatura que ocupa su sombra.
const SHADOW_PAD: f32 = 40.0;

/// Sombra difuminada de una miniatura de `w`×`h`: se calcula una vez (cuesta
/// varios ms) y en cada cuadro de la animación solo se escala.
fn shadow(w: f32, h: f32) -> Canvas {
    let mut c = Canvas::new((w + SHADOW_PAD * 2.0) as usize, (h + SHADOW_PAD * 2.0) as usize);
    c.drop_shadow(
        Rect::new(SHADOW_PAD, SHADOW_PAD, w, h),
        RADIUS,
        Shadow { offset_x: 0.0, offset_y: 6.0, blur: 22.0, spread: 0.0, color: Color::BLACK.with_alpha(0.45) },
    );
    c
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Window(usize),
    Close(usize),
    Empty,
}

pub struct Overview {
    pub open: bool,
    pub progress: SpringIntegrator,
    pub items: Vec<Item>,
    pub hover: Option<Hit>,
    /// Posiciones finales calculadas para la salida actual.
    targets: Vec<Rect>,
    /// Sombra de cada miniatura en su tamaño final.
    shadows: Vec<Canvas>,
    output: (f32, f32),
}

impl Default for Overview {
    fn default() -> Self {
        Self {
            open: false,
            progress: SpringIntegrator::new(0.0, MotionSpec::DESKTOP_PANEL),
            items: Vec::new(),
            hover: None,
            targets: Vec::new(),
            shadows: Vec::new(),
            output: (0.0, 0.0),
        }
    }
}

impl Overview {
    /// Abre con las ventanas dadas (en el orden en que están en pantalla).
    pub fn show(&mut self, mut items: Vec<Item>, reduced: bool) {
        items.sort_by(|a, b| {
            let key = |r: &Rect| ((r.y / 80.0).round() as i32, r.x as i32);
            key(&a.source).cmp(&key(&b.source))
        });
        self.items = items;
        self.targets.clear();
        self.hover = None;
        self.open = true;
        self.progress.set_target(1.0, reduced);
    }

    pub fn hide(&mut self, reduced: bool) {
        self.open = false;
        self.hover = None;
        self.progress.set_target(0.0, reduced);
        self.release();
    }

    /// Cerrada del todo, suelta capturas y sombras: ocupan decenas de megas.
    fn release(&mut self) {
        if !self.visible() {
            self.items = Vec::new();
            self.targets = Vec::new();
            self.shadows = Vec::new();
        }
    }

    pub fn visible(&self) -> bool {
        self.open || self.progress.value > 0.01
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let moving = self.progress.step(dt, reduced);
        self.release();
        moving
    }

    /// Pone la captura de una ventana (reducida y con las esquinas redondeadas).
    pub fn set_image(&mut self, window: u64, mut image: Canvas) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.window == window) else { return false };
        let (w, h) = (image.width as f32, image.height as f32);
        image.mask_rounded(Rect::new(0.0, 0.0, w, h), RADIUS * (w / 640.0).clamp(1.0, 1.6), 1.0);
        item.image = Some(image);
        true
    }

    /// Quita una ventana que se cerró; la distribución se recalcula.
    pub fn remove(&mut self, window: u64) {
        self.items.retain(|i| i.window != window);
        self.targets.clear();
        self.hover = None;
    }

    fn targets(&mut self, output: (f32, f32)) -> &[Rect] {
        if self.targets.len() != self.items.len() || self.output != output {
            let sizes: Vec<(f32, f32)> = self.items.iter().map(|i| (i.source.w, i.source.h)).collect();
            self.targets = layout(output, &sizes);
            self.shadows.clear();
            self.output = output;
        }
        &self.targets
    }

    /// Las sombras, cuando ya hacen falta: calcularlas al abrir retrasaba el primer cuadro.
    fn cast_shadows(&mut self) {
        if self.shadows.len() == self.targets.len() {
            return;
        }
        let targets = &self.targets;
        self.shadows = std::thread::scope(|scope| {
            let each: Vec<_> = targets.iter().map(|r| scope.spawn(move || shadow(r.w, r.h))).collect();
            each.into_iter().map(|t| t.join().unwrap_or_else(|_| Canvas::new(1, 1))).collect()
        });
    }

    /// Qué hay bajo el puntero (solo con la vista abierta del todo).
    pub fn hit(&mut self, output: (f32, f32), x: f32, y: f32) -> Hit {
        let hover = self.hover;
        let targets = self.targets(output).to_vec();
        for (i, r) in targets.iter().enumerate() {
            if hover.is_some_and(|h| matches!(h, Hit::Window(j) | Hit::Close(j) if j == i))
                && close_rect(*r).contains(x, y)
            {
                return Hit::Close(i);
            }
            if Rect::new(r.x, r.y, r.w, r.h + TITLE_H).contains(x, y) {
                return Hit::Window(i);
            }
        }
        Hit::Empty
    }
}

fn close_rect(r: Rect) -> Rect {
    Rect::new(r.x + r.w - CLOSE * 0.5 - 4.0, r.y - CLOSE * 0.5 + 4.0, CLOSE, CLOSE)
}

/// Rejilla que más superficie deja a las miniaturas: prueba cada número de
/// columnas, escala cada ventana para que quepa en su celda (sin pasar de
/// `MAX_SCALE`) y centra cada fila.
pub fn layout(output: (f32, f32), sizes: &[(f32, f32)]) -> Vec<Rect> {
    let n = sizes.len();
    if n == 0 {
        return Vec::new();
    }
    let (ow, oh) = output;
    let area = Rect::new(SIDE, TOP, (ow - SIDE * 2.0).max(1.0), (oh - TOP - BOTTOM).max(1.0));
    let size = |i: usize| {
        let (w, h) = sizes[i];
        (w.max(64.0), h.max(48.0))
    };
    let mut best: Option<(f32, usize)> = None;
    for cols in 1..=n {
        let rows = n.div_ceil(cols);
        let cell_w = (area.w - GAP * (cols - 1) as f32) / cols as f32;
        let cell_h = (area.h - GAP * (rows - 1) as f32) / rows as f32 - TITLE_H;
        if cell_w <= 0.0 || cell_h <= 0.0 {
            continue;
        }
        let covered: f32 = (0..n)
            .map(|i| {
                let (w, h) = size(i);
                let s = (cell_w / w).min(cell_h / h).min(MAX_SCALE);
                w * s * h * s
            })
            .sum();
        if best.is_none_or(|(b, _)| covered > b + 1.0) {
            best = Some((covered, cols));
        }
    }
    let cols = best.map_or(1, |(_, c)| c);
    let rows = n.div_ceil(cols);
    let cell_w = (area.w - GAP * (cols - 1) as f32) / cols as f32;
    let cell_h = (area.h - GAP * (rows - 1) as f32) / rows as f32 - TITLE_H;
    // Tamaño de cada miniatura y alto real de cada fila, para centrar la rejilla.
    let scaled: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let (w, h) = size(i);
            let s = (cell_w / w).min(cell_h / h).min(MAX_SCALE);
            ((w * s).round(), (h * s).round())
        })
        .collect();
    let row_h: Vec<f32> = (0..rows)
        .map(|row| scaled[row * cols..(row * cols + cols).min(n)].iter().map(|s| s.1).fold(0.0, f32::max))
        .collect();
    let grid_h = row_h.iter().map(|h| h + TITLE_H).sum::<f32>() + GAP * (rows - 1) as f32;
    let mut y = area.y + (area.h - grid_h).max(0.0) * 0.5;
    let mut out = Vec::with_capacity(n);
    for (row, height) in row_h.iter().enumerate() {
        let first = row * cols;
        let count = cols.min(n - first);
        let row_w = count as f32 * cell_w + GAP * (count - 1) as f32;
        let left = area.x + (area.w - row_w) * 0.5;
        for k in 0..count {
            let (tw, th) = scaled[first + k];
            let cx = left + k as f32 * (cell_w + GAP) + (cell_w - tw) * 0.5;
            let cy = y + (height - th) * 0.5;
            out.push(Rect::new(cx.round(), cy.round(), tw, th));
        }
        y += height + TITLE_H + GAP;
    }
    out
}

fn mix(a: Rect, b: Rect, t: f32) -> Rect {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rect::new(l(a.x, b.x), l(a.y, b.y), l(a.w, b.w), l(a.h, b.h))
}

fn style(size_px: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px, weight, display: false, color }
}

/// Prepara las letras de los títulos: la primera vez que se abre la vista no espera por ellas.
pub fn rehearse(text: &mut dyn TextPainter) {
    let mut canvas = Canvas::new(1, 1);
    for weight in [500.0, 600.0] {
        let s = style(13.5, weight, Color::WHITE);
        text.draw(&mut canvas, 0.0, 0.0, "abcdefghijklmnopqrstuvwxyzáéíóúñABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,:;-—–_/()[]|·…", s);
    }
}

/// Dibuja la vista en un lienzo del tamaño de la salida.
pub fn draw(canvas: &mut Canvas, view: &mut Overview, accent: Color, text: &mut dyn TextPainter) {
    let output = (canvas.width as f32, canvas.height as f32);
    let p = view.progress.value.clamp(0.0, 1.2);
    let fade = p.clamp(0.0, 1.0);
    // El lienzo llega vacío: el velo se escribe tal cual, sin mezclar.
    let veil = Color::hex(0x080914);
    let a = 0.62 * fade;
    let width = canvas.width;
    crate::paint::rows(&mut canvas.data, width, |_, row| row.fill([veil.b * a, veil.g * a, veil.r * a, a]));
    let targets = view.targets(output).to_vec();
    if view.items.is_empty() {
        let s = style(17.0, 500.0, Color::WHITE.with_alpha(0.8 * fade));
        let message = tr("No hay ventanas abiertas en este escritorio");
        let w = text.measure(message, s);
        text.draw(canvas, (output.0 - w) * 0.5, output.1 * 0.5, message, s);
        return;
    }
    let hover = if view.open { view.hover } else { None };
    // En pleno movimiento la sombra no se nota y es lo más caro: aparece al llegar.
    let settled = (p - 1.0).abs() < 0.04 || !view.open;
    if settled && fade > 0.9 {
        view.cast_shadows();
    }
    for (i, item) in view.items.iter().enumerate() {
        let target = targets[i];
        // Las minimizadas no tienen sitio en pantalla: crecen desde el centro.
        let from = if item.minimized || item.source.w < 1.0 {
            Rect::new(target.x + target.w * 0.5, target.y + target.h * 0.5, 0.0, 0.0)
        } else {
            item.source
        };
        let r = mix(from, target, p);
        if r.w < 2.0 || r.h < 2.0 {
            continue;
        }
        let hovered = matches!(hover, Some(Hit::Window(j) | Hit::Close(j)) if j == i);
        if let Some(shade) = view.shadows.get(i).filter(|_| settled && fade > 0.9) {
            let k = r.w / target.w.max(1.0);
            let pad = SHADOW_PAD * k;
            canvas.draw_canvas_scaled(shade, Rect::new(r.x - pad, r.y - pad, r.w + pad * 2.0, r.h + pad * 2.0), fade);
        }
        match &item.image {
            Some(image) => canvas.draw_canvas_scaled(image, r, if item.minimized { 0.75 } else { 1.0 }),
            None => {
                canvas.fill_rounded(r, RADIUS, Color::hex(0x1c1f3a).with_alpha(0.95));
                let s = (r.w.min(r.h) * 0.35).min(72.0);
                draw_app_icon(canvas, Rect::new(r.x + (r.w - s) * 0.5, r.y + (r.h - s) * 0.5, s, s), &item.app, &item.label, text);
            }
        }
        if hovered {
            canvas.stroke_rounded(Rect::new(r.x - 4.0, r.y - 4.0, r.w + 8.0, r.h + 8.0), RADIUS + 4.0, 3.0, accent);
        }
        if fade > 0.6 {
            let a = ((fade - 0.6) / 0.4).clamp(0.0, 1.0);
            let icon = 22.0;
            let s = style(13.5, if hovered { 600.0 } else { 500.0 }, Color::WHITE.with_alpha(a));
            let title = if item.title.is_empty() { item.label.as_str() } else { item.title.as_str() };
            let label = crate::launcher::fit(title, (target.w - icon - 8.0).max(60.0), s, text);
            let tw = text.measure(&label, s);
            let total = icon + 8.0 + tw;
            let x = r.x + (r.w - total) * 0.5;
            let y = r.y + r.h + 10.0;
            let pill = Rect::new(x - 10.0, y - 3.0, total + 20.0, icon + 6.0);
            canvas.fill_rounded(pill, pill.h * 0.5, Color::hex(0x16182e).with_alpha(if hovered { 0.92 } else { 0.7 } * a));
            draw_app_icon(canvas, Rect::new(x, y, icon, icon), &item.app, &item.label, text);
            text.draw(canvas, x + icon + 8.0, y + 16.0, &label, s);
        }
        if hovered && p > 0.95 {
            let c = close_rect(r);
            let on = hover == Some(Hit::Close(i));
            canvas.drop_shadow(c, c.w * 0.5, Shadow { offset_x: 0.0, offset_y: 2.0, blur: 6.0, spread: 0.0, color: Color::BLACK.with_alpha(0.4) });
            canvas.fill_rounded(c, c.w * 0.5, if on { Color::hex(0xe0453a) } else { Color::hex(0x2a2d4a) });
            let g = c.w * 0.5;
            crate::icon::draw(canvas, "X", Rect::new(c.x + (c.w - g) * 0.5, c.y + (c.h - g) * 0.5, g, g), 2.4, Color::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejilla_dentro_de_la_zona_y_sin_solapes() {
        let output = (1366.0, 768.0);
        for n in 1..=9 {
            let sizes: Vec<_> = (0..n).map(|i| if i % 2 == 0 { (1280.0, 720.0) } else { (800.0, 900.0) }).collect();
            let rects = layout(output, &sizes);
            assert_eq!(rects.len(), n);
            for (i, r) in rects.iter().enumerate() {
                assert!(r.x >= SIDE - 0.5 && r.x + r.w <= output.0 - SIDE + 0.5, "{n}: {r:?}");
                assert!(r.y >= TOP - 0.5 && r.y + r.h + TITLE_H <= output.1 - BOTTOM + 0.5, "{n}: {r:?}");
                // Conserva la proporción.
                let (w, h) = sizes[i];
                assert!((r.w / r.h - w / h).abs() < 0.03, "{n}: {r:?}");
                for o in &rects[i + 1..] {
                    let apart = r.x + r.w <= o.x || o.x + o.w <= r.x || r.y + r.h + TITLE_H <= o.y || o.y + o.h + TITLE_H <= r.y;
                    assert!(apart, "{n}: {r:?} {o:?}");
                }
            }
        }
        // Una ventana sola no se amplía por encima de MAX_SCALE.
        let one = layout(output, &[(1366.0, 700.0)]);
        assert!(one[0].w <= 1366.0 * MAX_SCALE + 1.0);
    }

    #[test]
    fn clic_en_ventana_cerrar_y_vacio() {
        let mut view = Overview::default();
        let item = |w: u64, x: f32| Item {
            window: w,
            app: "terminal".into(),
            label: "Terminal".into(),
            title: format!("v{w}"),
            minimized: false,
            source: Rect::new(x, 100.0, 900.0, 600.0),
            image: None,
        };
        view.show(vec![item(7, 400.0), item(3, 0.0)], true);
        // Ordenadas por posición en pantalla: la de x=0 primero.
        assert_eq!(view.items[0].window, 3);
        let output = (1366.0, 768.0);
        let r = view.targets(output)[1];
        assert_eq!(view.hit(output, r.x + r.w * 0.5, r.y + r.h * 0.5), Hit::Window(1));
        assert_eq!(view.hit(output, 5.0, 5.0), Hit::Empty);
        // El botón de cerrar solo existe con la ventana bajo el puntero.
        let c = close_rect(r);
        view.hover = Some(Hit::Window(1));
        assert_eq!(view.hit(output, c.x + c.w * 0.5, c.y + c.h * 0.5), Hit::Close(1));
        view.remove(3);
        assert_eq!(view.items.len(), 1);
        assert_eq!(view.targets(output).len(), 1);
    }
}

#[cfg(all(test, target_os = "linux", feature = "fonts"))]
mod render_tests {
    use super::*;

    /// Tres ventanas con «capturas» de color sobre el fondo del escritorio;
    /// con `CAIRN_OVERVIEW_PREVIEW=DIR` deja la imagen en `DIR/windows.ppm`.
    #[test]
    fn dibuja_la_vista_de_ventanas() {
        let mut text = crate::text::FontText::new().unwrap();
        let (w, h) = (1366usize, 768usize);
        let mut canvas = Canvas::new(w, h);
        canvas.fill_rect_vgradient(Rect::new(0.0, 0.0, w as f32, h as f32), &[(0.0, Color::hex(0x3b3f8f)), (1.0, Color::hex(0x1a1d3d))]);
        let shot = |color: u32, sw: usize, sh: usize| {
            let mut c = Canvas::new(sw, sh);
            c.fill_rect(Rect::new(0.0, 0.0, sw as f32, sh as f32), Color::hex(0xf4f5fb));
            c.fill_rect(Rect::new(0.0, 0.0, sw as f32, 40.0), Color::hex(color));
            c
        };
        let mut view = Overview::default();
        let item = |window: u64, app: &str, label: &str, title: &str, source: Rect| Item {
            window,
            app: app.into(),
            label: label.into(),
            title: title.into(),
            minimized: false,
            source,
            image: None,
        };
        view.show(
            vec![
                item(1, "terminal", "Terminal", "cesar@cairn: ~", Rect::new(80.0, 120.0, 900.0, 560.0)),
                item(2, "files", "Archivos", "Imágenes", Rect::new(400.0, 80.0, 940.0, 580.0)),
                item(3, "settings", "Ajustes", "Pantallas", Rect::new(200.0, 200.0, 700.0, 520.0)),
            ],
            true,
        );
        for (window, color) in [(1, 0x2b2f4a), (2, 0x5b60d8), (3, 0x22a05a)] {
            assert!(view.set_image(window, shot(color, 700, 440)));
        }
        view.hover = Some(Hit::Window(1));
        draw(&mut canvas, &mut view, Color::hex(0x858ae3), &mut text);
        // El fondo queda oscurecido y cada miniatura pintada.
        let targets = view.targets((w as f32, h as f32)).to_vec();
        assert_eq!(targets.len(), 3);
        for r in &targets {
            let px = canvas.data[(r.y + r.h * 0.6) as usize * w + (r.x + r.w * 0.5) as usize];
            assert!(px[0] > 0.9 && px[3] > 0.99, "{r:?} {px:?}");
        }
        if let Some(dir) = std::env::var_os("CAIRN_OVERVIEW_PREVIEW") {
            std::fs::write(std::path::Path::new(&dir).join("windows.ppm"), canvas.to_ppm()).unwrap();
        }
    }
}

#[cfg(all(test, target_os = "linux", feature = "fonts"))]
mod timing {
    use super::*;

    /// Tiempo por cuadro de la animación a 1366×768 (`--ignored --nocapture`, en release).
    #[test]
    #[ignore]
    fn tiempo_por_cuadro() {
        let mut text = crate::text::FontText::new().unwrap();
        let mut view = Overview::default();
        let items = (0..4)
            .map(|i| Item {
                window: i,
                app: "terminal".into(),
                label: "Terminal".into(),
                title: format!("ventana {i}"),
                minimized: false,
                source: Rect::new(60.0 * i as f32, 60.0, 1000.0, 640.0),
                image: None,
            })
            .collect();
        view.show(items, false);
        for i in 0..4 {
            let mut c = Canvas::new(760, 480);
            c.fill_rect(Rect::new(0.0, 0.0, 760.0, 480.0), Color::hex(0xf4f5fb));
            view.set_image(i, c);
        }
        let mut canvas = Canvas::new(1366, 768);
        let start = std::time::Instant::now();
        let frames = 30;
        for f in 0..frames {
            view.progress.value = f as f32 / frames as f32;
            canvas.data.iter_mut().for_each(|p| *p = [0.0; 4]);
            draw(&mut canvas, &mut view, Color::hex(0x858ae3), &mut text);
        }
        eprintln!("ms por cuadro: {:.1}", start.elapsed().as_secs_f64() * 1000.0 / frames as f64);
    }

    /// Cuánto tarda cada cuadro al abrirse con nueve ventanas maximizadas:
    /// `cargo test --release … mide_la_apertura -- --ignored --nocapture`.
    #[test]
    #[ignore = "medida"]
    fn mide_la_apertura_de_la_vista() {
        let mut text = crate::text::FontText::new().expect("fuentes del escritorio");
        crate::app_icons::register_catalog(&crate::games::catalog());
        let apps: Vec<_> = crate::games::catalog().into_iter().take(9).collect();
        let shot = vec![90u8; 1366 * 734 * 4];
        let ms = |at: std::time::Instant| at.elapsed().as_secs_f64() * 1000.0;
        rehearse(&mut text);
        crate::app_icons::warm();
        std::thread::sleep(std::time::Duration::from_millis(400));
        for turn in 1..=2 {
            let mut view = Overview::default();
            let item = |(i, a): (usize, &crate::apps::AppEntry)| Item {
                window: i as u64, app: a.id.clone(), label: a.name.clone(), title: format!("{} — ventana", a.name), minimized: false,
                source: Rect::new(0.0, 34.0, 1366.0, 734.0), image: None,
            };
            view.show(apps.iter().enumerate().map(item).collect(), false);
            let mut frames = Vec::new();
            let mut canvas = Canvas::new(1366, 768);
            let mut shots = 0.0;
            for frame in 0..30 {
                if frame == 2 {
                    let at = std::time::Instant::now();
                    for window in 0..9 {
                        let thumb = crate::previews::thumbnail_within(&shot, 1366, 734, 1366 * 4, true, 1366.0 * MAX_SCALE, 768.0 * MAX_SCALE);
                        view.set_image(window, thumb.unwrap());
                    }
                    shots = ms(at);
                }
                view.tick(1.0 / 60.0, false);
                let at = std::time::Instant::now();
                draw(&mut canvas, &mut view, Color::WHITE, &mut text);
                frames.push(format!("{:.0}", ms(at)));
            }
            println!("vez {turn}: capturas {shots:.1} ms, cuadros {} ms", frames.join(" "));
        }
    }
}
