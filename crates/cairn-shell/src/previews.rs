//! Vistas previas de las ventanas de una app al dejar el puntero sobre su
//! icono del dock: una miniatura por ventana con su título. Las imágenes las
//! entrega el compositor (`ext-image-copy-capture-v1`); aquí solo se reducen,
//! se colocan y se dibujan.
use crate::desktop_render::{TextPainter, TextStyle, draw_app_icon};
use crate::paint::{Canvas, Color, Rect, Shadow};

/// Tamaño máximo de una miniatura (se conserva la proporción de la ventana).
pub const THUMB_W: f32 = 220.0;
pub const THUMB_H: f32 = 138.0;
const PAD: f32 = 12.0;
const GAP: f32 = 10.0;
const TITLE_H: f32 = 28.0;
const RADIUS: f32 = 16.0;
/// Alto de la superficie de las vistas previas (panel y su sombra).
pub const SURFACE_H: u32 = 230;
/// Espacio bajo el panel para su sombra.
const SHADOW_SPACE: f32 = 28.0;

/// Margen inferior de la superficie: el panel queda justo encima de lo que
/// ocupa el dock (`reach`, iconos magnificados y etiqueta incluidos).
pub fn surface_margin(reach: f32) -> i32 {
    (reach.ceil() - SHADOW_SPACE).max(0.0) as i32
}

/// Margen inferior con el dock lateral: el panel queda a la altura del icono
/// (`center_y`), sin salirse de una salida de `output_h` px.
pub fn side_margin(output_h: f32, center_y: f32) -> i32 {
    let margin = output_h - center_y - panel_height() * 0.5 - SHADOW_SPACE;
    margin.clamp(0.0, (output_h - SURFACE_H as f32).max(0.0)) as i32
}
/// Espera sobre el icono antes de mostrar las vistas previas.
pub const SHOW_DELAY_SECS: f32 = 0.45;
/// Margen para pasar del icono al panel sin que se cierre.
pub const HIDE_DELAY_SECS: f32 = 0.3;

#[derive(Clone)]
pub struct WindowPreview {
    /// Identificador de la ventana en el shell (para activarla).
    pub window: u64,
    pub title: String,
    pub minimized: bool,
    /// Miniatura ya reducida; `None` mientras llega o si no se pudo capturar.
    pub image: Option<Canvas>,
}

#[derive(Clone)]
pub struct PreviewPanel {
    /// Id de dock de la app.
    pub app: String,
    pub label: String,
    /// Centro del icono en el eje horizontal de la salida.
    pub anchor_x: f32,
    /// Borde izquierdo del panel junto al dock lateral; `None` sobre el icono.
    pub side_x: Option<f32>,
    /// Margen inferior de la superficie.
    pub margin: i32,
    pub items: Vec<WindowPreview>,
    pub hover: Option<usize>,
}

/// Cuántas miniaturas caben en una fila de `width` px.
pub fn capacity(width: f32) -> usize {
    (((width - 2.0 * PAD - 24.0 + GAP) / (THUMB_W + GAP)).floor() as usize).max(1)
}

/// Altura del panel (constante: una sola fila).
pub fn panel_height() -> f32 {
    THUMB_H + TITLE_H + 2.0 * PAD
}

/// Panel y mosaicos en coordenadas de una superficie de `size` px; el panel
/// queda pegado al borde inferior y centrado sobre el icono.
pub fn layout(panel: &PreviewPanel, size: (f32, f32)) -> (Rect, Vec<Rect>) {
    let count = panel.items.len().min(capacity(size.0)).max(1);
    let w = count as f32 * THUMB_W + (count - 1) as f32 * GAP + 2.0 * PAD;
    let h = panel_height();
    let x = panel.side_x.unwrap_or(panel.anchor_x - w * 0.5).clamp(12.0, (size.0 - w - 12.0).max(12.0));
    let y = size.1 - h - SHADOW_SPACE;
    let tiles = (0..count.min(panel.items.len()))
        .map(|i| Rect::new(x + PAD + i as f32 * (THUMB_W + GAP), y + PAD, THUMB_W, THUMB_H + TITLE_H))
        .collect();
    (Rect::new(x, y, w, h), tiles)
}

/// Reduce una imagen ARGB8888 (o XRGB8888 con `opaque`) en memoria de
/// `wl_shm` a una miniatura que cabe en `THUMB_W x THUMB_H`, con un filtro de
/// caja (media de los píxeles de origen que cubre cada píxel de destino).
pub fn thumbnail(bytes: &[u8], width: usize, height: usize, stride: usize, opaque: bool) -> Option<Canvas> {
    thumbnail_within(bytes, width, height, stride, opaque, THUMB_W, THUMB_H)
}

/// Igual que `thumbnail`, en un tamaño máximo dado (la vista de ventanas
/// las quiere más grandes que el dock).
pub fn thumbnail_within(bytes: &[u8], width: usize, height: usize, stride: usize, opaque: bool, max_w: f32, max_h: f32) -> Option<Canvas> {
    if width == 0 || height == 0 || stride < width * 4 || bytes.len() < stride * (height - 1) + width * 4 {
        return None;
    }
    let scale = (max_w / width as f32).min(max_h / height as f32).min(1.0);
    let (tw, th) = (
        ((width as f32 * scale).round() as usize).max(1),
        ((height as f32 * scale).round() as usize).max(1),
    );
    let mut out = Canvas::new(tw, th);
    crate::paint::rows(&mut out.data, tw, |ty, line| {
        let y0 = ty * height / th;
        let y1 = ((ty + 1) * height / th).max(y0 + 1).min(height);
        for tx in 0..tw {
            let x0 = tx * width / tw;
            let x1 = ((tx + 1) * width / tw).max(x0 + 1).min(width);
            let mut sum = [0.0f32; 4];
            for y in y0..y1 {
                let row = &bytes[y * stride..];
                for x in x0..x1 {
                    let px = &row[x * 4..x * 4 + 4];
                    for (i, s) in sum.iter_mut().enumerate() {
                        *s += if opaque && i == 3 { 255.0 } else { px[i] as f32 };
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as f32 * 255.0;
            line[tx] = sum.map(|s| s / n);
        }
    });
    Some(out)
}

fn style(size_px: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px, weight, display: false, color }
}

/// Dibuja el panel y devuelve la zona de cada miniatura (índice en `items`).
pub fn draw(canvas: &mut Canvas, panel: &PreviewPanel, text: &mut dyn TextPainter) -> (Rect, Vec<(Rect, usize)>) {
    let size = (canvas.width as f32, canvas.height as f32);
    let (rect, tiles) = layout(panel, size);
    canvas.drop_shadow(
        rect,
        RADIUS,
        Shadow { offset_x: 0.0, offset_y: 8.0, blur: 24.0, spread: 0.0, color: Color::BLACK.with_alpha(0.35) },
    );
    canvas.fill_rounded(rect, RADIUS, Color::hex(0x16182e).with_alpha(0.82));
    canvas.stroke_rounded(rect, RADIUS, 1.0, Color::WHITE.with_alpha(0.14));
    let mut hits = Vec::new();
    for (index, tile) in tiles.into_iter().enumerate() {
        let item = &panel.items[index];
        if panel.hover == Some(index) {
            canvas.fill_rounded(
                Rect::new(tile.x - 4.0, tile.y - 4.0, tile.w + 8.0, tile.h + 8.0),
                12.0,
                Color::WHITE.with_alpha(0.12),
            );
        }
        let area = Rect::new(tile.x, tile.y, THUMB_W, THUMB_H);
        match &item.image {
            Some(image) => {
                let (iw, ih) = (image.width as f32, image.height as f32);
                let ix = area.x + (area.w - iw) * 0.5;
                let iy = area.y + (area.h - ih) * 0.5;
                let frame = Rect::new(ix, iy, iw, ih);
                canvas.drop_shadow(
                    frame,
                    8.0,
                    Shadow { offset_x: 0.0, offset_y: 3.0, blur: 10.0, spread: 0.0, color: Color::BLACK.with_alpha(0.3) },
                );
                let mut clipped = image.clone();
                clipped.mask_rounded(Rect::new(0.0, 0.0, iw, ih), 8.0, if item.minimized { 0.6 } else { 1.0 });
                canvas.draw_canvas(&clipped, ix.round() as i32, iy.round() as i32);
            }
            None => {
                canvas.fill_rounded(area, 10.0, Color::WHITE.with_alpha(0.06));
                let icon = Rect::new(area.x + (area.w - 56.0) * 0.5, area.y + (area.h - 56.0) * 0.5, 56.0, 56.0);
                draw_app_icon(canvas, icon, &panel.app, &panel.label, text);
            }
        }
        let title = if item.title.is_empty() { panel.label.as_str() } else { item.title.as_str() };
        let s = style(12.5, 500.0, Color::hex(0xf2f3ff).with_alpha(if item.minimized { 0.65 } else { 1.0 }));
        let label = crate::launcher::fit(title, THUMB_W - 8.0, s, text);
        let tw = text.measure(&label, s);
        text.draw(canvas, tile.x + (THUMB_W - tw) * 0.5, tile.y + THUMB_H + 19.0, &label, s);
        hits.push((tile, index));
    }
    (rect, hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(n: usize, anchor_x: f32) -> PreviewPanel {
        PreviewPanel {
            app: "terminal".into(),
            label: "Terminal".into(),
            anchor_x,
            side_x: None,
            margin: 0,
            items: (0..n)
                .map(|i| WindowPreview { window: i as u64, title: format!("v{i}"), minimized: false, image: None })
                .collect(),
            hover: None,
        }
    }

    #[test]
    fn panel_centrado_sobre_el_icono_y_dentro_de_la_salida() {
        let (rect, tiles) = layout(&panel(2, 640.0), (1280.0, 200.0));
        assert_eq!(tiles.len(), 2);
        assert!((rect.x + rect.w * 0.5 - 640.0).abs() < 0.01);
        assert_eq!(rect.y + rect.h, 200.0 - SHADOW_SPACE);
        // Junto al borde izquierdo no se sale.
        let (rect, _) = layout(&panel(3, 20.0), (1280.0, 200.0));
        assert_eq!(rect.x, 12.0);
        // Más ventanas de las que caben: una fila con las primeras.
        let (rect, tiles) = layout(&panel(40, 640.0), (1280.0, 200.0));
        assert_eq!(tiles.len(), capacity(1280.0));
        assert!(rect.x >= 12.0 && rect.x + rect.w <= 1268.0);
    }

    #[test]
    fn panel_junto_al_dock_lateral() {
        let mut p = panel(1, 44.0);
        p.side_x = Some(113.0);
        let (rect, _) = layout(&p, (1280.0, SURFACE_H as f32));
        assert_eq!(rect.x, 113.0);
        // Centrado en la altura del icono y siempre dentro de la salida.
        let top = 800.0 - side_margin(800.0, 400.0) as f32 - SURFACE_H as f32;
        assert!((top + rect.y + rect.h * 0.5 - 400.0).abs() < 1.5);
        assert_eq!(side_margin(800.0, 790.0), 0);
        assert_eq!(side_margin(800.0, 10.0), 800 - SURFACE_H as i32);
    }

    #[test]
    fn miniatura_conserva_proporcion_y_promedia() {
        // 440x276 en dos mitades: izquierda roja opaca, derecha transparente.
        let (w, h) = (440usize, 276usize);
        let mut bytes = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w / 2 {
                bytes[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        let thumb = thumbnail(&bytes, w, h, w * 4, false).unwrap();
        assert_eq!((thumb.width, thumb.height), (220, 138));
        let left = thumb.data[10 * 220 + 10];
        let right = thumb.data[10 * 220 + 200];
        assert!((left[2] - 1.0).abs() < 1e-3 && (left[3] - 1.0).abs() < 1e-3);
        assert_eq!(right[3], 0.0);
        // XRGB: el alfa del búfer se ignora.
        let opaque = thumbnail(&bytes, w, h, w * 4, true).unwrap();
        assert!((opaque.data[10 * 220 + 200][3] - 1.0).abs() < 1e-3);
        // Más pequeña que el máximo: no se amplía.
        let small = thumbnail(&bytes[..40 * 20 * 4], 40, 20, 160, false).unwrap();
        assert_eq!((small.width, small.height), (40, 20));
        assert!(thumbnail(&bytes[..10], 40, 20, 160, false).is_none());
    }
}

#[cfg(test)]
mod screen_tests {
    use super::*;

    /// A 1280x800 (banco de pruebas) la miniatura de una sola ventana de la
    /// Terminal cubre `(icono, 546)`, con o sin una app abierta sin fijar.
    #[test]
    fn miniatura_en_la_salida_de_pruebas() {
        let shell = crate::scene::DesktopShell::new(1280.0, 800.0, true);
        let margin = surface_margin(shell.dock.reach()) as f32;
        let top = 800.0 - margin - SURFACE_H as f32;
        for anchor in [607.5, 575.0] {
            let panel = PreviewPanel {
                app: "terminal".into(),
                label: "Terminal".into(),
                anchor_x: anchor,
                side_x: None,
                margin: 0,
                items: vec![WindowPreview { window: 1, title: String::new(), minimized: false, image: None }],
                hover: None,
            };
            let (_, tiles) = layout(&panel, (1280.0, SURFACE_H as f32));
            let tile = tiles[0];
            let (x, y) = (592.0, 546.0 - top);
            assert!(x >= tile.x && x < tile.x + tile.w && y >= tile.y && y < tile.y + tile.h, "{tile:?} top={top}");
        }
    }
}
