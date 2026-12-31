//! Dibujo de las superficies del escritorio a partir del modelo del shell.
//!
//! Reproduce el prototipo de referencia (`App.jsx` y `styles.css`): fondo
//! procedural «Lago alpino», dock con mosaicos `.app-icon` e isla dinámica.

use crate::i18n::{tr, trf};
use cairn_theme::colors::ThemeTokens;
use cairn_theme::surfaces::RADII;

use crate::dock::{DockMode, DockState, Slot};
use crate::island::{
    DynamicIslandState, ISLAND_CLOSED_HEIGHT, NOTICE_HEIGHT, ISLAND_OPEN_WIDTH, IslandAction, IslandMode, IslandTab,
};
use crate::paint::{Canvas, Color, Rect, Shadow};

/// Texto opcional: el shell real usa FreeType; las pruebas pueden prescindir.
pub trait TextPainter {
    /// Dibuja `text` con la línea base en `baseline` y devuelve su avance en píxeles.
    fn draw(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        baseline: f32,
        text: &str,
        style: TextStyle,
    ) -> f32;
    fn measure(&mut self, text: &str, style: TextStyle) -> f32;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size_px: f32,
    pub weight: f32,
    pub display: bool,
    pub color: Color,
}

/// Sustituto sin fuentes: no dibuja nada y estima el ancho.
pub struct NoText;

impl TextPainter for NoText {
    fn draw(&mut self, _: &mut Canvas, _: f32, _: f32, text: &str, style: TextStyle) -> f32 {
        self.measure(text, style)
    }
    fn measure(&mut self, text: &str, style: TextStyle) -> f32 {
        text.chars().count() as f32 * style.size_px * 0.55
    }
}

/// Paleta de un fondo procedural de `WALLPAPERS` en `App.jsx`.
pub struct Wallpaper {
    pub sky: [u32; 4],
    pub peaks: [u32; 3],
    pub lake: [u32; 2],
    pub sun: u32,
    pub sun_at: (f32, f32),
    pub stars: bool,
}

pub const LAGO_ALPINO: Wallpaper = Wallpaper {
    sky: [0x1f2a78, 0x5b5bd6, 0xb49cf0, 0xf4cfe6],
    peaks: [0xa99be8, 0x6a62c4, 0x2c2a72],
    lake: [0x8f8de6, 0x1b1d55],
    sun: 0xfff3e6,
    sun_at: (1090.0, 330.0),
    stars: false,
};
pub const ALBA: Wallpaper = Wallpaper {
    sky: [0x2b2a66, 0x8a5fc9, 0xf09bb4, 0xffd7a6],
    peaks: [0xc48bc9, 0x7c4f9e, 0x33265f],
    lake: [0xd79bc4, 0x2a1f55],
    sun: 0xfff0c9,
    sun_at: (520.0, 430.0),
    stars: false,
};
pub const NOCHE_CLARA: Wallpaper = Wallpaper {
    sky: [0x060920, 0x111742, 0x27286a, 0x4a3f92],
    peaks: [0x3a3a86, 0x20215a, 0x0d0f30],
    lake: [0x2a2b70, 0x070920],
    sun: 0xe9ecff,
    sun_at: (1180.0, 210.0),
    stars: true,
};
pub const BRUMA: Wallpaper = Wallpaper {
    sky: [0xb9c8f2, 0xd3d0f6, 0xe9def6, 0xf8eef3],
    peaks: [0xc9c6ee, 0xa3a2dc, 0x6f72bd],
    lake: [0xd9d8f6, 0x8b90d2],
    sun: 0xffffff,
    sun_at: (800.0, 300.0),
    stars: false,
};

/// Fondo elegido en Ajustes (o el predeterminado).
pub fn current_wallpaper() -> &'static Wallpaper {
    crate::preferences::cached().1.map_or(&LAGO_ALPINO, |p| wallpaper(&p.wallpaper))
}

/// Fondo por identificador de preferencias (`lago`, `alba`, `noche`, `bruma`).
pub fn wallpaper(id: &str) -> &'static Wallpaper {
    match id {
        "alba" => &ALBA,
        "noche" => &NOCHE_CLARA,
        "bruma" => &BRUMA,
        _ => &LAGO_ALPINO,
    }
}

const VIEW_W: f32 = 1600.0;
const VIEW_H: f32 = 900.0;
const HORIZON: f32 = 560.0;

/// Crestas con semilla fija, idénticas a `ridge(seed, horizon, amp, n)` del prototipo.
fn ridge(seed: u64, horizon: f32, amp: f32, n: u32) -> Vec<(f32, f32)> {
    let mut s = seed;
    let mut r = || {
        s = (s * 16807) % 2_147_483_647;
        s as f64 / 2_147_483_647.0
    };
    let step = VIEW_W as f64 / n as f64;
    let js_round = |v: f64| (v + 0.5).floor() as f32;
    let mut points = vec![(0.0, horizon)];
    for i in 0..=n {
        let peak = if i % 2 == 1 {
            0.55 + 0.45 * r()
        } else {
            0.12 + 0.3 * r()
        };
        let jitter = if i > 0 && i < n {
            (r() - 0.5) * step * 0.4
        } else {
            0.0
        };
        points.push((
            js_round(i as f64 * step + jitter),
            js_round(horizon as f64 - amp as f64 * peak),
        ));
    }
    points.push((VIEW_W, horizon));
    points
}

/// Dibuja el fondo con `preserveAspectRatio="xMidYMid slice"`.
pub fn draw_wallpaper(canvas: &mut Canvas, w: &Wallpaper) {
    let (cw, ch) = (canvas.width as f32, canvas.height as f32);
    let scale = (cw / VIEW_W).max(ch / VIEW_H);
    let ox = (cw - VIEW_W * scale) * 0.5;
    let oy = (ch - VIEW_H * scale) * 0.5;
    let map = |x: f32, y: f32| (ox + x * scale, oy + y * scale);
    let rect = |x: f32, y: f32, rw: f32, rh: f32| {
        let (px, py) = map(x, y);
        Rect::new(px, py, rw * scale, rh * scale)
    };

    let sky: Vec<(f32, Color)> = w
        .sky
        .iter()
        .enumerate()
        .map(|(i, &c)| (i as f32 / 3.0, Color::hex(c)))
        .collect();
    canvas.fill_rect_vgradient(rect(0.0, 0.0, VIEW_W, HORIZON), &sky);
    if w.stars {
        // Estrellas con semilla fija en la mitad alta del cielo.
        let mut s: u64 = 7;
        let mut r = || {
            s = (s * 16807) % 2_147_483_647;
            s as f32 / 2_147_483_647.0
        };
        for _ in 0..90 {
            let (x, y, size, alpha) = (r() * VIEW_W, r() * HORIZON * 0.6, 0.8 + r() * 1.4, 0.35 + r() * 0.6);
            let (px, py) = map(x, y);
            canvas.fill_circle(px, py, size * scale, Color::hex(0xffffff).with_alpha(alpha));
        }
    }

    let sun = Color::hex(w.sun);
    let (sx, sy) = map(w.sun_at.0, w.sun_at.1);
    canvas.radial_glow(
        sx,
        sy,
        260.0 * scale,
        sun,
        &[(0.0, 0.9), (0.25, 0.35), (1.0, 0.0)],
    );
    canvas.fill_circle(sx, sy, 34.0 * scale, sun.with_alpha(0.95));

    let ridges = [
        ridge(11, HORIZON, 300.0, 9),
        ridge(47, HORIZON, 210.0, 12),
        ridge(83, HORIZON, 120.0, 15),
    ];
    for (points, &color) in ridges.iter().zip(&w.peaks) {
        let mapped: Vec<_> = points.iter().map(|&(x, y)| map(x, y)).collect();
        canvas.fill_polygon(&mapped, Color::hex(color), |_| 1.0);
    }

    canvas.fill_rect_vgradient(
        rect(0.0, HORIZON, VIEW_W, VIEW_H - HORIZON),
        &[(0.0, Color::hex(w.lake[0])), (1.0, Color::hex(w.lake[1]))],
    );

    // El grupo de reflejo del SVG aplica su máscara en el espacio ya espejado:
    // la máscara cubre la zona sobre el horizonte, donde no hay contenido
    // reflejado, así que el prototipo no muestra reflejo. Se reproduce igual.

    for (i, y) in [600.0, 640.0, 700.0, 780.0].into_iter().enumerate() {
        let i = i as f32;
        let r = rect(220.0 + i * 130.0, y, 520.0 - i * 70.0, 2.0);
        canvas.fill_rounded(r, scale, Color::WHITE.with_alpha(0.16 - i * 0.03));
    }
    canvas.fill_rect_vgradient(
        rect(0.0, HORIZON - 1.0, VIEW_W, 2.0),
        &[(0.0, Color::WHITE.with_alpha(0.18))],
    );
}

/// Matiz de cada aplicación del sistema (`SYSTEM_APPS[].hue`).
pub fn app_hue(id: &str) -> Color {
    Color::hex(match id {
        "archivos" => 0x5b8df5,
        "navegador" => 0x2bb3a3,
        "fotos" => 0xf0883e,
        "codigo" => 0x2fa59f,
        "terminal" => 0x7d83a8,
        "notas" => 0xe7b043,
        "calculadora" => 0x8a7df0,
        "juegos" => 0x6b6fd8,
        "monitor" => 0xe5565f,
        "tienda" => 0x4a86f5,
        "ajustes" => 0x9a7df0,
        crate::dock::LAUNCHER_ID => 0x6b6fd8,
        // Otras apps: un matiz estable a partir de su id.
        other => {
            const HUES: [u32; 6] = [0x5b8df5, 0x2bb3a3, 0xf0883e, 0xe7b043, 0x8a7df0, 0xe5565f];
            let hash = other.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
            HUES[hash as usize % HUES.len()]
        }
    })
}

/// Siluetas de objetos cotidianos, sin placa de fondo compartida.
fn draw_system_object(canvas: &mut Canvas, rect: Rect, id: &str) -> bool {
    let r = |x: f32, y: f32, w: f32, h: f32| Rect::new(
        rect.x + rect.w * x, rect.y + rect.h * y, rect.w * w, rect.h * h);
    use cairn_theme::colors::BRAND;
    let ink = Color::from(BRAND.night);
    let indigo = Color::from(BRAND.indigo);
    let lavender = Color::from(BRAND.lavender);
    let mist = Color::from(BRAND.mist);
    let sun = Color::from(BRAND.sun);
    let iris = indigo.mix(lavender, 0.48);
    match id {
        "archivos" => {
            canvas.fill_rounded(r(0.1, 0.16, 0.37, 0.25), rect.w * 0.05, indigo);
            canvas.fill_rounded(r(0.1, 0.27, 0.8, 0.57), rect.w * 0.06, indigo);
            canvas.fill_rounded(r(0.15, 0.34, 0.7, 0.36), rect.w * 0.02, mist);
            canvas.fill_rounded_with(r(0.08, 0.4, 0.84, 0.46), rect.w * 0.055,
                |t| lavender.mix(iris, t));
        }
        "terminal" | "monitor" => {
            canvas.fill_rounded(r(0.07, 0.16, 0.86, 0.65), rect.w * 0.065, iris);
            canvas.fill_rounded(r(0.11, 0.2, 0.78, 0.55), rect.w * 0.035, ink);
            if id == "terminal" {
                crate::icon::draw(canvas, "Terminal", r(0.28, 0.26, 0.44, 0.44), 2.0, mist);
            } else {
                canvas.fill_rounded(r(0.45, 0.78, 0.1, 0.08), rect.w * 0.01, iris);
                canvas.fill_rounded(r(0.3, 0.85, 0.4, 0.04), rect.w * 0.02, lavender);
                crate::icon::draw(canvas, "Activity", r(0.26, 0.23, 0.48, 0.48), 2.0, sun);
            }
        }
        "notas" => {
            // Bloc: hoja clara con tapa de color y renglones.
            canvas.fill_rounded_with(r(0.16, 0.12, 0.68, 0.78), rect.w * 0.07,
                |t| mist.mix(lavender, t * 0.6));
            canvas.fill_rounded(r(0.16, 0.12, 0.68, 0.17), rect.w * 0.07, sun);
            canvas.fill_rect(r(0.16, 0.22, 0.68, 0.07), sun);
            for (i, w) in [0.48, 0.48, 0.32].into_iter().enumerate() {
                canvas.fill_rounded(r(0.26, 0.42 + i as f32 * 0.14, w, 0.05), rect.w * 0.025, iris);
            }
        }
        "calculadora" => {
            // Cuerpo, pantalla con la cifra y teclado de 3×3 con la tecla «=».
            canvas.fill_rounded(r(0.17, 0.08, 0.66, 0.84), rect.w * 0.1, iris);
            canvas.fill_rounded(r(0.24, 0.15, 0.52, 0.2), rect.w * 0.045, ink);
            canvas.fill_rounded(r(0.46, 0.22, 0.24, 0.06), rect.w * 0.02, sun);
            for i in 0..9 {
                let x = 0.24 + (i % 3) as f32 * 0.185;
                let y = 0.41 + (i / 3) as f32 * 0.165;
                let color = if i == 8 { sun } else if i % 3 == 2 { lavender } else { mist };
                canvas.fill_rounded(r(x, y, 0.15, 0.13), rect.w * 0.035, color);
            }
        }
        "juegos" => {
            // Mando: dos empuñaduras, cruceta y botones.
            canvas.fill_rounded_with(r(0.07, 0.42, 0.33, 0.42), rect.w * 0.15, |t| lavender.mix(iris, 1.0 - t * 0.6));
            canvas.fill_rounded_with(r(0.6, 0.42, 0.33, 0.42), rect.w * 0.15, |t| lavender.mix(iris, 1.0 - t * 0.6));
            canvas.fill_rounded(r(0.1, 0.25, 0.8, 0.43), rect.w * 0.19, lavender);
            canvas.fill_rounded(r(0.21, 0.42, 0.22, 0.075), rect.w * 0.025, ink);
            canvas.fill_rounded(r(0.2825, 0.3475, 0.075, 0.22), rect.w * 0.025, ink);
            canvas.fill_rounded(r(0.67, 0.34, 0.11, 0.11), rect.w * 0.055, sun);
            canvas.fill_rounded(r(0.57, 0.46, 0.11, 0.11), rect.w * 0.055, mist);
        }
        "tienda" => {
            canvas.stroke_rounded(r(0.36, 0.12, 0.28, 0.38), rect.w * 0.14, rect.w * 0.065, sun);
            canvas.fill_rounded_with(r(0.15, 0.31, 0.7, 0.57), rect.w * 0.1,
                |t| mist.mix(lavender, t));
            crate::topbar::draw_cairn_mark(canvas, r(0.29, 0.38, 0.42, 0.42), 1.0);
        }
        crate::dock::LAUNCHER_ID => {
            for (i, color) in [lavender, sun, iris, mist].into_iter().enumerate() {
                let x = 0.15 + (i % 2) as f32 * 0.39;
                let y = 0.15 + (i / 2) as f32 * 0.39;
                canvas.fill_rounded(r(x, y, 0.31, 0.31), rect.w * 0.09, color);
            }
        }
        "ajustes" => {
            if let Some(lines) = crate::icon::polylines("Settings", r(0.08, 0.08, 0.84, 0.84)) {
                for line in lines {
                    // El círculo interior queda como detalle mecánico oscuro.
                    canvas.fill_polygon(&line, lavender, |_| 1.0);
                }
            }
            canvas.fill_rounded(r(0.36, 0.36, 0.28, 0.28), rect.w * 0.14, ink);
            canvas.fill_rounded(r(0.43, 0.43, 0.14, 0.14), rect.w * 0.07, sun);
        }
        _ => return false,
    }
    true
}

pub fn draw_app_icon(
    canvas: &mut Canvas,
    rect: Rect,
    id: &str,
    label: &str,
    text: &mut dyn TextPainter,
) {
    // Apps de terceros con icono propio (Brave…): su imagen, sin mosaico.
    let side = rect.w.round().max(1.0);
    if let Some(image) = crate::app_icons::image(id, side as u32) {
        canvas.drop_shadow(
            Rect::new(rect.x + side * 0.08, rect.y + side * 0.08, side * 0.84, side * 0.84),
            side * 0.2,
            Shadow {
                offset_x: 0.0,
                offset_y: 4.0,
                blur: 10.0,
                spread: -4.0,
                color: Color::BLACK.with_alpha(0.35),
            },
        );
        canvas.draw_canvas(&image, rect.x.round() as i32, rect.y.round() as i32);
        return;
    }
    if draw_system_object(canvas, rect, id) { return; }
    let hue = app_hue(id);
    // Glifos de sistema sobre transparencia, compartidos por dock y lanzador.
    let side = rect.w * 0.78;
    let glyph = Rect::new(rect.x + (rect.w - side) * 0.5, rect.y + (rect.h - side) * 0.5, side, side);
    // Las apps sin glifo propio llevan su inicial.
    let known = crate::launch::desktop_id(id).is_some() || id == crate::dock::LAUNCHER_ID;
    let name = if known { crate::icon::app_icon_name(id) } else { "" };
    let shadow = Rect::new(glyph.x, glyph.y + 1.0, glyph.w, glyph.h);
    crate::icon::draw(canvas, name, shadow, 2.0, Color::BLACK.with_alpha(0.25));
    if !crate::icon::draw(canvas, name, glyph, 2.0, hue.mix(Color::WHITE, 0.35)) {
        let initial: String = label.chars().take(1).collect();
        let style = TextStyle {
            size_px: rect.w * 0.46,
            weight: 700.0,
            display: true,
            color: Color::WHITE,
        };
        let width = text.measure(&initial, style);
        text.draw(canvas, rect.x + (rect.w - width) * 0.5, rect.y + rect.h * 0.67, &initial, style);
    }
}

/// Dibuja el dock en un lienzo que cubre toda la salida (o su franja inferior).
/// `origin_y` es la posición del lienzo dentro de la salida.
pub fn draw_dock(
    canvas: &mut Canvas,
    dock: &DockState,
    theme: &ThemeTokens,
    output: (f32, f32),
    origin_y: f32,
    text: &mut dyn TextPainter,
) -> Rect {
    let r = dock.container_rect(output.0, output.1);
    let rect = Rect::new(r.x, r.y - origin_y, r.w, r.h);
    if dock.mode == DockMode::FullBar {
        // Barra de borde a borde: vidrio con un filo superior, sin sombra.
        let b = DockState::bar_rect(output.0, output.1);
        let bar = Rect::new(b.x, b.y - origin_y, b.w, b.h);
        canvas.fill_rect(bar, theme.surface.into());
        canvas.fill_rect(Rect::new(bar.x, bar.y, bar.w, 1.0), theme.edge.into());
        draw_dock_icons(canvas, dock, theme, rect, output, origin_y, text);
        return bar;
    }
    let radius = RADII.popover_px;
    canvas.drop_shadow(
        rect,
        radius,
        Shadow {
            offset_x: 0.0,
            offset_y: 22.0,
            blur: 44.0,
            spread: -24.0,
            color: Color::new(8.0 / 255.0, 10.0 / 255.0, 40.0 / 255.0, 0.6),
        },
    );
    canvas.fill_rounded(rect, radius, theme.surface.into());
    canvas.stroke_rounded(rect, radius, 1.0, theme.edge.into());
    canvas.inset_highlight(rect, radius, theme.hi.into());
    draw_dock_icons(canvas, dock, theme, rect, output, origin_y, text);
    rect
}

/// Iconos, indicadores, arrastre y etiqueta del dock dentro de `rect`.
fn draw_dock_icons(
    canvas: &mut Canvas,
    dock: &DockState,
    theme: &ThemeTokens,
    rect: Rect,
    output: (f32, f32),
    origin_y: f32,
    text: &mut dyn TextPainter,
) {
    let padding = crate::dock::DOCK_PADDING;
    let vertical = dock.mode == DockMode::Lateral;
    let origin = dock.icons_start(output) - if vertical { origin_y } else { 0.0 };
    let mut tip = None;
    for (slot, start, size) in dock.layout(true) {
        let cursor = origin + start;
        let index = match slot {
            Slot::Item(index) => index,
            Slot::Placeholder => continue,
            Slot::Separator => {
                let line = Color::from(theme.line_strong);
                let r = if vertical {
                    Rect::new(rect.x + 10.0, cursor, rect.w - 20.0, 1.0)
                } else {
                    Rect::new(cursor, rect.y + 10.0, 1.0, rect.h - 20.0)
                };
                canvas.fill_rect_vgradient(r, &[(0.0, line)]);
                continue;
            }
        };
        let item = &dock.items[index];
        if dock.landing.as_deref() == Some(item.id.as_str()) {
            continue;
        }
        let cursor = cursor + item.slide.value;
        let hop = item.bounce_offset();
        // Los iconos crecen hacia fuera del dock, alineados al borde inferior/izquierdo.
        let slot = if vertical {
            Rect::new(rect.x + padding - hop, cursor, size, size)
        } else {
            Rect::new(cursor, rect.y + rect.h - padding - size + hop, size, size)
        };
        let scale = item.grow.value.clamp(0.0, 1.2) * if item.pressed { crate::dock::PRESS_SCALE } else { 1.0 };
        if scale < 0.05 {
            continue;
        }
        let icon = if scale != 1.0 {
            let s = size * scale;
            Rect::new(slot.x + (size - s) * 0.5, slot.y + (size - s) * 0.5, s, s)
        } else {
            slot
        };
        if dock.mode == DockMode::FullBar && (item.pressed || dock.hover == Some(index)) {
            // Barra de tareas: se ilumina la casilla, el icono no crece.
            let cell = Rect::new(slot.x - 4.0, rect.y + 4.0, size + 8.0, rect.h - 8.0);
            let ink = Color::from(theme.text);
            canvas.fill_rounded(cell, 8.0, ink.with_alpha(if item.pressed { 0.07 } else { 0.12 }));
        }
        draw_app_icon(canvas, icon, &item.id, &item.label, text);
        if item.running {
            // Punto de 4 px a 7 px del icono; hueco (anillo) si está minimizada.
            let dot = Color::from(theme.accent_text);
            let base = if vertical {
                Rect::new(rect.x + padding - 7.0, cursor + size * 0.5 - 5.0, 3.0, 10.0)
            } else {
                Rect::new(cursor + size * 0.5 - 2.0, rect.y + rect.h - padding + 3.0, 4.0, 4.0)
            };
            if item.minimized {
                canvas.stroke_rounded(base, 2.0, 1.2, dot.with_alpha(0.8));
            } else {
                canvas.fill_rounded(base, if vertical { 1.5 } else { 2.0 }, dot);
            }
        }
        if dock.hover == Some(index) && !dock.hide_tip {
            tip = Some((slot, item.label.as_str()));
        }
    }
    if let Some((slot, label)) = tip {
        draw_tooltip(canvas, theme, slot, label, vertical, text);
    }
}

/// Lado de la superficie que lleva el icono arrastrado: cabe el icono más grande
/// con su sombra y, encima, la etiqueta.
pub const GHOST_W: u32 = 240;
pub const GHOST_H: u32 = 220;
/// Centro del icono dentro de esa superficie.
pub const GHOST_CENTER: (f32, f32) = (120.0, 140.0);

/// Icono que se lleva con el puntero, con su etiqueta si al soltarlo pasa algo.
pub fn draw_ghost(
    canvas: &mut Canvas,
    theme: &ThemeTokens,
    (id, label): (&str, &str),
    (size, alpha): (f32, f32),
    tip: Option<&str>,
    text: &mut dyn TextPainter,
) {
    let (cx, cy) = GHOST_CENTER;
    let rect = Rect::new(cx - size * 0.5, cy - size * 0.5, size, size);
    // La sombra se despega del icono: está levantado.
    canvas.drop_shadow(
        Rect::new(rect.x + size * 0.1, rect.y + size * 0.1, size * 0.8, size * 0.8),
        size * 0.22,
        Shadow { offset_x: 0.0, offset_y: size * 0.16, blur: 24.0, spread: -4.0, color: Color::BLACK.with_alpha(0.4) },
    );
    draw_app_icon(canvas, rect, id, label, text);
    if let Some(tip) = tip {
        draw_tooltip(canvas, theme, rect, tip, false, text);
    }
    if alpha < 1.0 {
        for px in canvas.data.iter_mut() {
            px.iter_mut().for_each(|c| *c *= alpha.max(0.0));
        }
    }
}

/// Zonas pulsables de los extremos de la barra completa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarHit {
    /// Selector de escritorios.
    Spaces,
    Control,
    Power,
    Privacy,
    /// Fecha y hora: abre la isla con Avisos.
    Clock,
}

/// Extremos de la barra completa (`desktop-*-barra.png`): selector de escritorios a la
/// izquierda; bandeja, fecha y hora a la derecha. `bar` en coordenadas del
/// lienzo. Devuelve las zonas pulsables.
pub fn draw_bar_ends(
    canvas: &mut Canvas,
    theme: &ThemeTokens,
    bar: Rect,
    clock: &str,
    unread: usize,
    spaces: (usize, usize),
    sensors: &[crate::controls::Sensor],
    text: &mut dyn TextPainter,
) -> Vec<(Rect, BarHit)> {
    let mut hits = Vec::new();
    let cy = bar.y + bar.h * 0.5;
    let ink: Color = theme.text.into();
    let muted: Color = theme.muted.into();
    // Selector de escritorios, con el activo resaltado como en la isla.
    let count = spaces.0.max(1).min(8);
    for i in 0..count {
        let dot = Rect::new(bar.x + 20. + i as f32 * 14., cy - 3., if i == spaces.1 { 12. } else { 6. }, 6.);
        canvas.fill_rounded(dot, 3., if i == spaces.1 { theme.accent.into() } else { muted });
    }
    let x = bar.x + 24. + count as f32 * 14.;
    icon(canvas, "Layers", x, cy - 8., 16., ink);
    hits.push((Rect::new(bar.x + 8., bar.y + 4., x + 24. - bar.x, bar.h - 8.), BarHit::Spaces));
    // Fecha y hora a la derecha.
    let ts = style(13.0, 600.0, false, ink);
    let tw = text.measure(clock, ts);
    let mut x = bar.x + bar.w - 20.0 - tw;
    text.draw(canvas, x, cy + 4.5, clock, ts);
    hits.push((Rect::new(x - 8.0, bar.y + 6.0, tw + 16.0, bar.h - 12.0), BarHit::Clock));
    if unread > 0 {
        canvas.fill_circle(x - 10.0, cy, 3.5, theme.accent.into());
        x -= 12.0;
    }
    // Energía, centro de control y, si algo está en uso, privacidad.
    x -= 22.0;
    for (glyph, hit) in [("Power", BarHit::Power), ("SlidersHorizontal", BarHit::Control)] {
        x -= 16.0;
        icon(canvas, glyph, x, cy - 8.0, 16.0, ink);
        hits.push((Rect::new(x - 8.0, bar.y + 8.0, 32.0, bar.h - 16.0), hit));
        x -= 18.0;
    }
    if !sensors.is_empty() {
        let w = crate::topbar::privacy_width(sensors.len());
        x -= w - 8.0;
        // Sobre la barra clara los colores necesitan un fondo oscuro.
        let pill = Rect::new(x - 4.0, cy - 13.0, w, 26.0);
        canvas.fill_rounded(pill, 13.0, Color::new(0.05, 0.055, 0.15, 0.80));
        crate::topbar::draw_sensors(canvas, sensors, x + 2.0, cy, 1.0, 0.0);
        hits.push((pill, BarHit::Privacy));
    }
    hits
}

/// Etiqueta `.tip` con el nombre de la app, 12 px por encima del icono
/// (o a su derecha en el dock lateral).
fn draw_tooltip(
    canvas: &mut Canvas,
    theme: &ThemeTokens,
    slot: Rect,
    label: &str,
    vertical: bool,
    text: &mut dyn TextPainter,
) {
    let style = TextStyle {
        size_px: 12.0,
        weight: 600.0,
        display: false,
        color: theme.text.into(),
    };
    let w = text.measure(label, style).ceil() + 22.0;
    let h = 26.0;
    let r = if vertical {
        Rect::new(slot.x + slot.w + 12.0, slot.y + (slot.h - h) * 0.5, w, h)
    } else {
        Rect::new(slot.x + (slot.w - w) * 0.5, slot.y - 12.0 - h, w, h)
    };
    canvas.drop_shadow(
        r,
        8.0,
        Shadow {
            offset_x: 0.0,
            offset_y: 6.0,
            blur: 16.0,
            spread: -6.0,
            color: Color::new(8.0 / 255.0, 10.0 / 255.0, 40.0 / 255.0, 0.45),
        },
    );
    canvas.fill_rounded(r, 8.0, theme.pop.into());
    canvas.stroke_rounded(r, 8.0, 1.0, theme.edge.into());
    text.draw(canvas, r.x + 11.0, r.y + 17.5, label, style);
}

/// Colores fijos de la isla (`DARK` en `islands/shared.jsx`): siempre oscura.
mod island_ink {
    use crate::paint::Color;
    pub fn text() -> Color { Color::hex(0xf2f3ff) }
    pub fn muted() -> Color { Color::hex(0x9aa0d6) }
    pub fn dim() -> Color { Color::hex(0x8f94c4) }
    pub fn accent() -> Color { Color::hex(0xb8bcff) }
    pub fn ok() -> Color { Color::hex(0x7ee0a1) }
    pub fn warn() -> Color { Color::hex(0xffc46b) }
    pub fn danger() -> Color { Color::hex(0xff7a7a) }
    pub fn card() -> Color { Color::WHITE.with_alpha(0.07) }
}

/// Zona pulsable de la isla abierta, en coordenadas de la superficie.
pub type IslandHit = (Rect, IslandAction);

fn style(size_px: f32, weight: f32, display: bool, color: Color) -> TextStyle {
    TextStyle { size_px, weight, display, color }
}

/// Recorta `text` con «…» para que quepa en `max` píxeles.
pub(crate) fn fit(text: &str, max: f32, style: TextStyle, painter: &mut dyn TextPainter) -> String {
    if painter.measure(text, style) <= max {
        return text.to_string();
    }
    // Buscar el prefijo sin volver a medir miles de sufijos por cada cuadro.
    // Los cortes son límites UTF-8, también para avisos con emoji o acentos.
    let boundaries: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let mut low = 0;
    let mut high = boundaries.len();
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        let end = boundaries.get(mid).copied().unwrap_or(text.len());
        let candidate = format!("{}…", &text[..end]);
        if painter.measure(&candidate, style) <= max {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let end = boundaries.get(low).copied().unwrap_or(text.len());
    format!("{}…", &text[..end])
}

/// Anillo de progreso (`ProgressRing`): pista tenue y arco desde arriba en sentido horario.
pub fn draw_ring(canvas: &mut Canvas, cx: f32, cy: f32, size: f32, stroke: f32, value: f32, color: Color) {
    let r = (size - stroke) * 0.5;
    let point = |a: f32| (cx + r * a.cos(), cy + r * a.sin());
    let steps = 96;
    let track: Vec<_> = (0..=steps)
        .map(|i| point(i as f32 / steps as f32 * std::f32::consts::TAU))
        .collect();
    crate::icon::stroke_lines(canvas, &[track], stroke, Color::WHITE.with_alpha(0.18));
    let value = value.clamp(0.0, 1.0);
    if value > 0.0 {
        let n = ((steps as f32 * value).ceil() as usize).max(2);
        let start = -std::f32::consts::FRAC_PI_2;
        let arc: Vec<_> = (0..=n)
            .map(|i| point(start + i as f32 / n as f32 * value * std::f32::consts::TAU))
            .collect();
        crate::icon::stroke_lines(canvas, &[arc], stroke, color);
    }
}

fn icon(canvas: &mut Canvas, name: &str, x: f32, y: f32, size: f32, color: Color) {
    crate::icon::draw(canvas, name, Rect::new(x, y, size, size), 2.0, color);
}

/// Fila compacta (34 px): reloj, temporizador o aviso breve.
fn draw_island_compact(
    canvas: &mut Canvas,
    island: &DynamicIslandState,
    rect: Rect,
    clock: (&str, &str),
    text: &mut dyn TextPainter,
) {
    let cy = rect.y + ISLAND_CLOSED_HEIGHT * 0.5;
    let (left, right) = (rect.x + 14.0, rect.x + rect.w - 14.0);
    match &island.mode {
        IslandMode::Flash { text: message } => {
            let glyph = if island.notices.is_empty() { "Info" } else { "Bell" };
            icon(canvas, glyph, left, cy - 7.5, 15.0, island_ink::accent());
            let s = style(12.5, 600.0, false, island_ink::text());
            let from = left + 15.0 + 10.0;
            let shown = fit(message, right - from, s, text);
            let w = text.measure(&shown, s);
            text.draw(canvas, from + (right - from - w) * 0.5, cy + 4.5, &shown, s);
        }
        IslandMode::Power { tone, text: message, percent } => {
            use crate::battery_alerts::PowerTone;
            let t = island.flash_elapsed();
            let plugged = matches!(tone, PowerTone::Charging | PowerTone::Full);
            // Pila que se llena hasta su nivel; al cargar la recorre un brillo.
            let mut look = crate::topbar::BatteryLook::new(*percent, *tone == PowerTone::Charging, *tone == PowerTone::Full, "horizontal", "none");
            let grow = 1.0 - (1.0 - (t / 0.9).min(1.0)).powi(3);
            look.fill = look.fill * grow;
            if plugged {
                look.wave = 1.0 - ((t - 1.6) / 0.6).clamp(0.0, 1.0);
                look.phase = (t * 0.9).fract();
            }
            // Baja o muy baja: la pila late para llamar la atención.
            let pulse = if matches!(tone, PowerTone::Low | PowerTone::Critical) { 0.65 + 0.35 * (t * 5.0).cos().abs() } else { 1.0 };
            let slot = Rect::new(left - 7.0, cy - 10.0, 30.0, 20.0);
            crate::topbar::draw_battery(canvas, slot, cy, look, pulse, text);
            let color = match tone {
                PowerTone::Low => island_ink::warn(),
                PowerTone::Critical => island_ink::danger(),
                _ => island_ink::text(),
            };
            // El texto entra deslizándose tras la pila.
            let enter = 1.0 - (1.0 - ((t - 0.1) / 0.35).clamp(0.0, 1.0)).powi(3);
            let s = style(12.5, 600.0, false, color.with_alpha(enter));
            let from = left + 30.0;
            let shown = fit(message, right - from, s, text);
            let w = text.measure(&shown, s);
            text.draw(canvas, from + (right - from - w) * 0.5 + (1.0 - enter) * 10.0, cy + 4.5, &shown, s);
        }
        IslandMode::Timer { left_secs, done, .. } => {
            draw_ring(canvas, left + 11.0, cy, 22.0, 3.0, island.timer.fraction(), island_ink::accent());
            let time = style(13.5, 700.0, true, island_ink::text());
            let (label, color) = if *done {
                (String::from(tr("¡Listo!")), island_ink::ok())
            } else {
                (crate::island::mmss(*left_secs), island_ink::accent())
            };
            let count = style(13.0, 600.0, false, color);
            let (wt, wc) = (text.measure(clock.0, time), text.measure(&label, count));
            let gap = ((right - left) - (22.0 + wt + wc)) * 0.5;
            text.draw(canvas, left + 22.0 + gap, cy + 5.0, clock.0, time);
            text.draw(canvas, right - wc, cy + 4.5, &label, count);
        }
        IslandMode::Notice(_) => {}
        IslandMode::Media { title, playing } => {
            icon(canvas, if *playing { "Music2" } else { "Pause" }, left, cy - 8., 16., island_ink::accent());
            let s = style(12.5, 600., false, island_ink::text());
            let label = fit(title, right - left - 28., s, text);
            text.draw(canvas, left + 26., cy + 4., &label, s);
        }
        IslandMode::Idle => {
            // Avisos sin leer: contador a la derecha, que se lleva su hueco.
            let right = if island.unread > 0 {
                let label = island.unread.min(9).to_string();
                let s = style(10.5, 700.0, false, Color::hex(0x14163f));
                let bx = right - 8.0;
                canvas.fill_circle(bx, cy, 8.5, island_ink::accent());
                let w = text.measure(&label, s);
                text.draw(canvas, bx - w * 0.5, cy + 3.8, &label, s);
                right - 22.0
            } else {
                right
            };
            // Hora alineada a la derecha, punto central y fecha a la izquierda.
            // Si la fecha no cabe en su mitad, el grupo entero se centra.
            let time = style(14.5, 700.0, true, island_ink::text());
            if !island.show_date {
                let w = text.measure(clock.0, time);
                text.draw(canvas, left + (right - left - w) * 0.5, cy + 5.0, clock.0, time);
                return;
            }
            let date = style(12.5, 500.0, false, island_ink::muted());
            let (wt, wd) = (text.measure(clock.0, time), text.measure(clock.1, date));
            let half = (right - left) * 0.5 - 11.5;
            let mut cx = rect.x + rect.w * 0.5;
            if wt > half || wd > half {
                let group = wt + 23.0 + wd;
                cx = left + ((right - left) - group).max(0.0) * 0.5 + wt + 11.5;
            }
            text.draw(canvas, cx - 11.5 - wt, cy + 5.0, clock.0, time);
            canvas.fill_circle(cx, cy, 1.5, Color::hex(0x7c82b8));
            let shown = fit(clock.1, right - (cx + 11.5), date, text);
            text.draw(canvas, cx + 11.5, cy + 4.5, &shown, date);
        }
    }
}

fn draw_calendar(canvas: &mut Canvas, offset: i32, x: f32, width: f32, y: f32,
                 text: &mut dyn TextPainter, hits: &mut Vec<IslandHit>) {
    let today = crate::clock::local_time();
    let (month, year, first, days) = crate::clock::calendar_month(today, offset);
    let title = format!("{month} {year}");
    text.draw(canvas, x + 12., y + 17., &title, style(15., 650., false, Color::WHITE));
    for (dx, name, delta) in [(108., "ChevronLeft", -1), (28., "ChevronRight", 1)] {
        let left = x + width - dx;
        icon(canvas, name, left + 6., y + 4., 16., island_ink::accent());
        hits.push((Rect::new(left, y, 28., 24.), IslandAction::Month(delta)));
    }
    let button = Rect::new(x + width - 80., y, 52., 24.);
    canvas.fill_rounded(button, 12., island_ink::card());
    let mut center = |cx: f32, baseline: f32, label: &str, s: TextStyle, canvas: &mut Canvas| {
        let left = cx - text.measure(label, s) * 0.5;
        text.draw(canvas, left, baseline, label, s);
    };
    center(button.x + 26., y + 16., tr("Hoy"), style(11., 600., false, island_ink::accent()), canvas);
    hits.push((button, IslandAction::Today));
    let column = |n: u32| x + (n as f32 + 0.5) * width / 7.;
    for n in 0..7 {
        center(column(n), y + 39., crate::clock::calendar_day(n as usize),
               style(11., 600., false, island_ink::muted()), canvas);
    }
    let row_height = 108. / (first + days).div_ceil(7) as f32;
    for day in 1..=days {
        let cell = first + day - 1;
        let cx = column(cell % 7);
        let cy = y + 44. + ((cell / 7) as f32 + 0.5) * row_height;
        let color = if offset == 0 && day == today.day {
            canvas.fill_rounded(Rect::new(cx - 12., cy - 9., 24., 18.), 9., island_ink::accent());
            Color::from(cairn_theme::colors::BRAND.night)
        } else if cell % 7 >= 5 { island_ink::accent() } else { Color::WHITE };
        center(cx, cy + 4., &day.to_string(), style(12., 600., false, color), canvas);
    }
}

/// Vista abierta: pestañas y su contenido en una caja de 448 px centrada.
fn draw_island_open(
    canvas: &mut Canvas,
    island: &DynamicIslandState,
    rect: Rect,
    clock: (&str, &str),
    text: &mut dyn TextPainter,
    hits: &mut Vec<IslandHit>,
) {
    let x0 = rect.x + (rect.w - ISLAND_OPEN_WIDTH) * 0.5 + 16.0;
    let inner = ISLAND_OPEN_WIDTH - 32.0;
    let top = rect.y + 10.0;

    // Pestañas: solo las vistas elegidas en Ajustes.
    let mut x = x0;
    let tabs = &island.tabs;
    let tab_style = style(12., 600., false, Color::WHITE);
    let widths: Vec<f32> = tabs.iter().map(|tab| text.measure(tab.label(), tab_style)
        + if *tab == IslandTab::Timer && island.timer.active() { 12. } else { 0. }).collect();
    let total = widths.iter().sum::<f32>();
    let available = inner - 4. * (widths.len().max(1) - 1) as f32;
    let padding = ((available - total) / widths.len().max(1) as f32).clamp(6., 28.);
    let scale = ((available - padding * widths.len() as f32) / total.max(1.)).min(1.);
    let mut rects = Vec::with_capacity(tabs.len());
    for width in &widths {
        let w = width * scale + padding;
        rects.push(Rect::new(x, top, w, 28.0));
        x += w + 4.0;
    }
    // Píldora de la elegida: se desliza entre pestañas (y estira su ancho).
    if !rects.is_empty() {
        let pos = island.tab_pos.value.clamp(0.0, (rects.len() - 1) as f32);
        let (i, f) = (pos.floor() as usize, pos.fract());
        let (a, b) = (rects[i], rects[(i + 1).min(rects.len() - 1)]);
        let pill = Rect::new(a.x + (b.x - a.x) * f, top, a.w + (b.w - a.w) * f, 28.0);
        canvas.fill_rounded(pill, 14.0, Color::WHITE.with_alpha(0.14));
    }
    for (tab, r) in tabs.iter().zip(&rects) {
        let selected = island.tab == *tab;
        let s = style(12.0, 600.0, false, if selected { Color::WHITE } else { island_ink::muted() });
        let dot = *tab == IslandTab::Timer && island.timer.active();
        let label = fit(tab.label(), r.w - if dot { 16.0 } else { 6.0 }, s, text);
        let left = r.x + (r.w - text.measure(&label, s)) * 0.5 - if dot { 5.0 } else { 0.0 };
        text.draw(canvas, left, top + 18.5, &label, s);
        if dot {
            let color = if island.timer.done { island_ink::ok() } else { island_ink::accent() };
            canvas.fill_circle(r.x + r.w - 7.0, top + 14.0, 3.0, color);
        }
        hits.push((*r, IslandAction::Tab(*tab)));
    }
    let header = format!("{} · {}", clock.0, clock.1);
    let hs = style(12.0, 600.0, false, island_ink::muted());
    let hw = text.measure(&header, hs);
    if x + 8.0 + hw <= x0 + inner {
        text.draw(canvas, x0 + inner - hw, top + 18.5, &header, hs);
    }

    let body = top + 38.0;
    // El contenido nuevo entra desde el lado de la pestaña y aparece.
    let t = island.tab_change.value.clamp(0.0, 1.0);
    let draw_body = |canvas: &mut Canvas, x0: f32, text: &mut dyn TextPainter, hits: &mut Vec<IslandHit>| match island.tab {
        IslandTab::Calendar => draw_calendar(canvas, island.month_offset, x0, inner, body, text, hits),
        IslandTab::Ahora => draw_island_now(canvas, island, x0, inner, body, text, hits),
        IslandTab::Timer => draw_island_timer(canvas, island, x0, inner, body, text, hits),
        IslandTab::Avisos => draw_island_notices(canvas, island, x0, inner, body, text, hits),
        IslandTab::Bandeja => draw_island_tray(canvas, island, x0, inner, body, text, hits),
    };
    if t >= 0.999 {
        draw_body(canvas, x0, text, hits);
        return;
    }
    let shift = (1.0 - t) * 28.0 * island.tab_dir;
    let mut layer = Canvas::new(canvas.width, canvas.height);
    draw_body(&mut layer, x0 + shift, text, hits);
    let clip = Rect::new(rect.x, body - 4.0, rect.w, rect.y + rect.h - body + 4.0);
    layer.mask_rounded(clip, 0.0, t);
    canvas.draw_canvas(&layer, 0, 0);
}

/// Avisos: las últimas notificaciones de las aplicaciones.
fn draw_island_notices(
    canvas: &mut Canvas,
    island: &DynamicIslandState,
    x0: f32,
    inner: f32,
    body: f32,
    text: &mut dyn TextPainter,
    hits: &mut Vec<IslandHit>,
) {
    let caption = style(11.5, 500.0, false, island_ink::dim());
    text.draw(canvas, x0, body + 12.0, tr("Notificaciones"), caption);
    if island.notices.is_empty() {
        icon(canvas, "Bell", x0 + inner * 0.5 - 11.0, body + 46.0, 22.0, island_ink::dim());
        let s = style(12.0, 450.0, false, island_ink::dim());
        let msg = tr("No hay notificaciones");
        let w = text.measure(msg, s);
        text.draw(canvas, x0 + (inner - w) * 0.5, body + 92.0, msg, s);
        return;
    }
    // «Limpiar»: pastilla a la derecha del encabezado.
    let ls = style(11.5, 600.0, false, island_ink::text());
    let lw = text.measure(tr("Limpiar"), ls) + 20.0;
    let clear = Rect::new(x0 + inner - lw, body - 4.0, lw, 22.0);
    canvas.fill_rounded(clear, 11.0, Color::WHITE.with_alpha(0.12));
    text.draw(canvas, clear.x + 10.0, clear.y + 15.0, tr("Limpiar"), ls);
    hits.push((clear, IslandAction::ClearNotices));
    let shown_count = 3;
    for (index, notice) in island.notices.iter().take(shown_count).enumerate() {
        let r = Rect::new(x0, body + 22.0 + index as f32 * 44.0, inner, 40.0);
        canvas.fill_rounded(r, 12.0, island_ink::card());
        if let Some(id) = &notice.icon {
            draw_app_icon(canvas, Rect::new(r.x + 8.0, r.y + 8.0, 24.0, 24.0), id, &notice.app, text);
        } else {
            canvas.fill_circle(r.x + 20.0, r.y + 20.0, 12.0, island_ink::accent().with_alpha(0.22));
            icon(canvas, "Bell", r.x + 13.5, r.y + 13.5, 13.0, island_ink::accent());
        }
        let title = style(12.0, 650.0, false, island_ink::text());
        let line = if notice.app.is_empty() {
            notice.title.clone()
        } else {
            format!("{} · {}", notice.app, notice.title)
        };
        let shown = fit(&line, r.w - 76.0, title, text);
        text.draw(canvas, r.x + 40.0, r.y + 17.0, &shown, title);
        let s = style(11.5, 450.0, false, island_ink::muted());
        let shown = fit(&notice.body, r.w - 76.0, s, text);
        text.draw(canvas, r.x + 40.0, r.y + 32.0, &shown, s);
        // × para descartarla; va antes en `hits` para ganar a la tarjeta.
        let close = Rect::new(r.x + r.w - 32.0, r.y + 8.0, 24.0, 24.0);
        icon(canvas, "X", close.x + 6.0, close.y + 6.0, 12.0, island_ink::dim());
        hits.push((close, IslandAction::DismissNotice(notice.id)));
        hits.push((r, IslandAction::OpenNotice(notice.id)));
    }
    let more = island.notices.len().saturating_sub(shown_count);
    if more > 0 {
        let s = style(11.0, 500.0, false, island_ink::dim());
        let label = trf("+{} más", &[&more]);
        let w = text.measure(&label, s);
        text.draw(canvas, x0 + inner - lw - 10.0 - w, body + 12.0, &label, s);
    }
}

/// Tarjeta compacta de una notificación entrante. `grow` (0–1) es cuánto se
/// ha desplegado la isla: el contenido sube y aparece con ella.
fn draw_island_notice(canvas: &mut Canvas, notice: &crate::island::Notice, rect: Rect, grow: f32, text: &mut dyn TextPainter) {
    let lift = (1.0 - grow) * 10.0;
    let cy = rect.y + rect.h * 0.5 + lift;
    let left = rect.x + 14.0;
    let right = rect.x + rect.w - 18.0;
    let bubble = 18.0;
    if let Some(id) = &notice.icon {
        // Icono propio de la app (Brave…), que crece con la tarjeta.
        let side = (bubble * 2.0 * (0.7 + 0.3 * grow)).round();
        let c = left + bubble;
        draw_app_icon(canvas, Rect::new(c - side * 0.5, cy - side * 0.5, side, side), id, &notice.app, text);
    } else {
        canvas.fill_circle(left + bubble, cy, bubble, Color::hex(0x5b5fd6));
        canvas.fill_circle(left + bubble, cy - 2.0, bubble - 3.0, Color::hex(0x7479f0).with_alpha(0.5));
        icon(canvas, "Bell", left + bubble - 8.5, cy - 8.5, 17.0, Color::WHITE);
    }
    let from = left + bubble * 2.0 + 12.0;
    let meta = style(11.0, 500.0, false, island_ink::dim());
    let app = if notice.app.is_empty() { String::from("ahora") } else { format!("{} · ahora", notice.app) };
    let app = fit(&app, 120.0, meta, text);
    let mw = text.measure(&app, meta);
    text.draw(canvas, right - mw, cy - 6.0, &app, meta);
    let title = style(13.5, 650.0, false, island_ink::text());
    let shown = fit(&notice.title, right - mw - 10.0 - from, title, text);
    let one_line = notice.body.is_empty();
    text.draw(canvas, from, if one_line { cy + 5.0 } else { cy - 4.0 }, &shown, title);
    if !one_line {
        let s = style(12.0, 450.0, false, island_ink::muted());
        let shown = fit(&notice.body, right - from, s, text);
        text.draw(canvas, from, cy + 13.0, &shown, s);
    }
}

/// Ahora: sesión MPRIS elegida y controles que el reproductor anuncia.
fn draw_island_now(canvas: &mut Canvas, island: &DynamicIslandState, x0: f32, inner: f32, body: f32, text: &mut dyn TextPainter, hits: &mut Vec<IslandHit>) {
    let art = Rect::new(x0, body, 108.0, 108.0);
    canvas.fill_rounded_with(art, 16.0, |t| {
        crate::paint::gradient_at(&[(0.0, Color::hex(0x3d4190)), (1.0, Color::hex(0x1a1d45))], t)
    });
    icon(canvas, "Music2", art.x + 37.0, art.y + 37.0, 34.0, Color::WHITE.with_alpha(0.75));
    let col = x0 + 108.0 + 14.0;
    let w = inner - 108.0 - 14.0;
    let title = style(14.0, 600.0, false, island_ink::text());
    let player = island.player.as_ref();
    let shown = fit(player.map_or(tr("Nada en reproducción"), |p| p.title.as_str()), w, title, text);
    text.draw(canvas, col, body + 15.0, &shown, title);
    let sub = style(11.5, 450.0, false, island_ink::muted());
    let subtitle = player.map(|p| if p.artist.is_empty() { p.app.clone() } else { format!("{} · {}", p.artist, p.app) });
    let shown = fit(subtitle.as_deref().unwrap_or(tr("Ninguna sesión multimedia activa")), w, sub, text);
    text.draw(canvas, col, body + 32.0, &shown, sub);
    let position = player.map_or(0, |p| p.position / 1_000_000);
    let length = player.map_or(0, |p| p.length / 1_000_000);
    canvas.fill_rounded(Rect::new(col, body + 45., w, 4.), 2., Color::WHITE.with_alpha(0.16));
    if length > 0 {
        canvas.fill_rounded(Rect::new(col, body + 45., w * (position as f32 / length as f32).clamp(0., 1.), 4.), 2., island_ink::accent());
    }
    let times = style(10.5, 500., false, island_ink::dim());
    let elapsed = crate::island::mmss(position.min(u32::MAX as i64) as u32);
    let duration = if length > 0 { crate::island::mmss(length.min(u32::MAX as i64) as u32) } else { "—".into() };
    text.draw(canvas, col, body + 64., &elapsed, times);
    let tw = text.measure(&duration, times);
    text.draw(canvas, col + w - tw, body + 64., &duration, times);
    let cx = col + w * 0.5;
    for (x, glyph, command, enabled) in [
        (cx - 48., "SkipBack", crate::media::Command::Previous, player.is_some_and(|p| p.can_previous)),
        (cx, if player.is_some_and(|p| p.playing) { "Pause" } else { "Play" }, crate::media::Command::PlayPause, player.is_some_and(|p| if p.playing { p.can_pause } else { p.can_play })),
        (cx + 48., "SkipForward", crate::media::Command::Next, player.is_some_and(|p| p.can_next)),
    ] {
        let r = Rect::new(x - 18., body + 72., 36., 36.);
        canvas.fill_rounded(r, 18., Color::WHITE.with_alpha(if enabled { 0.16 } else { 0.04 }));
        icon(canvas, glyph, x - 8., body + 82., 16., Color::WHITE.with_alpha(if enabled { 1. } else { 0.25 }));
        if enabled { hits.push((r, IslandAction::Media(command))); }
    }
    if island.players.len() > 1 {
        let label = format!("{} reproductores · Cambiar", island.players.len());
        text.draw(canvas, x0, body + 142., &label, sub);
        hits.push((Rect::new(x0, body + 118., inner, 28.), IslandAction::MediaSelect));
        return;
    }

    let row = Rect::new(x0, body + 118.0, inner, 28.0);
    canvas.fill_rounded(row, 8.0, island_ink::card());
    icon(canvas, "CalendarDays", row.x + 10.0, row.y + 7.5, 13.0, island_ink::accent());
    let s = style(12.0, 500.0, false, island_ink::text());
    text.draw(canvas, row.x + 31.0, row.y + 18.0, tr("Sin más eventos hoy"), s);
}

fn draw_island_timer(
    canvas: &mut Canvas,
    island: &DynamicIslandState,
    x0: f32,
    inner: f32,
    body: f32,
    text: &mut dyn TextPainter,
    hits: &mut Vec<IslandHit>,
) {
    let timer = &island.timer;
    let color = if timer.done { island_ink::ok() } else { island_ink::accent() };
    let (cx, cy) = (x0 + 56.0, body + 73.0);
    draw_ring(canvas, cx, cy, 112.0, 6.0, timer.fraction(), color);
    let big = style(24.0, 700.0, true, island_ink::text());
    let label = if timer.done { String::from(tr("¡Listo!")) } else { crate::island::mmss(timer.left_whole()) };
    let w = text.measure(&label, big);
    text.draw(canvas, cx - w * 0.5, cy + 8.5, &label, big);

    let col = x0 + 112.0 + 20.0;
    let width = inner - 112.0 - 20.0;
    let controls = timer.total_secs > 0;
    let height = 28.0 + 12.0 + if controls { 30.0 } else { 17.0 };
    let mut y = body + (146.0 - height) * 0.5;
    let mut x = col;
    for (secs, name) in crate::island::TIMER_PRESETS {
        let s = style(11.5, 600.0, false, island_ink::text());
        let w = text.measure(name, s) + 20.0;
        if x + w > col + width {
            break;
        }
        let r = Rect::new(x, y, w, 28.0);
        let fill = if timer.total_secs == secs {
            Color::hex(0xb8bcff).with_alpha(0.28)
        } else {
            Color::WHITE.with_alpha(0.09)
        };
        canvas.fill_rounded(r, 14.0, fill);
        text.draw(canvas, x + 10.0, y + 18.0, name, s);
        hits.push((r, IslandAction::TimerPreset(secs)));
        x += w + 6.0;
    }
    y += 28.0 + 12.0;
    if !controls {
        let s = style(11.5, 450.0, false, island_ink::dim());
        let shown = fit(tr("Elige una duración para empezar."), width, s, text);
        text.draw(canvas, col, y + 12.0, &shown, s);
        return;
    }
    let mut x = col;
    let mut button = |canvas: &mut Canvas, glyph: Option<&str>, label: &str, action: IslandAction, x: &mut f32| {
        let s = style(12.0, 600.0, false, island_ink::text());
        let w = 24.0 + text.measure(label, s) + if glyph.is_some() { 19.0 } else { 0.0 };
        let r = Rect::new(*x, y, w, 30.0);
        canvas.fill_rounded(r, 10.0, Color::WHITE.with_alpha(0.1));
        let mut tx = *x + 12.0;
        if let Some(glyph) = glyph {
            icon(canvas, glyph, tx, y + 8.5, 13.0, island_ink::text());
            tx += 19.0;
        }
        text.draw(canvas, tx, y + 19.5, label, s);
        hits.push((r, action));
        *x += w + 8.0;
    };
    if timer.running {
        button(canvas, Some("Pause"), tr("Pausar"), IslandAction::TimerPause, &mut x);
    } else if timer.left_secs > 0.0 {
        button(canvas, Some("Play"), tr("Reanudar"), IslandAction::TimerResume, &mut x);
    }
    button(canvas, None, tr("Reiniciar"), IslandAction::TimerReset, &mut x);
}

fn draw_island_tray(
    canvas: &mut Canvas,
    island: &DynamicIslandState,
    x0: f32,
    inner: f32,
    body: f32,
    text: &mut dyn TextPainter,
    hits: &mut Vec<IslandHit>,
) {
    let caption = style(11.5, 500.0, false, island_ink::dim());
    text.draw(canvas, x0, body + 12.0, tr("Archivos recientes"), caption);
    if island.recent.is_empty() {
        let s = style(12.0, 450.0, false, island_ink::dim());
        text.draw(canvas, x0, body + 40.0, tr("No hay archivos todavía."), s);
        return;
    }
    let w = (inner - 16.0) / 3.0;
    for (index, file) in island.recent.iter().take(crate::recent::LIMIT).enumerate() {
        let (col, row) = ((index % 3) as f32, (index / 3) as f32);
        let r = Rect::new(x0 + col * (w + 8.0), body + 20.0 + row * 66.0, w, 60.0);
        canvas.fill_rounded(r, 12.0, island_ink::card());
        icon(canvas, crate::recent::icon_for(&file.name), r.x + (w - 18.0) * 0.5, r.y + 10.0, 18.0, island_ink::accent());
        let s = style(11.5, 500.0, false, island_ink::text());
        let name = fit(&file.name, w - 12.0, s, text);
        let nw = text.measure(&name, s);
        text.draw(canvas, r.x + (w - nw) * 0.5, r.y + 47.0, &name, s);
        hits.push((r, IslandAction::OpenFile(index)));
    }
}

/// Isla dinámica: píldora oscura con vidrio; contenido compacto o abierto con
/// fundido y recorte a su forma mientras se anima. Devuelve el rectángulo y
/// las zonas pulsables (solo con la vista abierta).
pub fn draw_island(
    canvas: &mut Canvas,
    island: &DynamicIslandState,
    _theme: &ThemeTokens,
    output_w: f32,
    origin_x: f32,
    clock: (&str, &str),
    text: &mut dyn TextPainter,
) -> (Rect, Vec<IslandHit>) {
    let r = island.rect(output_w);
    let rect = Rect::new(r.x - origin_x, r.y, r.w, r.h);
    let radius = island.radius.value;
    canvas.drop_shadow(
        rect,
        radius,
        Shadow {
            offset_x: 0.0,
            offset_y: 16.0,
            blur: 40.0,
            spread: -14.0,
            color: Color::new(0.0, 0.0, 0.0, 0.6),
        },
    );
    canvas.fill_rounded(rect, radius, Color::new(10.0 / 255.0, 12.0 / 255.0, 32.0 / 255.0, 0.88));
    canvas.stroke_rounded(rect, radius, 1.0, Color::WHITE.with_alpha(0.14));

    let mut hits = Vec::new();
    // Tarjeta de notificación: crece desde la burbuja y se recoge en ella.
    let grow = if island.is_open() {
        0.0
    } else {
        ((rect.h - ISLAND_CLOSED_HEIGHT) / (NOTICE_HEIGHT - ISLAND_CLOSED_HEIGHT)).clamp(0.0, 1.0)
    };
    let open = if island.is_open() || rect.h > NOTICE_HEIGHT + 1.0 { island.openness() } else { 0.0 };
    let notice = island.banner().or_else(|| island.notices.first()).filter(|_| grow > 0.0);
    if let Some(notice) = notice {
        let mut layer = Canvas::new(canvas.width, canvas.height);
        draw_island_notice(&mut layer, notice, rect, grow, text);
        layer.mask_rounded(rect, radius, grow * grow);
        canvas.draw_canvas(&layer, 0, 0);
    }
    let compact = (1.0 - open * 4.0).clamp(0.0, 1.0) * if notice.is_some() { (1.0 - grow * 2.0).max(0.0) } else { 1.0 };
    if compact > 0.0 {
        // Al cambiar de modo, lo nuevo sube desde abajo y aparece.
        let m = island.mode_change.value.clamp(0.0, 1.0);
        let lifted = Rect::new(rect.x, rect.y + ((1.0 - m) * 8.0).round(), rect.w, rect.h);
        let mut layer = Canvas::new(canvas.width, canvas.height);
        draw_island_compact(&mut layer, island, lifted, clock, text);
        layer.mask_rounded(rect, radius, compact * (0.25 + 0.75 * m));
        canvas.draw_canvas(&layer, 0, 0);
    }
    let full = ((open - 0.45) / 0.55).clamp(0.0, 1.0);
    if full > 0.0 && island.is_open() {
        // Al abrir, el contenido sube unos píxeles mientras aparece.
        let rise = ((1.0 - full) * 10.0).round();
        let shifted = Rect::new(rect.x, rect.y + rise, rect.w, rect.h);
        let mut layer = Canvas::new(canvas.width, canvas.height);
        draw_island_open(&mut layer, island, shifted, clock, text, &mut hits);
        layer.mask_rounded(rect, radius, full);
        canvas.draw_canvas(&layer, 0, 0);
    }
    if full < 0.6 {
        hits.clear();
    }
    (rect, hits)
}

/// Composición completa en CPU (fondo + dock + isla) para capturas de referencia.
pub fn render_desktop(
    shell: &crate::scene::DesktopShell,
    clock: (&str, &str),
    text: &mut dyn TextPainter,
) -> Canvas {
    let (w, h) = (shell.output_width, shell.output_height);
    let mut canvas = Canvas::new(w as usize, h as usize);
    draw_wallpaper(&mut canvas, &LAGO_ALPINO);
    let bar = draw_dock(&mut canvas, &shell.dock, &shell.theme, (w, h), 0.0, text);
    if shell.dock.mode == DockMode::FullBar {
        // Barra completa: sin islas arriba salvo la central con un aviso.
        let stamp = format!("{} {}", clock.1, clock.0);
        draw_bar_ends(&mut canvas, &shell.theme, bar, &stamp, shell.island.unread, (shell.spaces.spaces.len(), shell.spaces.spaces.iter().position(|s| s.id == shell.spaces.active_space_id).unwrap_or(0)), &[], text);
        if shell.island.flashing() || shell.island.is_open() || shell.island.shown_player().is_some() {
            draw_island(&mut canvas, &shell.island, &shell.theme, w, 0.0, clock, text);
        }
        return canvas;
    }
    let model = crate::topbar::TopbarModel {
        app: "Cairn",
        title: "",
        space_count: 1,
        active_space: 0,
        panel_open: false,
        sensors: &[],
        low_battery: false,
        update_available: false,
        battery: None,
    };
    let mut topbar = crate::topbar::TopbarState::new();
    topbar.sync(&model, w, shell.island.rect(w).w, text, true);
    topbar.tick(1.0, true);
    crate::topbar::draw(&mut canvas, &topbar, &model, w, shell.theme.accent.into(), text);
    draw_island(
        &mut canvas,
        &shell.island,
        &shell.theme,
        w,
        0.0,
        clock,
        text,
    );
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Notas y Calculadora llevan objeto propio, como el resto del dock.
    /// Con `CAIRN_ICON_DUMP=<ruta.ppm>` guarda la tira para revisarla.
    #[test]
    fn apps_del_sistema_dibujan_su_objeto() {
        let ids = ["archivos", "terminal", "notas", "calculadora", "juegos", "monitor", "tienda", "ajustes"];
        let mut strip = Canvas::new(96 * ids.len(), 96);
        for (i, id) in ids.iter().enumerate() {
            let rect = Rect::new(i as f32 * 96.0 + 8.0, 8.0, 80.0, 80.0);
            assert!(draw_system_object(&mut strip, rect, id), "{id}");
        }
        if let Ok(path) = std::env::var("CAIRN_ICON_DUMP") {
            std::fs::write(path, strip.to_ppm()).unwrap();
        }
    }

    #[test]
    fn long_notice_fitting_uses_logarithmic_measurements() {
        struct CountText { calls: usize }
        impl TextPainter for CountText {
            fn draw(&mut self, _: &mut Canvas, _: f32, _: f32, text: &str, style: TextStyle) -> f32 {
                self.measure(text, style)
            }
            fn measure(&mut self, text: &str, _: TextStyle) -> f32 {
                self.calls += 1;
                text.chars().count() as f32
            }
        }
        let mut painter = CountText { calls: 0 };
        let style = style(12.0, 500.0, false, Color::WHITE);
        let message = "á🔔".repeat(5000);
        let fitted = fit(&message, 40.0, style, &mut painter);
        assert_eq!(fitted.chars().count(), 40);
        assert!(fitted.ends_with('…'));
        assert!(painter.calls <= 16, "{} measurements", painter.calls);
        println!("10 000 caracteres: {} mediciones (antes: 9 962 con este medidor)", painter.calls);
        assert_eq!(fit("corto", 40.0, style, &mut painter), "corto");
        assert_eq!(fit("largo", 0.0, style, &mut painter), "…");
    }

    #[test]
    fn ridges_match_the_prototype_generator() {
        let r = ridge(11, HORIZON, 300.0, 9);
        assert_eq!(r.len(), 9 + 3);
        assert_eq!(r[0], (0.0, HORIZON));
        assert_eq!(r[1].0, 0.0);
        assert_eq!(*r.last().unwrap(), (VIEW_W, HORIZON));
        assert!(r.iter().all(|p| p.1 <= HORIZON && p.1 >= HORIZON - 300.0));
    }

    #[test]
    fn desktop_render_places_dock_and_island_over_wallpaper() {
        let shell = crate::scene::DesktopShell::new(1920.0, 1080.0, true);
        let canvas = render_desktop(&shell, ("15:00", "dom, 13 de dic"), &mut NoText);
        let px = |x: usize, y: usize| canvas.data[y * canvas.width + x];
        // El fondo es opaco en toda la salida.
        assert!(canvas.data.iter().all(|p| p[3] > 0.999));
        // La isla (oscura) está centrada arriba; el cielo alrededor es más claro.
        // Se mira junto a su borde superior, lejos del punto y del texto.
        assert!(px(880, 12)[2] < px(700, 12)[2]);
        // El dock está abajo y centrado: el centro difiere del fondo de la esquina.
        let dock = shell.dock.container_rect(1920.0, 1080.0);
        let center = px(
            (dock.x + dock.w / 2.0) as usize,
            (dock.y + dock.h / 2.0) as usize,
        );
        assert_ne!(center, px(40, 1040));
    }

}
