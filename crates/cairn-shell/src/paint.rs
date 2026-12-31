//! Rasterizador CPU mínimo para las superficies del shell.
//!
//! Trabaja en ARGB8888 premultiplicado (el formato obligatorio de `wl_shm`), con
//! antialiasing analítico para formas redondeadas y cobertura por scanline para
//! polígonos. No depende de bibliotecas externas: el mismo código produce los
//! buffers Wayland y las capturas de referencia en cualquier anfitrión.

use cairn_theme::colors::{Rgb, Rgba};

/// Color lineal en flotante, sin premultiplicar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    pub fn hex(value: u32) -> Self {
        Self::rgb8(
            ((value >> 16) & 0xff) as u8,
            ((value >> 8) & 0xff) as u8,
            (value & 0xff) as u8,
        )
    }
    pub fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
    }
    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }
    /// `color-mix(in srgb, self p, other)`.
    pub fn mix(self, other: Self, p: f32) -> Self {
        let q = 1.0 - p;
        Self::new(
            self.r * p + other.r * q,
            self.g * p + other.g * q,
            self.b * p + other.b * q,
            self.a * p + other.a * q,
        )
    }
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);
}

impl From<Rgba> for Color {
    fn from(c: Rgba) -> Self {
        Self::rgb8(c.r, c.g, c.b).with_alpha(c.a)
    }
}

impl From<Rgb> for Color {
    fn from(c: Rgb) -> Self {
        Self::rgb8(c.r, c.g, c.b)
    }
}

/// A partir de aquí convertir un lienzo compensa lanzar hilos.
const PARALLEL_PIXELS: usize = 600_000;

/// Rellena `data` por filas de `width`; las imágenes grandes, entre varios núcleos.
pub fn rows(data: &mut [[f32; 4]], width: usize, line: impl Fn(usize, &mut [[f32; 4]]) + Sync) {
    let height = data.len() / width.max(1);
    let threads = if data.len() < PARALLEL_PIXELS / 4 { 1 } else { paint_threads() };
    let each = height.div_ceil(threads).max(1);
    let part = |first: usize, part: &mut [[f32; 4]]| part.chunks_mut(width).enumerate().for_each(|(i, row)| line(first + i, row));
    if threads == 1 {
        return part(0, data);
    }
    std::thread::scope(|scope| {
        for (i, rows) in data.chunks_mut(each * width).enumerate() {
            let part = &part;
            scope.spawn(move || part(i * each, rows));
        }
    });
}

fn paint_threads() -> usize {
    static THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *THREADS.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get().min(4)))
}

#[inline]
fn blend_pixel(dst: &mut [f32; 4], color: Color, coverage: f32) {
    let a = (color.a * coverage).clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    dst[0] = color.b * a + dst[0] * inv;
    dst[1] = color.g * a + dst[1] * inv;
    dst[2] = color.r * a + dst[2] * inv;
    dst[3] = a + dst[3] * inv;
}

/// Zonas `[x, y, ancho, alto]` distintas entre dos imágenes ARGB8888 de ancho
/// `width`. Busca en cada tercio de la pantalla por su cuenta: las islas
/// están separadas y un cambio en una no debe arrastrar a las otras. Nunca
/// queda vacío, para que el compositor siga marcando el ritmo.
pub fn changed_rects(old: &[u8], new: &[u8], width: usize) -> Vec<[i32; 4]> {
    const BANDS: usize = 3;
    let mut found = [None::<[usize; 4]>; BANDS];
    let edge = |band: usize| width * band / BANDS;
    for (y, (a, b)) in old.chunks_exact(width * 4).zip(new.chunks_exact(width * 4)).enumerate() {
        if a == b {
            continue;
        }
        for (band, area) in found.iter_mut().enumerate() {
            let (from, to) = (edge(band), edge(band + 1));
            let (a, b) = (&a[from * 4..to * 4], &b[from * 4..to * 4]);
            let differs = |(a, b): (&[u8], &[u8])| a != b;
            let mut pixels = a.chunks_exact(4).zip(b.chunks_exact(4));
            let Some(first) = pixels.position(differs) else { continue };
            let last = first + 1 + pixels.rposition(differs).map_or(0, |i| i + 1);
            let (x0, x1) = (from + first, from + last);
            *area = Some(match *area {
                Some([ax0, ay0, ax1, _]) => [ax0.min(x0), ay0, ax1.max(x1), y + 1],
                None => [x0, y, x1, y + 1],
            });
        }
    }
    let rects: Vec<[i32; 4]> = found
        .into_iter()
        .flatten()
        .map(|[x0, y0, x1, y1]| [x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32])
        .collect();
    if rects.is_empty() { vec![[0, 0, 1, 1]] } else { rects }
}

/// Lienzo ARGB premultiplicado, almacenado como `[b, g, r, a]` por píxel
/// (orden de bytes de `WL_SHM_FORMAT_ARGB8888` en little-endian).
#[derive(Clone)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub data: Vec<[f32; 4]>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            data: vec![[0.0; 4]; width * height],
        }
    }

    /// Lienzo transparente que reutiliza la memoria de otro ya usado.
    pub fn recycled(mut data: Vec<[f32; 4]>, width: usize, height: usize) -> Self {
        data.clear();
        data.resize(width * height, [0.0; 4]);
        Self { width, height, data }
    }

    /// Mezcla `color` con cobertura `coverage` (operador «over» premultiplicado).
    #[inline]
    pub fn blend(&mut self, x: usize, y: usize, color: Color, coverage: f32) {
        blend_pixel(&mut self.data[y * self.width + x], color, coverage);
    }

    /// Compone otro lienzo encima en `(ox, oy)`.
    pub fn draw_canvas(&mut self, src: &Canvas, ox: i32, oy: i32) {
        for y in 0..src.height {
            let ty = oy + y as i32;
            if ty < 0 || ty as usize >= self.height {
                continue;
            }
            for x in 0..src.width {
                let tx = ox + x as i32;
                if tx < 0 || tx as usize >= self.width {
                    continue;
                }
                let s = src.data[y * src.width + x];
                if s[3] <= 0.0 {
                    continue;
                }
                let d = &mut self.data[ty as usize * self.width + tx as usize];
                let inv = 1.0 - s[3];
                for i in 0..4 {
                    d[i] = s[i] + d[i] * inv;
                }
            }
        }
    }

    /// Compone `src` en el rectángulo destino con muestreo bilineal, recorte
    /// al lienzo y opacidad global (miniaturas y paneles que crecen).
    pub fn draw_canvas_scaled(&mut self, src: &Canvas, rect: Rect, opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            return;
        }
        let width = rect.w.round().max(1.0) as usize;
        let height = rect.h.round().max(1.0) as usize;
        if src.width == 0 || src.height == 0 {
            return;
        }
        let (left, top) = (rect.x.round() as i32, rect.y.round() as i32);
        // Muestras vecinas y peso de cada columna, iguales en todas las filas.
        let samples = |size: usize, shown: usize, i: usize| {
            let at = ((i as f32 + 0.5) * size as f32 / shown as f32 - 0.5).max(0.0);
            let first = (at as usize).min(size - 1);
            (first, (first + 1).min(size - 1), at - first as f32)
        };
        let columns: Vec<(usize, usize, usize, f32)> = (0..width)
            .filter_map(|dx| {
                let tx = usize::try_from(left + dx as i32).ok().filter(|tx| *tx < self.width)?;
                let (x0, x1, fx) = samples(src.width, width, dx);
                Some((tx, x0, x1, fx.min(1.0)))
            })
            .collect();
        let same_size = (width, height) == (src.width, src.height);
        // Filas visibles: las de una pantalla entera se reparten entre núcleos.
        let first = usize::try_from(-top).unwrap_or(0);
        let start = (top + first as i32) as usize;
        let rows = height.saturating_sub(first).min(self.height.saturating_sub(start));
        if rows == 0 || columns.is_empty() {
            return;
        }
        let blend = |offset: usize, part: &mut [[f32; 4]], stride: usize| {
            for (i, row) in part.chunks_mut(stride).enumerate() {
                let (y0, y1, fy) = samples(src.height, height, first + offset + i);
                let fy = fy.min(1.0);
                let above = &src.data[y0 * src.width..][..src.width];
                let below = &src.data[y1 * src.width..][..src.width];
                for &(tx, x0, x1, fx) in &columns {
                    let mut color = above[x0];
                    if !same_size {
                        let (b, c, d) = (above[x1], below[x0], below[x1]);
                        for i in 0..4 {
                            let top = color[i] + (b[i] - color[i]) * fx;
                            let bottom = c[i] + (d[i] - c[i]) * fx;
                            color[i] = top + (bottom - top) * fy;
                        }
                    }
                    let inverse = 1.0 - color[3] * opacity;
                    let dst = &mut row[tx];
                    for i in 0..4 {
                        dst[i] = color[i] * opacity + dst[i] * inverse;
                    }
                }
            }
        };
        let stride = self.width;
        let area = &mut self.data[start * stride..][..rows * stride];
        let threads = if rows * columns.len() >= PARALLEL_PIXELS / 2 { paint_threads() } else { 1 };
        if threads == 1 {
            return blend(0, area, stride);
        }
        let each = rows.div_ceil(threads);
        std::thread::scope(|scope| {
            for (i, part) in area.chunks_mut(each * stride).enumerate() {
                let blend = &blend;
                scope.spawn(move || blend(i * each, part, stride));
            }
        });
    }

    /// Bytes ARGB8888 premultiplicados listos para `wl_shm`.
    pub fn write_argb8888(&self, out: &mut [u8]) {
        let convert = |src: &[[f32; 4]], dst: &mut [u8]| {
            for (px, dst) in src.iter().zip(dst.as_chunks_mut::<4>().0) {
                for i in 0..4 {
                    // SAFETY: tras `clamp` el valor está entre 0.5 y 255.5 (NaN pasa a 0).
                    dst[i] = unsafe { (px[i].max(0.0).min(1.0) * 255.0 + 0.5).to_int_unchecked::<i32>() } as u8;
                }
            }
        };
        // Los lienzos de pantalla completa se reparten entre varios núcleos.
        let threads = if self.data.len() < PARALLEL_PIXELS { 1 } else { paint_threads() };
        if threads == 1 {
            return convert(&self.data, out);
        }
        let part = self.data.len().div_ceil(threads);
        std::thread::scope(|scope| {
            for (src, dst) in self.data.chunks(part).zip(out.chunks_mut(part * 4)) {
                scope.spawn(move || convert(src, dst));
            }
        });
    }

    /// Imagen PPM (RGB) sobre fondo negro, para capturas de referencia.
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        for px in &self.data {
            for i in [2, 1, 0] {
                out.push((px[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            }
        }
        out
    }

    fn clip_rows(&self, y0: f32, y1: f32) -> std::ops::Range<usize> {
        let a = y0.floor().max(0.0) as usize;
        let b = (y1.ceil().max(0.0) as usize).min(self.height);
        a..b.max(a)
    }

    fn clip_cols(&self, x0: f32, x1: f32) -> std::ops::Range<usize> {
        let a = x0.floor().max(0.0) as usize;
        let b = (x1.ceil().max(0.0) as usize).min(self.width);
        a..b.max(a)
    }

    fn clip_inner(&self, span: (f32, f32)) -> std::ops::Range<usize> {
        clip_inner(self.width, span)
    }

    /// Rectángulo con degradado vertical de varias paradas.
    pub fn fill_rect_vgradient(&mut self, rect: Rect, stops: &[(f32, Color)]) {
        let columns: Vec<(usize, f32)> = self
            .clip_cols(rect.x, rect.x + rect.w)
            .map(|x| (x, coverage_1d(x as f32, rect.x, rect.x + rect.w)))
            .collect();
        let rows = self.clip_rows(rect.y, rect.y + rect.h);
        self.for_rows(rows, columns.len(), |y, row| {
            let t = ((y as f32 + 0.5 - rect.y) / rect.h).clamp(0.0, 1.0);
            let color = gradient_at(stops, t);
            let cov_y = coverage_1d(y as f32, rect.y, rect.y + rect.h);
            for &(x, cov) in &columns {
                blend_pixel(&mut row[x], color, cov_y * cov);
            }
        });
    }

    /// Recorre filas enteras; las zonas grandes se reparten entre hilos.
    fn for_rows(
        &mut self,
        rows: std::ops::Range<usize>,
        columns: usize,
        paint: impl Fn(usize, &mut [[f32; 4]]) + Sync,
    ) {
        let width = self.width;
        if rows.is_empty() || columns == 0 {
            return;
        }
        let first = rows.start;
        let data = &mut self.data[rows.start * width..rows.end * width];
        let threads = if rows.len() * columns >= PARALLEL_PIXELS / 2 { paint_threads() } else { 1 };
        if threads < 2 {
            for (i, row) in data.chunks_exact_mut(width).enumerate() {
                paint(first + i, row);
            }
            return;
        }
        let band = rows.len().div_ceil(threads);
        let paint = &paint;
        std::thread::scope(|scope| {
            for (k, part) in data.chunks_mut(band * width).enumerate() {
                scope.spawn(move || {
                    for (i, row) in part.chunks_exact_mut(width).enumerate() {
                        paint(first + k * band + i, row);
                    }
                });
            }
        });
    }

    /// Rectángulo redondeado relleno; `fill` recibe la posición normalizada vertical.
    pub fn fill_rounded_with(&mut self, rect: Rect, radius: f32, fill: impl Fn(f32) -> Color + Sync) {
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        let rows = self.clip_rows(rect.y - 1.0, rect.y + rect.h + 1.0);
        let columns = self.clip_cols(rect.x - 1.0, rect.x + rect.w + 1.0);
        let width = self.width;
        self.for_rows(rows, columns.len(), |y, row| {
            let t = ((y as f32 + 0.5 - rect.y) / rect.h).clamp(0.0, 1.0);
            let color = fill(t);
            let inner = clip_inner(width, inner_span(y, rect, radius, 0.5));
            for px in &mut row[inner.clone()] {
                blend_pixel(px, color, 1.0);
            }
            for x in outside(columns.clone(), inner) {
                let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, rect, radius);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    blend_pixel(&mut row[x], color, cov);
                }
            }
        });
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.fill_rect_vgradient(rect, &[(0.0, color), (1.0, color)]);
    }

    pub fn fill_rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        self.fill_rounded_with(rect, radius, |_| color);
    }

    /// Trazo interior de `width` píxeles siguiendo el contorno redondeado.
    pub fn stroke_rounded(&mut self, rect: Rect, radius: f32, width: f32, color: Color) {
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        for y in self.clip_rows(rect.y - 1.0, rect.y + rect.h + 1.0) {
            // Más adentro que el trazo no hay nada que pintar.
            let inner = self.clip_inner(inner_span(y, rect, radius, width + 0.5));
            for x in outside(self.clip_cols(rect.x - 1.0, rect.x + rect.w + 1.0), inner) {
                let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, rect, radius);
                let outer = (0.5 - d).clamp(0.0, 1.0);
                let inner = (0.5 - (d + width)).clamp(0.0, 1.0);
                let cov = outer - inner;
                if cov > 0.0 {
                    self.blend(x, y, color, cov);
                }
            }
        }
    }

    /// Conserva solo el interior de un rectángulo redondeado y lo multiplica por
    /// `opacity` (recorte con antialiasing y fundido de una capa).
    pub fn mask_rounded(&mut self, rect: Rect, radius: f32, opacity: f32) {
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        let opacity = opacity.clamp(0.0, 1.0);
        for y in 0..self.height {
            let inner = if opacity >= 1.0 { self.clip_inner(inner_span(y, rect, radius, 0.5)) } else { 0..0 };
            for x in outside(0..self.width, inner) {
                let px = &mut self.data[y * self.width + x];
                if px[3] <= 0.0 {
                    continue;
                }
                let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, rect, radius);
                let keep = (0.5 - d).clamp(0.0, 1.0) * opacity;
                if keep < 1.0 {
                    for c in px.iter_mut() {
                        *c *= keep;
                    }
                }
            }
        }
    }

    /// Borra (deja transparente) el interior de un rectángulo redondeado.
    pub fn clear_rounded(&mut self, rect: Rect, radius: f32) {
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        for y in self.clip_rows(rect.y - 1.0, rect.y + rect.h + 1.0) {
            for x in self.clip_cols(rect.x - 1.0, rect.x + rect.w + 1.0) {
                let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, rect, radius);
                let keep = 1.0 - (0.5 - d).clamp(0.0, 1.0);
                if keep < 1.0 {
                    let px = &mut self.data[y * self.width + x];
                    for c in px.iter_mut() {
                        *c *= keep;
                    }
                }
            }
        }
    }

    /// Línea de brillo interior superior (`box-shadow: inset 0 1px 0 var(--hi)`).
    pub fn inset_highlight(&mut self, rect: Rect, radius: f32, color: Color) {
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        let shifted = Rect::new(rect.x, rect.y + 1.0, rect.w, rect.h);
        for y in self.clip_rows(rect.y, rect.y + radius.max(2.0)) {
            let inner = self.clip_inner(inner_span(y, shifted, radius, 0.5));
            for x in outside(self.clip_cols(rect.x, rect.x + rect.w), inner) {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let inside = (0.5 - rounded_rect_sdf(px, py, rect, radius)).clamp(0.0, 1.0);
                let below = (0.5 - rounded_rect_sdf(px, py, shifted, radius)).clamp(0.0, 1.0);
                let cov = (inside - below).max(0.0);
                if cov > 0.0 {
                    self.blend(x, y, color, cov);
                }
            }
        }
    }

    /// Sombra exterior aproximada (`box-shadow` con desenfoque y expansión).
    pub fn drop_shadow(&mut self, rect: Rect, radius: f32, shadow: Shadow) {
        let r = Rect::new(
            rect.x + shadow.offset_x - shadow.spread,
            rect.y + shadow.offset_y - shadow.spread,
            rect.w + 2.0 * shadow.spread,
            rect.h + 2.0 * shadow.spread,
        );
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let radius = (radius + shadow.spread).max(0.0);
        // El desenfoque CSS equivale a una gaussiana de sigma = blur / 2.
        let sigma = (shadow.blur * 0.5).max(0.5);
        let pad = sigma * 3.0;
        let corner = radius.min(r.w * 0.5).min(r.h * 0.5);
        // La cobertura solo depende de la distancia: una tabla de cuartos de
        // píxel evita calcular la gaussiana en cada uno.
        const STEPS: f32 = 4.0;
        let table: Vec<f32> = (0..=(2.0 * pad * STEPS) as usize + 2)
            .map(|i| 1.0 - smooth_erf((i as f32 / STEPS - pad) / (sigma * std::f32::consts::SQRT_2)))
            .collect();
        let rows = self.clip_rows(r.y - pad, r.y + r.h + pad);
        let columns = self.clip_cols(r.x - pad, r.x + r.w + pad);
        self.for_rows(rows, columns.len(), |y, row| {
            for x in columns.clone() {
                let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, r, corner);
                if d >= pad {
                    continue;
                }
                let at = (d + pad).max(0.0) * STEPS;
                let i = at as usize;
                let cov = table[i] + (table[i + 1] - table[i]) * (at - i as f32);
                if cov > 0.002 {
                    blend_pixel(&mut row[x], shadow.color, cov);
                }
            }
        });
    }

    /// Círculo relleno con borde suavizado.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: Color) {
        for y in self.clip_rows(cy - r - 1.0, cy + r + 1.0) {
            for x in self.clip_cols(cx - r - 1.0, cx + r + 1.0) {
                let d = distance(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy) - r;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(x, y, color, cov);
                }
            }
        }
    }

    /// Degradado radial con paradas de opacidad (`radialGradient` de SVG).
    pub fn radial_glow(&mut self, cx: f32, cy: f32, r: f32, color: Color, stops: &[(f32, f32)]) {
        for y in self.clip_rows(cy - r, cy + r) {
            for x in self.clip_cols(cx - r, cx + r) {
                let t = distance(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy) / r;
                if t >= 1.0 {
                    continue;
                }
                let alpha = interpolate(stops, t);
                self.blend(x, y, color, alpha);
            }
        }
    }

    /// Polígono relleno por scanline con 4 submuestras verticales y cobertura
    /// horizontal exacta en los extremos. `alpha_at` modula la opacidad por fila.
    pub fn fill_polygon(
        &mut self,
        points: &[(f32, f32)],
        color: Color,
        alpha_at: impl Fn(f32) -> f32,
    ) {
        if points.len() < 3 {
            return;
        }
        let min_y = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let max_y = points.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
        const SUB: usize = 4;
        let mut cover = vec![0.0f32; self.width + 1];
        let mut xs = Vec::new();
        for y in self.clip_rows(min_y, max_y) {
            cover.iter_mut().for_each(|c| *c = 0.0);
            for s in 0..SUB {
                let sy = y as f32 + (s as f32 + 0.5) / SUB as f32;
                xs.clear();
                for i in 0..points.len() {
                    let (x0, y0) = points[i];
                    let (x1, y1) = points[(i + 1) % points.len()];
                    if (y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy) {
                        xs.push(x0 + (sy - y0) / (y1 - y0) * (x1 - x0));
                    }
                }
                xs.sort_by(|a, b| a.total_cmp(b));
                for pair in xs.as_chunks::<2>().0 {
                    let (a, b) = (pair[0].max(0.0), pair[1].min(self.width as f32));
                    if b <= a {
                        continue;
                    }
                    let (ia, ib) = (a.floor() as usize, b.floor() as usize);
                    let w = 1.0 / SUB as f32;
                    if ia == ib {
                        cover[ia] += (b - a) * w;
                        continue;
                    }
                    cover[ia] += (ia as f32 + 1.0 - a) * w;
                    for c in &mut cover[ia + 1..ib] {
                        *c += w;
                    }
                    if ib < self.width {
                        cover[ib] += (b - ib as f32) * w;
                    }
                }
            }
            let alpha = alpha_at(y as f32 + 0.5);
            for (x, &c) in cover.iter().take(self.width).enumerate() {
                if c > 0.0 {
                    self.blend(x, y, color, c.min(1.0) * alpha);
                }
            }
        }
    }

    /// Compone una máscara de cobertura de 8 bits (glifo) con el color dado.
    pub fn blend_mask(
        &mut self,
        mask: &[u8],
        mw: usize,
        mh: usize,
        origin: (i32, i32),
        color: Color,
    ) {
        let (ox, oy) = origin;
        for my in 0..mh {
            let y = oy + my as i32;
            if y < 0 || y as usize >= self.height {
                continue;
            }
            for mx in 0..mw {
                let x = ox + mx as i32;
                if x < 0 || x as usize >= self.width {
                    continue;
                }
                let cov = mask[my * mw + mx] as f32 / 255.0;
                if cov > 0.0 {
                    self.blend(x as usize, y as usize, color, cov);
                }
            }
        }
    }
}

/// Rectángulo en píxeles con coordenadas flotantes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Parámetros de `box-shadow` exterior.
#[derive(Debug, Clone, Copy)]
pub struct Shadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

/// Tramo horizontal de la fila `y` que está al menos `depth` píxeles dentro
/// del rectángulo redondeado. Es conservador en las filas de las esquinas.
fn inner_span(y: usize, rect: Rect, radius: f32, depth: f32) -> (f32, f32) {
    let cy = y as f32 + 0.5;
    let edge = (cy - rect.y).min(rect.y + rect.h - cy);
    if edge < depth {
        return (0.0, 0.0);
    }
    let margin = if edge >= radius { depth } else { radius.max(depth) };
    (rect.x + margin, rect.x + rect.w - margin)
}

fn clip_inner(width: usize, (x0, x1): (f32, f32)) -> std::ops::Range<usize> {
    let a = (x0.ceil().max(0.0) as usize).min(width);
    let b = (x1.floor().max(0.0) as usize).min(width);
    a..b.max(a)
}

/// `all` sin los píxeles de `inner`.
fn outside(all: std::ops::Range<usize>, inner: std::ops::Range<usize>) -> impl Iterator<Item = usize> {
    if inner.is_empty() {
        return (all.start..all.end).chain(0..0);
    }
    (all.start..inner.start.clamp(all.start, all.end)).chain(inner.end.clamp(all.start, all.end)..all.end)
}

/// Distancia con signo a un rectángulo redondeado (negativa dentro).
fn rounded_rect_sdf(px: f32, py: f32, rect: Rect, radius: f32) -> f32 {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let qx = (px - cx).abs() - (rect.w * 0.5 - radius);
    let qy = (py - cy).abs() - (rect.h * 0.5 - radius);
    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
    let outside = distance(ox, oy);
    outside + qx.max(qy).min(0.0) - radius
}

/// Como `hypot`, sin su protección contra desbordes: aquí son píxeles.
fn distance(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

fn coverage_1d(pixel: f32, a: f32, b: f32) -> f32 {
    ((pixel + 1.0).min(b) - pixel.max(a)).clamp(0.0, 1.0)
}

/// Aproximación de `(1 + erf(x)) / 2` (Abramowitz–Stegun 7.1.26).
fn smooth_erf(x: f32) -> f32 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0
        - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_7) * t - 0.284_496_74) * t
            + 0.254_829_6)
            * t
            * (-x * x).exp();
    0.5 * (1.0 + sign * y)
}

fn interpolate(stops: &[(f32, f32)], t: f32) -> f32 {
    let mut previous = stops[0];
    for &stop in stops {
        if t <= stop.0 {
            let span = (stop.0 - previous.0).max(f32::EPSILON);
            let k = ((t - previous.0) / span).clamp(0.0, 1.0);
            return previous.1 + (stop.1 - previous.1) * k;
        }
        previous = stop;
    }
    previous.1
}

/// Color de un degradado lineal en la posición `t` de `[0, 1]`.
pub fn gradient_at(stops: &[(f32, Color)], t: f32) -> Color {
    let mut previous = stops[0];
    for &stop in stops {
        if t <= stop.0 {
            let span = (stop.0 - previous.0).max(f32::EPSILON);
            let k = ((t - previous.0) / span).clamp(0.0, 1.0);
            return stop.1.mix(previous.1, k);
        }
        previous = stop;
    }
    previous.1
}

/// Aproxima un rectángulo redondeado con franjas horizontales enteras (para
/// `wl_region`). Las filas con el mismo margen lateral se agrupan.
pub fn rounded_bands(rect: Rect, radius: f32) -> Vec<(i32, i32, i32, i32)> {
    let (x0, y0) = (rect.x.round() as i32, rect.y.round() as i32);
    let (w, h) = (rect.w.round() as i32, rect.h.round() as i32);
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let r = radius.min(w as f32 * 0.5).min(h as f32 * 0.5).max(0.0);
    let inset = |row: i32| -> i32 {
        // Distancia de la fila (centro) al borde más cercano en vertical.
        let from_edge = (row.min(h - 1 - row)) as f32 + 0.5;
        if from_edge >= r {
            0
        } else {
            let dy = r - from_edge;
            (r - (r * r - dy * dy).max(0.0).sqrt()).round() as i32
        }
    };
    let mut bands: Vec<(i32, i32, i32, i32)> = Vec::new();
    for row in 0..h {
        let i = inset(row);
        match bands.last_mut() {
            Some(last) if last.0 == x0 + i && last.2 == w - 2 * i => last.3 += 1,
            _ => bands.push((x0 + i, y0 + row, w - 2 * i, 1)),
        }
    }
    bands
}

/// Inversa de [`rounded_bands`]: reúne las franjas de una región en los
/// rectángulos redondeados de los que salieron, con su radio. Lo que no tenga
/// esa forma queda tal cual, con radio 0.
pub fn shapes_from_bands(bands: &[(i32, i32, i32, i32)]) -> Vec<((i32, i32, i32, i32), f32)> {
    let mut shapes = Vec::new();
    let mut rest = bands;
    while let Some(first) = rest.first() {
        let follows = |a: &(i32, i32, i32, i32), b: &(i32, i32, i32, i32)| {
            b.1 == a.1 + a.3 && 2 * b.0 + b.2 == 2 * a.0 + a.2
        };
        let count = 1 + rest.windows(2).take_while(|pair| follows(&pair[0], &pair[1])).count();
        let (group, next) = rest.split_at(count);
        rest = next;
        let wide = group.iter().max_by_key(|b| b.2).expect("grupo con franjas");
        let height = group.iter().map(|b| b.3).sum::<i32>();
        let outline = (wide.0, first.1, wide.2, height);
        let rect = Rect::new(wide.0 as f32, first.1 as f32, wide.2 as f32, height as f32);
        // Margen de la primera fila de un arco de radio r: r - sqrt(r - 1/4).
        let inset = (first.0 - wide.0) as f32;
        let guess = inset + inset.sqrt() + 0.5;
        let radius = (-12..=12)
            .map(|step| guess + step as f32 * 0.25)
            .filter(|r| *r >= 0.0)
            .find(|r| rounded_bands(rect, *r) == group);
        match radius {
            Some(radius) => shapes.push((outline, radius)),
            None => shapes.extend(group.iter().map(|band| (*band, 0.0))),
        }
    }
    shapes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_go_back_to_the_rounded_shapes_they_came_from() {
        for radius in [0.0f32, 8.0, 12.0, 16.0, 17.0, 18.9, 22.0, 26.0] {
            let shapes = [Rect::new(12.0, 7.0, 180.0, 34.0), Rect::new(900.0, 7.0, 106.0, 340.0)];
            let bands: Vec<_> = shapes.iter().flat_map(|s| rounded_bands(*s, radius)).collect();
            let found = shapes_from_bands(&bands);
            assert_eq!(found.len(), 2, "radio {radius}: {found:?}");
            for ((outline, r), shape) in found.iter().zip(&shapes) {
                assert_eq!(*outline, (shape.x as i32, shape.y as i32, shape.w as i32, shape.h as i32));
                assert!((r - radius.min(shape.h * 0.5)).abs() <= 1.5, "{r} en vez de {radius}");
            }
        }
        // Una región cualquiera no se redondea.
        let odd = [(0, 0, 10, 5), (0, 5, 30, 5)];
        assert_eq!(shapes_from_bands(&odd), vec![(odd[0], 0.0), (odd[1], 0.0)]);
    }

    #[test]
    fn only_the_changed_area_of_each_third_is_damaged() {
        let (w, h) = (90usize, 10usize);
        let old = vec![0u8; w * h * 4];
        assert_eq!(changed_rects(&old, &old, w), vec![[0, 0, 1, 1]]);
        let mut new = old.clone();
        for (x, y) in [(5, 2), (9, 4), (80, 7)] {
            new[(y * w + x) * 4] = 1;
        }
        assert_eq!(changed_rects(&old, &new, w), vec![[5, 2, 5, 3], [80, 7, 1, 1]]);
    }

    #[test]
    fn rounded_bands_cover_the_shape_and_merge_straight_rows() {
        let bands = rounded_bands(Rect::new(10.0, 20.0, 100.0, 60.0), 12.0);
        // Esquinas superiores e inferiores + un tramo recto central.
        assert!(bands.len() <= 2 * 12 + 1, "{} franjas", bands.len());
        assert_eq!(bands.iter().map(|b| b.3).sum::<i32>(), 60);
        let middle = bands.iter().find(|b| b.2 == 100).unwrap();
        // El tramo recto cubre al menos el alto sin radios (60 - 2 * 12).
        assert!(middle.0 == 10 && middle.1 <= 32 && middle.3 >= 36);
        assert!(bands[0].0 > 10 && bands[0].2 < 100);
    }

    #[test]
    fn rounded_rect_is_opaque_inside_and_clear_at_corners() {
        let mut canvas = Canvas::new(40, 40);
        canvas.fill_rounded(Rect::new(0.0, 0.0, 40.0, 40.0), 12.0, Color::WHITE);
        assert!(canvas.data[20 * 40 + 20][3] > 0.999);
        assert_eq!(canvas.data[0][3], 0.0);
        // El borde recto tiene cobertura completa en la primera columna.
        assert!(canvas.data[20 * 40][3] > 0.99);
    }

    #[test]
    fn polygon_coverage_is_partial_on_diagonal_edges() {
        let mut canvas = Canvas::new(10, 10);
        canvas.fill_polygon(
            &[(0.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            Color::WHITE,
            |_| 1.0,
        );
        let diag = canvas.data[5 * 10 + 5][3];
        assert!(diag > 0.3 && diag < 0.7, "cobertura diagonal {diag}");
        assert!(canvas.data[9 * 10][3] > 0.99);
        assert_eq!(canvas.data[9], [0.0; 4]);
    }

    #[test]
    fn gradient_and_mix_follow_css_semantics() {
        let a = Color::hex(0x000000);
        let b = Color::hex(0xffffff);
        let mid = gradient_at(&[(0.0, a), (1.0, b)], 0.5);
        assert!((mid.r - 0.5).abs() < 1e-5);
        // color-mix(in srgb, white 62%, black) → 0.62.
        assert!((Color::WHITE.mix(Color::BLACK, 0.62).r - 0.62).abs() < 1e-5);
    }

    #[test]
    fn shadow_fades_with_distance() {
        let mut canvas = Canvas::new(80, 80);
        let shadow = Shadow {
            offset_x: 0.0,
            offset_y: 0.0,
            blur: 20.0,
            spread: 0.0,
            color: Color::BLACK,
        };
        canvas.drop_shadow(Rect::new(30.0, 30.0, 20.0, 20.0), 4.0, shadow);
        let near = canvas.data[40 * 80 + 52][3];
        let far = canvas.data[40 * 80 + 70][3];
        assert!(near > far && far > 0.0);
    }
}
