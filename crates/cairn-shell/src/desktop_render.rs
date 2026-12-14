//! Dibujo de las superficies del escritorio a partir del modelo del shell.
//!
//! Reproduce el prototipo de referencia (`App.jsx` y `styles.css`): fondo
//! procedural «Lago alpino», dock con mosaicos `.app-icon` e isla dinámica.

use cairn_theme::colors::ThemeTokens;
use cairn_theme::surfaces::RADII;

use crate::dock::{DockMode, DockState};
use crate::island::DynamicIslandState;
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
}

pub const LAGO_ALPINO: Wallpaper = Wallpaper {
    sky: [0x1f2a78, 0x5b5bd6, 0xb49cf0, 0xf4cfe6],
    peaks: [0xa99be8, 0x6a62c4, 0x2c2a72],
    lake: [0x8f8de6, 0x1b1d55],
    sun: 0xfff3e6,
    sun_at: (1090.0, 330.0),
};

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
        "monitor" => 0xe5565f,
        "ajustes" => 0x9a7df0,
        _ => 0x8a8fb8,
    })
}

/// Mosaico `.app-icon`: degradado 165°, brillo superior y glifo lucide.
pub fn draw_app_icon(
    canvas: &mut Canvas,
    rect: Rect,
    id: &str,
    label: &str,
    text: &mut dyn TextPainter,
) {
    let hue = app_hue(id);
    let radius = rect.w * 0.23;
    canvas.drop_shadow(
        rect,
        radius,
        Shadow {
            offset_x: 0.0,
            offset_y: 6.0,
            blur: 14.0,
            spread: -6.0,
            color: hue.mix(Color::BLACK, 0.7),
        },
    );
    let top = hue.mix(Color::WHITE, 0.62);
    let bottom = hue.mix(Color::BLACK, 0.78);
    canvas.fill_rounded_with(rect, radius, |t| {
        crate::paint::gradient_at(&[(0.0, top), (0.55, hue), (1.0, bottom)], t)
    });
    canvas.fill_rounded_with(rect, radius, |t| {
        Color::WHITE.with_alpha(0.35 * (1.0 - (t / 0.48)).clamp(0.0, 1.0))
    });
    canvas.inset_highlight(rect, radius, Color::WHITE.with_alpha(0.55));
    // `.app-glyph`: lucide a 52 % con trazo 2 y `drop-shadow(0 1px 1px rgba(0,0,0,.25))`.
    let side = rect.w * 0.52;
    let glyph = Rect::new(rect.x + (rect.w - side) * 0.5, rect.y + (rect.h - side) * 0.5, side, side);
    let name = crate::icon::app_icon_name(id);
    let shadow = Rect::new(glyph.x, glyph.y + 1.0, glyph.w, glyph.h);
    crate::icon::draw(canvas, name, shadow, 2.0, Color::BLACK.with_alpha(0.25));
    if !crate::icon::draw(canvas, name, glyph, 2.0, Color::WHITE) {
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
    let radius = if dock.mode == DockMode::FullBar {
        0.0
    } else {
        RADII.popover_px
    };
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

    let padding = 12.0;
    let gap = 10.0;
    let vertical = dock.mode == DockMode::Lateral;
    let mut cursor = if vertical {
        rect.y + padding
    } else {
        rect.x + padding
    };
    for item in &dock.items {
        let size = item.size.value;
        // Los iconos crecen hacia fuera del dock, alineados al borde inferior/izquierdo.
        let icon = if vertical {
            Rect::new(rect.x + padding, cursor, size, size)
        } else {
            Rect::new(cursor, rect.y + rect.h - padding - size, size, size)
        };
        draw_app_icon(canvas, icon, &item.id, &item.label, text);
        if item.running {
            let dot = Color::from(theme.accent_text);
            if vertical {
                canvas.fill_rounded(
                    Rect::new(icon.x - 7.0, icon.y + size * 0.5 - 5.0, 3.0, 10.0),
                    1.5,
                    dot,
                );
            } else if item.minimized {
                canvas.fill_rounded(Rect::new(icon.x + size * 0.5 - 5.0, icon.y + size + 5.0, 10.0, 3.0), 1.5, dot);
            } else {
                canvas.fill_circle(icon.x + size * 0.5, icon.y + size + 7.0, 2.0, dot);
            }
        }
        cursor += size + gap;
    }
    rect
}

/// Isla dinámica: píldora oscura con hora y fecha (cerrada) o tarjeta (abierta).
pub fn draw_island(
    canvas: &mut Canvas,
    island: &DynamicIslandState,
    theme: &ThemeTokens,
    output_w: f32,
    origin_x: f32,
    clock: (&str, &str),
    text: &mut dyn TextPainter,
) -> Rect {
    let r = island.rect(output_w);
    let rect = Rect::new(r.x - origin_x, r.y, r.w, r.h);
    let radius = island.radius.value;
    canvas.drop_shadow(
        rect,
        radius,
        Shadow {
            offset_x: 0.0,
            offset_y: 10.0,
            blur: 30.0,
            spread: -10.0,
            color: Color::new(0.02, 0.02, 0.08, 0.55),
        },
    );
    canvas.fill_rounded(
        rect,
        radius,
        Color::new(10.0 / 255.0, 12.0 / 255.0, 32.0 / 255.0, 0.88),
    );
    canvas.stroke_rounded(rect, radius, 1.0, Color::WHITE.with_alpha(0.14));

    let time_style = TextStyle {
        size_px: 14.0,
        weight: 700.0,
        display: false,
        color: theme.text.into(),
    };
    let date_style = TextStyle {
        size_px: 12.5,
        weight: 450.0,
        display: false,
        color: theme.muted.into(),
    };
    let separator = " · ";
    let total = text.measure(clock.0, time_style)
        + text.measure(separator, date_style)
        + text.measure(clock.1, date_style);
    let baseline = rect.y + 17.0 + 5.0;
    let mut x = rect.x + (rect.w - total) * 0.5;
    if island.is_open() {
        x = rect.x + 22.0;
    }
    x += text.draw(canvas, x, baseline, clock.0, time_style);
    x += text.draw(canvas, x, baseline, separator, date_style);
    text.draw(canvas, x, baseline, clock.1, date_style);

    if island.is_open() && rect.h > 120.0 {
        let title = TextStyle {
            size_px: 44.0,
            weight: 700.0,
            display: true,
            color: theme.text.into(),
        };
        text.draw(canvas, rect.x + 22.0, rect.y + 104.0, clock.0, title);
        let body = TextStyle {
            size_px: 13.0,
            weight: 450.0,
            display: false,
            color: theme.muted.into(),
        };
        text.draw(
            canvas,
            rect.x + 24.0,
            rect.y + 134.0,
            "Sin actividad en curso",
            body,
        );
    }
    rect
}

/// Hora y fecha abreviada en español (`15:00`, `dom, 13 de dic`).
pub fn clock_strings(
    hour: u32,
    minute: u32,
    weekday: u32,
    day: u32,
    month: u32,
) -> (String, String) {
    const DAYS: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];
    const MONTHS: [&str; 12] = [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
    ];
    (
        format!("{hour:02}:{minute:02}"),
        format!(
            "{}, {day} de {}",
            DAYS[weekday as usize % 7],
            MONTHS[(month as usize).saturating_sub(1) % 12]
        ),
    )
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
    draw_dock(&mut canvas, &shell.dock, &shell.theme, (w, h), 0.0, text);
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
        assert!(px(960, 24)[2] < px(700, 24)[2]);
        // El dock está abajo y centrado: el centro difiere del fondo de la esquina.
        let dock = shell.dock.container_rect(1920.0, 1080.0);
        let center = px(
            (dock.x + dock.w / 2.0) as usize,
            (dock.y + dock.h / 2.0) as usize,
        );
        assert_ne!(center, px(40, 1040));
    }

    #[test]
    fn clock_uses_spanish_abbreviations() {
        assert_eq!(
            clock_strings(15, 0, 0, 13, 12),
            ("15:00".into(), "dom, 13 de dic".into())
        );
    }
}
