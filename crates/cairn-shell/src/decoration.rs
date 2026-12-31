//! Decoración de ventana del escritorio Cairn (`.glass.window` del prototipo):
//! barra de título de 44 px con semáforo cerrar/minimizar/maximizar y título
//! centrado, vidrio con borde y brillo, radio 26 px y la sombra doble de
//! ventana. La dibuja el compositor alrededor de cada ventana de cliente.
//!
//! El lienzo cubre la ventana más un margen para la sombra. El contenido del
//! cliente queda en `(MARGIN.left, MARGIN.top + TITLEBAR_H)`.

use cairn_theme::colors::ThemeTokens;
use cairn_theme::surfaces::{RADII, SHADOWS, ShadowSpec};

use crate::desktop_render::{TextPainter, TextStyle};
use crate::paint::{Canvas, Color, Rect, Shadow};

/// Alto de la cabecera (`h-11`).
pub const TITLEBAR_H: i32 = 34;
pub const TERMINAL_TABBAR_H: i32 = 30;

pub fn header_height(terminal: bool) -> i32 {
    TITLEBAR_H + if terminal { TERMINAL_TABBAR_H } else { 0 }
}
/// Radio de ventana maximizada (`borderRadius: 12`).
pub const MAXIMIZED_RADIUS: f32 = 12.0;

/// Margen del lienzo alrededor de la ventana para la sombra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margin {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Cubre `0 44px 90px -34px` (abajo 100 px, lados 56 px, arriba 12 px).
pub const MARGIN: Margin = Margin {
    left: 60,
    top: 16,
    right: 60,
    bottom: 104,
};

/// Semáforo (`.tl`): diámetro, separación (`gap-2`) y margen izquierdo (`px-3.5`).
const LIGHT: f32 = 12.0;
const LIGHT_GAP: f32 = 8.0;
const PAD_X: f32 = 12.0;
const LIGHTS: [(Button, u32, &str); 3] = [
    (Button::Close, 0xff5f57, "X"),
    (Button::Minimize, 0xfebc2e, "Minus"),
    (Button::Maximize, 0x28c840, "Plus"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Close,
    Minimize,
    Maximize,
}

/// Zona de la decoración bajo el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Button(Button),
    /// Cabecera: arrastrar mueve; doble clic maximiza.
    Title,
    /// Pestaña `i` de un grupo de ventanas: un clic la muestra.
    Tab(usize),
    /// La × de la pestaña `i`: cierra esa ventana.
    TabClose(usize),
}

/// Relleno del marco, visible donde la app no pinta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    /// Apps de CairnOS: vidrio entero.
    Glass,
    /// Apps de terceros: vidrio solo en la cabecera.
    SolidBody,
    /// Emergentes de terceros: nada se transparenta.
    Solid,
}

/// Estado visual que determina el contenido de la decoración.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameStyle {
    pub title: String,
    pub active: bool,
    /// El puntero está sobre el semáforo: se muestran los glifos.
    pub lights_hover: bool,
    /// Barra propia de la Terminal, debajo del título.
    pub terminal_tabs: bool,
    /// La app dibuja su propia cabecera con botones: del marco quedan borde y sombra.
    pub bare: bool,
    pub maximized: bool,
    pub fill: Fill,
    /// Títulos de las pestañas si la ventana va agrupada con otras (vacío si
    /// no) y cuál se ve.
    pub tabs: Vec<String>,
    pub tab: usize,
}

impl FrameStyle {
    /// Alto de la cabecera que pone el escritorio.
    pub fn header(&self) -> i32 {
        if self.bare { 0 } else { header_height(self.terminal_tabs) }
    }
}

/// Tamaño del lienzo para un contenido de `w`x`h` píxeles.
pub fn canvas_size(content_w: i32, content_h: i32) -> (i32, i32) {
    (
        content_w + MARGIN.left + MARGIN.right,
        content_h + TITLEBAR_H + MARGIN.top + MARGIN.bottom,
    )
}

/// Zona de la decoración en `(x, y)`, relativo a la esquina superior izquierda
/// de la ventana (la cabecera empieza en `y = 0`; el contenido en `TITLEBAR_H`).
pub fn hit_test(x: f32, y: f32, width: f32) -> Option<Hit> {
    hit_test_tabs(x, y, width, 0)
}

/// Como [`hit_test`], con `tabs` pestañas en la cabecera.
pub fn hit_test_tabs(x: f32, y: f32, width: f32, tabs: usize) -> Option<Hit> {
    if !(0.0..width).contains(&x) || !(0.0..TITLEBAR_H as f32).contains(&y) {
        return None;
    }
    let cy = TITLEBAR_H as f32 * 0.5;
    for (index, (button, _, _)) in LIGHTS.iter().enumerate() {
        let cx = light_center_x(index);
        // Objetivo algo mayor que el círculo para que sea fácil de acertar.
        if (x - cx).hypot(y - cy) <= LIGHT * 0.5 + 2.0 {
            return Some(Hit::Button(*button));
        }
    }
    if tabs > 1 {
        for (i, tab) in tab_rects(width, tabs).into_iter().enumerate() {
            if (tab.x..tab.x + tab.w).contains(&x) && (tab.y..tab.y + tab.h).contains(&y) {
                let close = tab_close_rect(tab);
                let on_close = (close.x - 3.0..close.x + close.w + 3.0).contains(&x);
                return Some(if on_close { Hit::TabClose(i) } else { Hit::Tab(i) });
            }
        }
    }
    Some(Hit::Title)
}

/// La Terminal conserva su cabecera y añade una fila independiente de pestañas.
pub fn hit_test_terminal(x: f32, y: f32, width: f32, tabs: usize) -> Option<Hit> {
    if y < TITLEBAR_H as f32 { return hit_test(x, y, width); }
    if !(0.0..width).contains(&x) || !(TITLEBAR_H as f32..header_height(true) as f32).contains(&y) { return None; }
    for (i, tab) in terminal_tab_rects(width, tabs).into_iter().enumerate() {
        if tab.contains(x, y) {
            return Some(if tab_close_rect(tab).contains(x, y) { Hit::TabClose(i) } else { Hit::Tab(i) });
        }
    }
    Some(Hit::Title)
}

pub fn terminal_tab_rects(width: f32, tabs: usize) -> Vec<Rect> {
    let available = (width - 16.0).max(0.0);
    let w = available / tabs.max(1) as f32;
    (0..tabs).map(|i| Rect::new(8.0 + i as f32 * w, TITLEBAR_H as f32 + 2.0, w, TERMINAL_TABBAR_H as f32 - 2.0)).collect()
}

/// Pestañas de la cabecera: reparten el hueco tras el semáforo, hasta 220 px cada una.
pub fn tab_rects(width: f32, tabs: usize) -> Vec<Rect> {
    let left = light_center_x(LIGHTS.len() - 1) + LIGHT * 0.5 + 14.0;
    let right = width - PAD_X;
    let gap = 4.0;
    let n = tabs.max(1) as f32;
    let w = ((right - left - gap * (n - 1.0)) / n).clamp(40.0, 220.0);
    let total = w * n + gap * (n - 1.0);
    let start = left + ((right - left - total) * 0.5).max(0.0);
    (0..tabs).map(|i| Rect::new(start + i as f32 * (w + gap), 5.0, w, TITLEBAR_H as f32 - 10.0)).collect()
}

/// La × dentro de una pestaña, a su derecha.
fn tab_close_rect(tab: Rect) -> Rect {
    Rect::new(tab.x + tab.w - 22.0, tab.y + (tab.h - 16.0) * 0.5, 16.0, 16.0)
}

/// Si `(x, y)` (mismo sistema que `hit_test`) cae sobre el grupo del semáforo.
pub fn over_lights(x: f32, y: f32) -> bool {
    let right = light_center_x(LIGHTS.len() - 1) + LIGHT * 0.5 + 2.0;
    (PAD_X - 2.0..right).contains(&x) && (8.0..TITLEBAR_H as f32 - 8.0).contains(&y)
}

fn light_center_x(index: usize) -> f32 {
    PAD_X + LIGHT * 0.5 + index as f32 * (LIGHT + LIGHT_GAP)
}

fn shadow(spec: ShadowSpec) -> Shadow {
    Shadow {
        offset_x: spec.offset_x,
        offset_y: spec.offset_y,
        blur: spec.blur,
        spread: spec.spread,
        color: spec.color.into(),
    }
}

/// Dibuja la decoración completa para un contenido de `w`x`h`.
pub fn draw_frame(content_w: i32, content_h: i32, style: &FrameStyle, theme: &ThemeTokens, text: &mut dyn TextPainter) -> Canvas {
    let mut canvas = draw_frame_base(content_w, content_h, style, theme, text);
    if !style.bare {
        let header = draw_header(content_w, style, theme, text);
        canvas.draw_canvas(&header, MARGIN.left, MARGIN.top);
    }
    canvas
}

pub fn draw_frame_base(
    content_w: i32,
    content_h: i32,
    style: &FrameStyle,
    theme: &ThemeTokens,
    _text: &mut dyn TextPainter,
) -> Canvas {
    let extra = style.header() - TITLEBAR_H;
    let (cw, ch) = canvas_size(content_w, content_h + extra);
    let mut canvas = Canvas::new(cw.max(1) as usize, ch.max(1) as usize);
    let window = Rect::new(
        MARGIN.left as f32,
        MARGIN.top as f32,
        content_w as f32,
        (content_h + style.header()) as f32,
    );
    let radius = if style.maximized {
        MAXIMIZED_RADIUS
    } else {
        RADII.window_px
    };

    // Sombra exterior: como en CSS, no se pinta bajo la propia ventana.
    canvas.drop_shadow(window, radius, shadow(SHADOWS.window_primary));
    canvas.drop_shadow(window, radius, shadow(SHADOWS.window_secondary));
    canvas.clear_rounded(window, radius);

    // Lo que la app no pinta se ve sólido si ella no está hecha para el vidrio.
    let solid = opaque(theme);
    match style.fill {
        Fill::Glass => canvas.fill_rounded(window, radius, theme.surface.into()),
        Fill::Solid => canvas.fill_rounded(window, radius, solid),
        Fill::SolidBody => {
            let header = style.header() as f32 / window.h;
            let (glass, dark): (Color, Color) = (theme.surface.into(), solid);
            canvas.fill_rounded_with(window, radius, |t| if t < header { glass } else { dark });
        }
    }
    // `.glass`: superficie translúcida; el compositor pone debajo el fondo
    // desenfocado (`glass_shape`), como `backdrop-filter` en el prototipo.
    canvas.stroke_rounded(window, radius, 1.0, theme.edge.into());
    canvas.inset_highlight(window, radius, theme.hi.into());

    // Línea fina bajo la cabecera (`border-b hairline`).
    if !style.bare {
        let line = Rect::new(window.x + 1.0, window.y + TITLEBAR_H as f32 - 1.0, window.w - 2.0, 1.0);
        canvas.fill_rect_vgradient(line, &[(0.0, theme.line.into()), (1.0, theme.line.into())]);
    }

    canvas
}

/// Solo controles y título: no depende de la altura del contenido ni redibuja sombras.
pub fn draw_header(content_w: i32, style: &FrameStyle, theme: &ThemeTokens, text: &mut dyn TextPainter) -> Canvas {
    let mut canvas = Canvas::new(content_w.max(1) as usize, header_height(style.terminal_tabs) as usize);
    // Semáforo.
    let cy = TITLEBAR_H as f32 * 0.5;
    for (index, (_, hex, glyph)) in LIGHTS.iter().enumerate() {
        let cx = light_center_x(index);
        let color = if style.active {
            Color::hex(*hex)
        } else {
            Color::WHITE.with_alpha(0.22)
        };
        canvas.fill_circle(cx, cy, LIGHT * 0.5, color);
        // `box-shadow: inset 0 0 0 .5px rgba(0,0,0,.22)`.
        let ring = Rect::new(cx - LIGHT * 0.5, cy - LIGHT * 0.5, LIGHT, LIGHT);
        canvas.stroke_rounded(ring, LIGHT * 0.5, 0.5, Color::BLACK.with_alpha(0.22));
        if style.lights_hover {
            let size = 9.0;
            let rect = Rect::new(cx - size * 0.5, cy - size * 0.5, size, size);
            crate::icon::draw(&mut canvas, glyph, rect, 3.4, Color::BLACK.with_alpha(0.6));
        }
    }

    // Título: 12.5 px seminegrita, centrado en el hueco tras el semáforo (`pr-12`).
    let title_style = TextStyle {
        size_px: 12.5,
        weight: 600.0,
        display: false,
        color: if style.active {
            theme.text.into()
        } else {
            Color::from(theme.text).with_alpha(0.6)
        },
    };
    if style.terminal_tabs {
        draw_terminal_tabs(&mut canvas, content_w as f32, style, theme, title_style, text);
    } else if style.tabs.len() > 1 {
        draw_tabs(&mut canvas, content_w as f32, style, theme, title_style, text);
        return canvas;
    }
    let left = light_center_x(LIGHTS.len() - 1) + LIGHT * 0.5 + 12.0;
    let right = content_w as f32 - PAD_X - 48.0;
    let available = right - left;
    if available > 8.0 {
        let title = fit(text, &style.title, title_style, available);
        let width = text.measure(&title, title_style);
        let x = left + (available - width) * 0.5;
        text.draw(&mut canvas, x, cy + 4.5, &title, title_style);
    }
    canvas
}

fn draw_terminal_tabs(canvas: &mut Canvas, width: f32, style: &FrameStyle, theme: &ThemeTokens, title: TextStyle, text: &mut dyn TextPainter) {
    let ink: Color = theme.text.into();
    canvas.fill_rect(Rect::new(1.0, TITLEBAR_H as f32, width - 2.0, TERMINAL_TABBAR_H as f32), ink.with_alpha(0.018));
    for (i, (tab, label)) in terminal_tab_rects(width, style.tabs.len()).into_iter().zip(&style.tabs).enumerate() {
        let selected = i == style.tab;
        if selected {
            canvas.fill_rounded(Rect::new(tab.x + 2.0, tab.y, (tab.w - 4.0).max(0.0), tab.h - 2.0), 5.0, ink.with_alpha(if style.active { 0.065 } else { 0.035 }));
            let marker = (tab.w - 16.0).clamp(0.0, 24.0);
            canvas.fill_rounded(Rect::new(tab.x + (tab.w - marker) * 0.5, tab.y + tab.h - 2.0, marker, 1.5), 0.75, Color::from(theme.accent).with_alpha(if style.active { 0.8 } else { 0.35 }));
        } else if i + 1 < style.tabs.len() && i + 1 != style.tab {
            canvas.fill_rect(Rect::new(tab.x + tab.w - 0.5, tab.y + 7.0, 1.0, tab.h - 14.0), ink.with_alpha(0.09));
        }
        let close = tab_close_rect(tab);
        let room = (tab.w - 48.0).max(0.0);
        if room > 8.0 {
            let font = TextStyle { size_px: 11.5, weight: if selected { 550.0 } else { 450.0 }, color: ink.with_alpha(if selected { 0.9 } else { 0.48 }), ..title };
            let label = fit(text, label, font, room);
            let label_w = text.measure(&label, font);
            text.draw(canvas, tab.x + 16.0 + (room - label_w) * 0.5, tab.y + tab.h * 0.5 + 4.0, &label, font);
        }
        if tab.w >= 30.0 {
            crate::icon::draw(canvas, "X", Rect::new(close.x + 4.0, close.y + 4.0, 8.0, 8.0), 1.7, ink.with_alpha(if selected { 0.5 } else { 0.22 }));
        }
    }
}

/// Pestañas de un grupo: la visible resaltada, cada una con su título y una ×.
fn draw_tabs(canvas: &mut Canvas, width: f32, style: &FrameStyle, theme: &ThemeTokens, title: TextStyle, text: &mut dyn TextPainter) {
    let ink: Color = theme.text.into();
    for (i, (tab, label)) in tab_rects(width, style.tabs.len()).into_iter().zip(&style.tabs).enumerate() {
        let selected = i == style.tab;
        if selected {
            canvas.fill_rounded(tab, 8.0, ink.with_alpha(if style.active { 0.14 } else { 0.08 }));
            canvas.stroke_rounded(tab, 8.0, 1.0, ink.with_alpha(0.10));
        } else if i + 1 != style.tab && i + 1 < style.tabs.len() {
            // Separador fino entre pestañas sin resaltar.
            canvas.fill_rect(Rect::new(tab.x + tab.w + 1.5, tab.y + 6.0, 1.0, tab.h - 12.0), ink.with_alpha(0.12));
        }
        let s = TextStyle { color: if selected { title.color } else { title.color.with_alpha(0.55) }, weight: if selected { 600.0 } else { 500.0 }, ..title };
        let close = tab_close_rect(tab);
        let room = tab.w - 16.0 - 26.0;
        if room > 8.0 {
            let label = fit(text, label, s, room);
            let w = text.measure(&label, s);
            text.draw(canvas, tab.x + 8.0 + (room - w) * 0.5 + 4.0, tab.y + tab.h * 0.5 + 4.5, &label, s);
        }
        crate::icon::draw(canvas, "X", Rect::new(close.x + 3.5, close.y + 3.5, 9.0, 9.0), 2.0, ink.with_alpha(if selected { 0.7 } else { 0.4 }));
    }
}

/// Contorno (x, y, ancho, alto) de la ventana entera, cabecera incluida, y el
/// radio de sus esquinas: ahí el compositor dibuja el vidrio desenfocado.
pub fn glass_shape(x: i32, content_y: i32, w: i32, content_h: i32, maximized: bool, header: i32) -> ((i32, i32, i32, i32), f32) {
    let radius = if maximized { MAXIMIZED_RADIUS } else { RADII.window_px };
    ((x, content_y - header, w, content_h + header), radius)
}

/// Color sólido de ventana y cabecera: la superficie del tema sobre el tono
/// medio que deja ver el vidrio del prototipo (el fondo desenfocado). Con la
/// transparencia predeterminada da el índigo de `app-ajustes.png` (26, 28, 86)
/// y más transparencia lo acerca a ese fondo, como el vidrio.
pub fn opaque(theme: &ThemeTokens) -> Color {
    let surface: Color = theme.surface.into();
    let dark = surface.r + surface.g + surface.b < 1.5;
    let base = if dark { Color::hex(0x2628b2) } else { Color::hex(0xe4e2f6) };
    surface.with_alpha(1.0).mix(base, surface.a)
}

/// Recorta `title` con «…» hasta que quepa en `max` píxeles (`truncate`).
fn fit(text: &mut dyn TextPainter, title: &str, style: TextStyle, max: f32) -> String {
    if text.measure(title, style) <= max {
        return title.to_owned();
    }
    let chars: Vec<char> = title.chars().collect();
    for end in (0..chars.len()).rev() {
        let candidate: String = chars[..end].iter().collect::<String>().trim_end().to_owned() + "…";
        if text.measure(&candidate, style) <= max {
            return candidate;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    #[test]
    fn las_pestanas_de_terminal_ocupan_una_fila_bajo_la_cabecera() {
        for count in [2, 3, 8, 20] {
            let tabs = terminal_tab_rects(780.0, count);
            assert_eq!(tabs.len(), count);
            assert!((tabs.iter().map(|t| t.w).sum::<f32>() - 764.0).abs() < 0.01);
            for (i, tab) in tabs.iter().enumerate() {
                assert!(tab.y >= TITLEBAR_H as f32);
                assert!(tab.x >= 0.0 && tab.x + tab.w <= 780.01);
                assert_eq!(hit_test_terminal(tab.x + 1.0, tab.y + 1.0, 780.0, count), Some(Hit::Tab(i)));
                if tab.w >= 30.0 {
                    let close = tab_close_rect(*tab);
                    assert_eq!(hit_test_terminal(close.x + 8.0, close.y + 8.0, 780.0, count), Some(Hit::TabClose(i)));
                }
            }
            // La cabecera conserva el arrastre; las pestañas no lo sustituyen.
            assert_eq!(hit_test_terminal(300.0, 17.0, 780.0, count), Some(Hit::Title));
            assert_eq!(hit_test_terminal(300.0, 70.0, 780.0, count), None);
        }
    }

    #[test]
    fn el_contenido_de_terminal_queda_debajo_de_la_barra() {
        let theme = theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
        let style = FrameStyle {
            title: "Terminal".into(), active: true, lights_hover: false,
            terminal_tabs: true, bare: false, maximized: false, fill: Fill::Glass,
            tabs: vec!["primera".into(), "segunda".into()], tab: 1,
        };
        let header = draw_header(780, &style, &theme, &mut NoText);
        assert_eq!((header.width, header.height), (780, 64));
        let full = draw_frame(780, 396, &style, &theme, &mut NoText);
        // El marco exterior mide lo mismo que una ventana sin pestañas con
        // 426 px de contenido: la barra ocupa espacio dentro de la ventana.
        assert_eq!((full.width as i32, full.height as i32), canvas_size(780, 426));
        assert_eq!(glass_shape(100, 164, 780, 396, false, 64).0, (100, 100, 780, 460));
    }

    #[test]
    fn las_pestanas_se_reparten_y_se_eligen_con_el_raton() {
        use super::*;
        let tabs = tab_rects(800.0, 3);
        assert_eq!(tabs.len(), 3);
        assert!(tabs.windows(2).all(|p| p[0].x + p[0].w < p[1].x));
        assert!(tabs.iter().all(|t| t.w <= 220.0 && t.x + t.w <= 800.0));
        let second = tabs[1];
        let y = second.y + second.h * 0.5;
        assert_eq!(hit_test_tabs(second.x + 10.0, y, 800.0, 3), Some(Hit::Tab(1)));
        let close = tab_close_rect(second);
        assert_eq!(hit_test_tabs(close.x + close.w * 0.5, y, 800.0, 3), Some(Hit::TabClose(1)));
        // Una sola ventana: la cabecera sigue siendo título.
        assert_eq!(hit_test_tabs(second.x + 10.0, y, 800.0, 1), Some(Hit::Title));
    }

    use super::*;
    use crate::desktop_render::NoText;
    use cairn_theme::colors::{Accent, DEFAULT_TRANSPARENCY_PCT, ThemeMode, theme_vars};

    #[test]
    fn zonas_de_la_cabecera() {
        let cy = TITLEBAR_H as f32 * 0.5;
        assert_eq!(hit_test(20.5, cy, 640.0), Some(Hit::Button(Button::Close)));
        assert_eq!(hit_test(41.5, cy, 640.0), Some(Hit::Button(Button::Minimize)));
        assert_eq!(hit_test(62.5, cy, 640.0), Some(Hit::Button(Button::Maximize)));
        assert_eq!(hit_test(300.0, cy, 640.0), Some(Hit::Title));
        assert_eq!(hit_test(300.0, 50.0, 640.0), None);
        assert!(over_lights(30.0, cy));
        assert!(!over_lights(200.0, cy));
    }

    #[test]
    fn lienzo_con_sombra_y_cabecera() {
        let theme = theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
        let style = FrameStyle {
            title: "Prueba".into(),
            active: true,
            lights_hover: false, terminal_tabs: false, bare: false,
            maximized: false,
            fill: Fill::Glass, tabs: Vec::new(), tab: 0,
};
        let canvas = draw_frame(320, 200, &style, &theme, &mut NoText);
        assert_eq!((canvas.width, canvas.height), (440, 354));
        let at = |x: usize, y: usize| canvas.data[y * canvas.width + x];
        // Cerrar en rojo, sombra bajo la ventana y nada sobre ella.
        let close = at(MARGIN.left as usize + 20, MARGIN.top as usize + (TITLEBAR_H / 2) as usize);
        assert!(close[2] > close[0] && close[3] > 0.9, "{close:?}");
        let below = at(MARGIN.left as usize + 160, (MARGIN.top + TITLEBAR_H + 200 + 30) as usize);
        assert!(below[3] > 0.1, "{below:?}");
        assert!(at(MARGIN.left as usize + 160, 2)[3] < 0.05);
        // El interior es vidrio translúcido (el desenfoque lo pone el compositor).
        let inside = at(MARGIN.left as usize + 160, (MARGIN.top + TITLEBAR_H + 100) as usize);
        assert!((inside[3] - theme.surface.a).abs() < 0.02, "{inside:?}");
    }
}

/// El centro del marco es uniforme. Solo esquinas, sombra y cabecera requieren
/// píxeles propios; el compositor estira el centro en GPU al redimensionar.
pub const FRAME_TEMPLATE: (i32, i32) = (256, 192);
/// Distancias desde los extremos del lienzo hasta las bandas uniformes.
/// Cubren también el desplazamiento y spread de ambas sombras del tema.
pub const FRAME_INSETS: [i32; 4] = [MARGIN.left + 64, MARGIN.top + 80, MARGIN.right + 64, MARGIN.bottom + 40];

pub fn frame_template_size(width: i32, height: i32) -> (i32, i32) {
    (width.min(FRAME_TEMPLATE.0), height.min(FRAME_TEMPLATE.1))
}
