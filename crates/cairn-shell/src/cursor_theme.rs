//! Tema de cursores Cairn en formato Xcursor.
//!
//! Lo genera `cairn-cursor-theme` en `/usr/share/icons/Cairn/cursors`. Los usan
//! las aplicaciones que cargan el tema por su cuenta (GTK, con `XCURSOR_THEME`)
//! y el compositor, para sus propios cursores y para los que las apps piden
//! por nombre (`cursor-shape-v1`).
//!
//! Estilo: flechas y formas rellenas en el índigo oscuro de Cairn con borde
//! blanco; manos y símbolos con los glifos lucide en blanco con trazo oscuro.
//! Todo lleva una sombra suave.

use crate::icon::{self, Point};
use crate::paint::{Canvas, Color, Rect};
use std::io::Write;
use std::path::Path;

/// Tamaños nominales que lleva cada archivo.
pub const SIZES: [u32; 4] = [24, 32, 48, 64];
/// Tamaño por omisión (`XCURSOR_SIZE`).
pub const DEFAULT_SIZE: u32 = 24;
const UNITS: f32 = 24.0;
const INK: u32 = 0x17183f;
const LINE: u32 = 0xffffff;
const ACCENT: u32 = 0x7b7ff0;
const SPIN_FRAMES: usize = 12;
const SPIN_DELAY_MS: u32 = 60;

/// Imagen de un cursor: ARGB premultiplicado, punto activo en píxeles.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub size: u32,
    pub width: u32,
    pub height: u32,
    pub xhot: u32,
    pub yhot: u32,
    pub delay_ms: u32,
    pub pixels: Vec<u32>,
}

#[derive(Clone, Copy)]
enum Art {
    /// Polígonos rellenos y punto activo, en unidades de 24.
    Shape(fn() -> Vec<Vec<Point>>, (f32, f32)),
    /// Glifo lucide de mano o símbolo, con su punto activo.
    Glyph(&'static str, (f32, f32)),
    /// Flecha con una insignia (glifo lucide) abajo a la derecha.
    Badge(&'static str),
    /// Círculo de carga girando.
    Spinner,
    /// Flecha con un círculo de carga girando.
    Progress,
}

/// Nombres CSS / `cursor-shape-v1` y los nombres X11 heredados que se enlazan.
const CURSORS: &[(&str, &[&str], Art)] = &[
    (
        "default",
        &["left_ptr", "arrow", "top_left_arrow", "left_arrow"],
        Art::Shape(arrow, (4.0, 2.5)),
    ),
    (
        "pointer",
        &[
            "hand",
            "hand1",
            "hand2",
            "pointing_hand",
            "e29285e634086352946a0e7090d73106",
        ],
        Art::Glyph("Pointer", (8.0, 2.0)),
    ),
    (
        "grab",
        &["openhand", "fleur_open", "5aca4d189052212118709018842178c0"],
        Art::Glyph("Hand", (12.0, 12.0)),
    ),
    (
        "grabbing",
        &["closedhand", "dnd-none", "208530c400c041818281048008011002"],
        Art::Glyph("Grab", (12.0, 12.0)),
    ),
    ("text", &["xterm", "ibeam"], Art::Shape(ibeam, (12.0, 12.0))),
    (
        "vertical-text",
        &[],
        Art::Shape(|| transpose(ibeam()), (12.0, 12.0)),
    ),
    (
        "crosshair",
        &["cross", "tcross", "cross_reverse", "diamond_cross"],
        Art::Shape(crosshair, (12.0, 12.0)),
    ),
    ("cell", &["plus"], Art::Shape(cell, (12.0, 12.0))),
    (
        "move",
        &["fleur", "size_all", "4498f0e0c1937ffe01fd06f973665830"],
        Art::Shape(four_way, (12.0, 12.0)),
    ),
    ("all-scroll", &[], Art::Shape(four_way, (12.0, 12.0))),
    (
        "ew-resize",
        &[
            "e-resize",
            "w-resize",
            "sb_h_double_arrow",
            "size_hor",
            "h_double_arrow",
            "right_side",
            "left_side",
            "028006030e0e7ebffc7f7070c0600140",
        ],
        Art::Shape(horizontal, (12.0, 12.0)),
    ),
    (
        "ns-resize",
        &[
            "n-resize",
            "s-resize",
            "sb_v_double_arrow",
            "size_ver",
            "v_double_arrow",
            "top_side",
            "bottom_side",
            "00008160000006810000408080010102",
        ],
        Art::Shape(|| transpose(horizontal()), (12.0, 12.0)),
    ),
    (
        "nwse-resize",
        &[
            "nw-resize",
            "se-resize",
            "size_fdiag",
            "top_left_corner",
            "bottom_right_corner",
            "c7088f0f3e6c8088236ef8e1e3e70000",
        ],
        Art::Shape(|| rotate(horizontal(), 45.0), (12.0, 12.0)),
    ),
    (
        "nesw-resize",
        &[
            "ne-resize",
            "sw-resize",
            "size_bdiag",
            "top_right_corner",
            "bottom_left_corner",
            "fcf1c3c7cd4491d801f1e1c78f100000",
        ],
        Art::Shape(|| rotate(horizontal(), -45.0), (12.0, 12.0)),
    ),
    (
        "col-resize",
        &[
            "split_h",
            "sb_h_double_arrow_bar",
            "14fef782d02440884392942c11205230",
        ],
        Art::Shape(columns, (12.0, 12.0)),
    ),
    (
        "row-resize",
        &["split_v", "2870a09082c103050810ffdffffe0204"],
        Art::Shape(|| transpose(columns()), (12.0, 12.0)),
    ),
    (
        "not-allowed",
        &[
            "crossed_circle",
            "forbidden",
            "03b6e0fcb3499374a867c041f52298f0",
        ],
        Art::Glyph("Ban", (12.0, 12.0)),
    ),
    ("no-drop", &["dnd-no-drop"], Art::Badge("Ban")),
    (
        "help",
        &[
            "question_arrow",
            "whats_this",
            "left_ptr_help",
            "d9ce0ab605698f320427677b8b0c2cbd",
        ],
        Art::Badge("CircleHelp"),
    ),
    (
        "copy",
        &["dnd-copy", "1081e37283d90000800003c07f3ef6bf"],
        Art::Badge("Plus"),
    ),
    (
        "alias",
        &["dnd-link", "link", "3085a0e285430894940527032f8b26df"],
        Art::Badge("Link"),
    ),
    ("context-menu", &[], Art::Badge("Menu")),
    ("zoom-in", &["zoom_in"], Art::Glyph("ZoomIn", (11.0, 11.0))),
    (
        "zoom-out",
        &["zoom_out"],
        Art::Glyph("ZoomOut", (11.0, 11.0)),
    ),
    ("wait", &["watch", "clock"], Art::Spinner),
    (
        "progress",
        &[
            "left_ptr_watch",
            "half-busy",
            "00000000000000020006000e7e9ffc3f",
            "08e8e1c95fe2fc01f976f1e063a24ccd",
        ],
        Art::Progress,
    ),
    ("dnd-move", &["dnd-ask"], Art::Shape(arrow, (4.0, 2.5))),
];

/// Nombres principales del tema.
pub fn names() -> impl Iterator<Item = &'static str> {
    CURSORS.iter().map(|(name, _, _)| *name)
}

/// Resuelve un nombre (principal o heredado) a su nombre principal.
pub fn canonical(name: &str) -> Option<&'static str> {
    CURSORS
        .iter()
        .find(|(main, aliases, _)| *main == name || aliases.contains(&name))
        .map(|(main, _, _)| *main)
}

/// Imágenes del cursor `name` al tamaño nominal `size` (varias si está animado).
pub fn render(name: &str, size: u32) -> Option<Vec<Image>> {
    let (_, _, art) = CURSORS
        .iter()
        .find(|(main, aliases, _)| *main == name || aliases.contains(&name))?;
    let s = size as f32 / UNITS;
    let image = |canvas: Canvas, hot: (f32, f32), delay_ms: u32| Image {
        size,
        width: size,
        height: size,
        xhot: (hot.0 * s).round().min(size as f32 - 1.0) as u32,
        yhot: (hot.1 * s).round().min(size as f32 - 1.0) as u32,
        delay_ms,
        pixels: pixels(&with_shadow(&canvas, s)),
    };
    Some(match *art {
        Art::Shape(shape, hot) => {
            let mut canvas = Canvas::new(size as usize, size as usize);
            fill_shapes(&mut canvas, &shape(), s);
            vec![image(canvas, hot, 0)]
        }
        Art::Glyph(glyph, hot) => {
            let mut canvas = Canvas::new(size as usize, size as usize);
            glyph_cursor(&mut canvas, glyph, s);
            vec![image(canvas, hot, 0)]
        }
        Art::Badge(glyph) => {
            let mut canvas = Canvas::new(size as usize, size as usize);
            fill_shapes(&mut canvas, &badge_arrow(), s);
            badge(&mut canvas, s, |canvas, rect| {
                icon::draw(canvas, glyph, rect, 2.6, Color::hex(LINE));
            });
            vec![image(canvas, (3.0, 2.0), 0)]
        }
        Art::Spinner => (0..SPIN_FRAMES)
            .map(|frame| {
                let mut canvas = Canvas::new(size as usize, size as usize);
                spinner(
                    &mut canvas,
                    Rect::new(3.0 * s, 3.0 * s, 18.0 * s, 18.0 * s),
                    frame,
                    2.4,
                );
                image(canvas, (12.0, 12.0), SPIN_DELAY_MS)
            })
            .collect(),
        Art::Progress => (0..SPIN_FRAMES)
            .map(|frame| {
                let mut canvas = Canvas::new(size as usize, size as usize);
                fill_shapes(&mut canvas, &badge_arrow(), s);
                badge(&mut canvas, s, |canvas, rect| {
                    spinner_lines(canvas, rect, frame, 3.0, LINE)
                });
                image(canvas, (3.0, 2.0), SPIN_DELAY_MS)
            })
            .collect(),
    })
}

/// Archivo Xcursor con todas las imágenes del cursor.
pub fn encode(images: &[Image]) -> Vec<u8> {
    const HEADER: u32 = 16;
    const TOC: u32 = 12;
    const IMAGE_HEADER: u32 = 36;
    const IMAGE_TYPE: u32 = 0xfffd_0002;
    let mut out = Vec::new();
    let put = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(b"Xcur");
    put(&mut out, HEADER);
    put(&mut out, 0x0001_0000);
    put(&mut out, images.len() as u32);
    let mut position = HEADER + TOC * images.len() as u32;
    for image in images {
        put(&mut out, IMAGE_TYPE);
        put(&mut out, image.size);
        put(&mut out, position);
        position += IMAGE_HEADER + 4 * image.pixels.len() as u32;
    }
    for image in images {
        for v in [
            IMAGE_HEADER,
            IMAGE_TYPE,
            image.size,
            1,
            image.width,
            image.height,
            image.xhot,
            image.yhot,
            image.delay_ms,
        ] {
            put(&mut out, v);
        }
        for &px in &image.pixels {
            put(&mut out, px);
        }
    }
    out
}

/// Lee un archivo Xcursor (para el compositor).
pub fn decode(data: &[u8]) -> Option<Vec<Image>> {
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
    };
    if data.get(..4)? != b"Xcur" {
        return None;
    }
    let header = word(4)? as usize;
    let count = word(12)? as usize;
    let mut images = Vec::new();
    for i in 0..count.min(4096) {
        let entry = header + 12 * i;
        if word(entry)? != 0xfffd_0002 {
            continue;
        }
        let at = word(entry + 8)? as usize;
        let (width, height) = (word(at + 16)?, word(at + 20)?);
        if width > 1024 || height > 1024 {
            return None;
        }
        let start = at + word(at)? as usize;
        let pixels = (0..(width * height) as usize)
            .map(|p| word(start + 4 * p))
            .collect::<Option<Vec<u32>>>()?;
        images.push(Image {
            size: word(at + 8)?,
            width,
            height,
            xhot: word(at + 24)?,
            yhot: word(at + 28)?,
            delay_ms: word(at + 32)?,
            pixels,
        });
    }
    (!images.is_empty()).then_some(images)
}

/// Imágenes más cercanas a `size` (todas las de ese tamaño, en orden de animación).
pub fn nearest(images: &[Image], size: u32) -> Vec<&Image> {
    let best = images
        .iter()
        .map(|image| image.size)
        .min_by_key(|candidate| candidate.abs_diff(size));
    images
        .iter()
        .filter(|image| Some(image.size) == best)
        .collect()
}

/// Escribe `cursors/` dentro del tema (archivos y enlaces de nombres heredados).
pub fn write_theme(theme: &Path) -> std::io::Result<usize> {
    let dir = theme.join("cursors");
    std::fs::create_dir_all(&dir)?;
    let mut written = 0;
    for (name, aliases, _) in CURSORS {
        let images: Vec<Image> = SIZES
            .iter()
            .flat_map(|&size| render(name, size).unwrap_or_default())
            .collect();
        std::fs::File::create(dir.join(name))?.write_all(&encode(&images))?;
        written += 1;
        for alias in *aliases {
            let link = dir.join(alias);
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(name, &link)?;
        }
    }
    let index = theme.join("cursor.theme");
    std::fs::write(
        index,
        "[Icon Theme]\nName=Cairn\nComment=Cursores de CairnOS\n",
    )?;
    Ok(written)
}

// --- Formas (unidades de 24) ------------------------------------------------

fn arrow() -> Vec<Vec<Point>> {
    vec![vec![
        (4.0, 2.5),
        (4.0, 19.0),
        (8.2, 15.2),
        (11.0, 21.4),
        (13.6, 20.3),
        (10.9, 14.2),
        (16.4, 14.2),
    ]]
}

fn badge_arrow() -> Vec<Vec<Point>> {
    vec![
        arrow()[0]
            .iter()
            .map(|&(x, y)| (x - 1.0 + (x - 4.0) * -0.12, y - 0.5 + (y - 2.5) * -0.12))
            .collect(),
    ]
}

fn ibeam() -> Vec<Vec<Point>> {
    vec![vec![
        (8.5, 3.0),
        (15.5, 3.0),
        (15.5, 5.0),
        (13.0, 5.0),
        (13.0, 19.0),
        (15.5, 19.0),
        (15.5, 21.0),
        (8.5, 21.0),
        (8.5, 19.0),
        (11.0, 19.0),
        (11.0, 5.0),
        (8.5, 5.0),
    ]]
}

fn plus(half: f32, reach: f32) -> Vec<Point> {
    let (a, b, c) = (12.0 - reach, 12.0 - half, 12.0 + half);
    let d = 12.0 + reach;
    vec![
        (b, a),
        (c, a),
        (c, b),
        (d, b),
        (d, c),
        (c, c),
        (c, d),
        (b, d),
        (b, c),
        (a, c),
        (a, b),
        (b, b),
    ]
}

fn crosshair() -> Vec<Vec<Point>> {
    vec![plus(0.9, 9.5)]
}

fn cell() -> Vec<Vec<Point>> {
    vec![plus(2.4, 8.0)]
}

fn horizontal() -> Vec<Vec<Point>> {
    vec![vec![
        (2.5, 12.0),
        (7.5, 7.0),
        (7.5, 10.4),
        (16.5, 10.4),
        (16.5, 7.0),
        (21.5, 12.0),
        (16.5, 17.0),
        (16.5, 13.6),
        (7.5, 13.6),
        (7.5, 17.0),
    ]]
}

fn columns() -> Vec<Vec<Point>> {
    let left = vec![
        (1.5, 12.0),
        (6.0, 7.5),
        (6.0, 10.5),
        (9.6, 10.5),
        (9.6, 13.5),
        (6.0, 13.5),
        (6.0, 16.5),
    ];
    let right: Vec<Point> = left.iter().map(|&(x, y)| (24.0 - x, y)).collect();
    vec![
        left,
        vec![(10.9, 3.5), (13.1, 3.5), (13.1, 20.5), (10.9, 20.5)],
        right,
    ]
}

fn four_way() -> Vec<Vec<Point>> {
    let mut shapes = horizontal();
    shapes.extend(transpose(horizontal()));
    // Rombo central: tapa el borde blanco de las esquinas entre brazos.
    shapes.push(vec![(12.0, 7.2), (16.8, 12.0), (12.0, 16.8), (7.2, 12.0)]);
    shapes
}

fn transpose(shapes: Vec<Vec<Point>>) -> Vec<Vec<Point>> {
    shapes
        .into_iter()
        .map(|s| s.into_iter().map(|(x, y)| (y, x)).collect())
        .collect()
}

fn rotate(shapes: Vec<Vec<Point>>, degrees: f32) -> Vec<Vec<Point>> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    shapes
        .into_iter()
        .map(|s| {
            s.into_iter()
                .map(|(x, y)| {
                    let (dx, dy) = (x - 12.0, y - 12.0);
                    (12.0 + dx * cos - dy * sin, 12.0 + dx * sin + dy * cos)
                })
                .collect()
        })
        .collect()
}

// --- Dibujo -------------------------------------------------------------------

fn fill_shapes(canvas: &mut Canvas, shapes: &[Vec<Point>], s: f32) {
    let scaled: Vec<Vec<Point>> = shapes
        .iter()
        .map(|shape| shape.iter().map(|&(x, y)| (x * s, y * s)).collect())
        .collect();
    let closed: Vec<Vec<Point>> = scaled
        .iter()
        .map(|shape| {
            shape
                .iter()
                .copied()
                .chain(shape.first().copied())
                .collect()
        })
        .collect();
    icon::stroke_lines(canvas, &closed, 2.6 * s.max(0.75), Color::hex(LINE));
    for shape in &scaled {
        canvas.fill_polygon(shape, Color::hex(LINE), |_| 1.0);
    }
    for shape in &scaled {
        canvas.fill_polygon(shape, Color::hex(INK), |_| 1.0);
    }
}

/// Glifo lucide: borde oscuro, relleno blanco y trazo oscuro, a 20 unidades.
fn glyph_cursor(canvas: &mut Canvas, glyph: &str, s: f32) {
    let rect = Rect::new(2.0 * s, 2.0 * s, 20.0 * s, 20.0 * s);
    let k = 20.0 / UNITS;
    icon::draw(canvas, glyph, rect, (2.0 + 2.6 / k) * 1.0, Color::hex(LINE));
    let mut ink = Canvas::new(canvas.width, canvas.height);
    icon::draw(&mut ink, glyph, rect, 2.0, Color::hex(INK));
    fill_enclosed(canvas, &ink, Color::hex(LINE));
    canvas.draw_canvas(&ink, 0, 0);
}

/// Rellena las zonas que el trazo encierra (no alcanzables desde el borde).
fn fill_enclosed(canvas: &mut Canvas, ink: &Canvas, color: Color) {
    let (w, h) = (ink.width, ink.height);
    let open = |i: usize| ink.data[i][3] < 0.5;
    let mut outside = vec![false; w * h];
    let mut stack: Vec<usize> = (0..w)
        .flat_map(|x| [x, (h - 1) * w + x])
        .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]))
        .collect();
    while let Some(i) = stack.pop() {
        if outside[i] || !open(i) {
            continue;
        }
        outside[i] = true;
        let (x, y) = (i % w, i / w);
        if x > 0 {
            stack.push(i - 1);
        }
        if x + 1 < w {
            stack.push(i + 1);
        }
        if y > 0 {
            stack.push(i - w);
        }
        if y + 1 < h {
            stack.push(i + w);
        }
    }
    for (i, _) in outside.iter().enumerate().filter(|(_, out)| !**out) {
        canvas.blend(i % w, i / w, color, 1.0);
    }
}

/// Insignia circular oscura con borde blanco abajo a la derecha.
fn badge(canvas: &mut Canvas, s: f32, glyph: impl FnOnce(&mut Canvas, Rect)) {
    let (cx, cy, r) = (17.0 * s, 17.0 * s, 6.0 * s);
    canvas.fill_circle(cx, cy, r + 1.2 * s.max(0.75), Color::hex(LINE));
    canvas.fill_circle(cx, cy, r, Color::hex(INK));
    let side = 8.4 * s;
    glyph(
        canvas,
        Rect::new(cx - side / 2.0, cy - side / 2.0, side, side),
    );
}

fn spinner(canvas: &mut Canvas, rect: Rect, frame: usize, stroke: f32) {
    let s = rect.w / UNITS;
    let ring: Vec<Point> = (0..=48)
        .map(|i| {
            let a = i as f32 / 48.0 * std::f32::consts::TAU;
            (
                rect.x + rect.w / 2.0 + a.cos() * rect.w * 0.375,
                rect.y + rect.h / 2.0 + a.sin() * rect.h * 0.375,
            )
        })
        .collect();
    let ring = [ring];
    icon::stroke_lines(canvas, &ring, (stroke + 3.0) * s, Color::hex(LINE));
    icon::stroke_lines(canvas, &ring, stroke * s, Color::hex(INK));
    spinner_lines(canvas, rect, frame, stroke, ACCENT);
}

/// Arco de tres cuartos que gira 30° por cuadro.
fn spinner_lines(canvas: &mut Canvas, rect: Rect, frame: usize, stroke: f32, color: u32) {
    let s = rect.w / UNITS;
    let start = frame as f32 / SPIN_FRAMES as f32 * std::f32::consts::TAU;
    let arc: Vec<Point> = (0..=36)
        .map(|i| {
            let a = start + i as f32 / 36.0 * std::f32::consts::TAU * 0.7;
            (
                rect.x + rect.w / 2.0 + a.cos() * rect.w * 0.375,
                rect.y + rect.h / 2.0 + a.sin() * rect.h * 0.375,
            )
        })
        .collect();
    icon::stroke_lines(canvas, &[arc], stroke * s, Color::hex(color));
}

/// Sombra suave (desenfoque de caja doble) debajo de la forma.
fn with_shadow(shape: &Canvas, s: f32) -> Canvas {
    let (w, h) = (shape.width, shape.height);
    let mut alpha: Vec<f32> = shape.data.iter().map(|px| px[3]).collect();
    let radius = (0.9 * s).round().max(1.0) as usize;
    for _ in 0..2 {
        alpha = box_blur(&alpha, w, h, radius);
    }
    let offset = (0.8 * s).round() as usize;
    let mut out = Canvas::new(w, h);
    for y in 0..h {
        for x in 0..w {
            if y >= offset {
                let a = alpha[(y - offset) * w + x] * 0.38;
                out.blend(x, y, Color::hex(0x000000), a);
            }
        }
    }
    out.draw_canvas(shape, 0, 0);
    out
}

fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0.0;
                for d in -(r as isize)..=r as isize {
                    let (sx, sy) = if horizontal {
                        (x as isize + d, y as isize)
                    } else {
                        (x as isize, y as isize + d)
                    };
                    if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                        sum += src[sy as usize * w + sx as usize];
                    }
                }
                out[y * w + x] = sum / (2 * r + 1) as f32;
            }
        }
        out
    };
    pass(&pass(src, true), false)
}

fn pixels(canvas: &Canvas) -> Vec<u32> {
    let mut bytes = vec![0u8; canvas.width * canvas.height * 4];
    canvas.write_argb8888(&mut bytes);
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todos_los_cursores_se_dibujan_en_todos_los_tamanos() {
        for name in names() {
            for size in SIZES {
                let images = render(name, size).unwrap();
                assert!(!images.is_empty(), "{name}");
                for image in &images {
                    assert_eq!(image.pixels.len(), (size * size) as usize);
                    assert!(image.xhot < size && image.yhot < size, "{name}");
                    let painted = image.pixels.iter().filter(|&&p| p >> 24 > 128).count();
                    assert!(
                        painted > (size * size / 40) as usize,
                        "{name} {size}: casi vacío"
                    );
                }
            }
        }
    }

    #[test]
    fn xcursor_ida_y_vuelta() {
        let images: Vec<Image> = SIZES
            .iter()
            .flat_map(|&s| render("progress", s).unwrap())
            .collect();
        let decoded = decode(&encode(&images)).unwrap();
        assert_eq!(decoded, images);
        let near = nearest(&decoded, 30);
        assert_eq!(near.len(), SPIN_FRAMES);
        assert!(
            near.iter()
                .all(|i| i.size == 32 && i.delay_ms == SPIN_DELAY_MS)
        );
    }

    #[test]
    fn nombres_heredados() {
        assert_eq!(canonical("left_ptr"), Some("default"));
        assert_eq!(canonical("hand2"), Some("pointer"));
        assert_eq!(canonical("xterm"), Some("text"));
        assert_eq!(canonical("sb_h_double_arrow"), Some("ew-resize"));
        assert_eq!(canonical("nada"), None);
    }

    #[test]
    fn punta_de_la_flecha_opaca() {
        let image = &render("default", 24).unwrap()[0];
        let at = |x: u32, y: u32| image.pixels[(y * 24 + x) as usize] >> 24;
        assert!(at(image.xhot, image.yhot + 2) > 200);
    }
}
