//! Iconos lucide en CPU: trazados SVG aplanados en polilíneas y trazo de
//! grosor constante con extremos y uniones redondeados (`stroke-linecap` y
//! `stroke-linejoin: round` de lucide), con antialiasing por distancia.

use crate::lucide::ICONS;
use crate::paint::{Canvas, Color, Rect};

/// Espacio de coordenadas de lucide.
const VIEWBOX: f32 = 24.0;

pub type Point = (f32, f32);

/// Trazados del icono `name` (nombre del componente de lucide-react).
pub fn paths(name: &str) -> Option<&'static [&'static str]> {
    ICONS.iter().find(|(n, _)| *n == name).map(|(_, p)| *p)
}

/// Icono de cada aplicación del sistema (`SYSTEM_APPS` del prototipo).
pub fn app_icon_name(id: &str) -> &'static str {
    match id {
        "archivos" => "Folder",
        "navegador" => "Globe",
        "fotos" => "Aperture",
        "codigo" => "Code",
        "terminal" => "Terminal",
        "notas" => "StickyNote",
        "calculadora" => "Calculator",
        "juegos" => "Gamepad2",
        "monitor" => "Activity",
        "tienda" => "ShoppingBag",
        "ajustes" => "Settings",
        _ => "LayoutGrid",
    }
}

/// Dibuja `name` ajustado a `rect` con trazo `stroke` (en unidades de 24).
/// Devuelve `false` si el icono no existe.
pub fn draw(canvas: &mut Canvas, name: &str, rect: Rect, stroke: f32, color: Color) -> bool {
    let Some(polylines) = polylines(name, rect) else {
        return false;
    };
    let scale = rect.w.min(rect.h) / VIEWBOX;
    stroke_lines(canvas, &polylines, stroke * scale, color);
    true
}

/// Contornos del glifo `name` aplanados y colocados en `rect` (píxeles).
pub fn polylines(name: &str, rect: Rect) -> Option<Vec<Vec<Point>>> {
    let paths = paths(name)?;
    let scale = rect.w.min(rect.h) / VIEWBOX;
    Some(
        paths
            .iter()
            .flat_map(|d| flatten(d, 0.15 / scale.max(0.01)))
            .map(|line| {
                line.into_iter()
                    .map(|(x, y)| (rect.x + x * scale, rect.y + y * scale))
                    .collect()
            })
            .collect(),
    )
}

/// Traza polilíneas con extremos y uniones redondeados de `width` píxeles.
pub fn stroke_lines(canvas: &mut Canvas, lines: &[Vec<Point>], width: f32, color: Color) {
    if let Some((x0, y0, w, data)) = stroke_mask(lines, width * 0.5, canvas.width, canvas.height) {
        let h = data.len() / w.max(1);
        canvas.blend_mask(&data, w, h, (x0, y0), color);
    }
}

/// Máscara de cobertura del trazo: `(x0, y0, ancho, datos)`.
fn stroke_mask(
    lines: &[Vec<Point>],
    half: f32,
    width: usize,
    height: usize,
) -> Option<(i32, i32, usize, Vec<u8>)> {
    let segments: Vec<(Point, Point)> = lines
        .iter()
        .flat_map(|l| {
            if l.len() == 1 {
                vec![(l[0], l[0])]
            } else {
                l.windows(2).map(|w| (w[0], w[1])).collect()
            }
        })
        .collect();
    if segments.is_empty() {
        return None;
    }
    let pad = half + 1.0;
    let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(a, b) in &segments {
        minx = minx.min(a.0).min(b.0);
        miny = miny.min(a.1).min(b.1);
        maxx = maxx.max(a.0).max(b.0);
        maxy = maxy.max(a.1).max(b.1);
    }
    let x0 = ((minx - pad).floor() as i32).max(0);
    let y0 = ((miny - pad).floor() as i32).max(0);
    let x1 = ((maxx + pad).ceil() as i32).min(width as i32);
    let y1 = ((maxy + pad).ceil() as i32).min(height as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let w = (x1 - x0) as usize;
    let h = (y1 - y0) as usize;
    let mut data = vec![0u8; w * h];
    for &(a, b) in &segments {
        let sx0 = ((a.0.min(b.0) - pad).floor() as i32).max(x0);
        let sy0 = ((a.1.min(b.1) - pad).floor() as i32).max(y0);
        let sx1 = ((a.0.max(b.0) + pad).ceil() as i32).min(x1);
        let sy1 = ((a.1.max(b.1) + pad).ceil() as i32).min(y1);
        for y in sy0..sy1 {
            for x in sx0..sx1 {
                let p = (x as f32 + 0.5, y as f32 + 0.5);
                let d = segment_distance(p, a, b);
                let cov = (half - d + 0.5).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let cell = &mut data[(y - y0) as usize * w + (x - x0) as usize];
                    *cell = (*cell).max((cov * 255.0).round() as u8);
                }
            }
        }
    }
    Some((x0, y0, w, data))
}

fn segment_distance(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

/// Lector de números y comandos de un atributo `d`.
struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}

impl Tokens<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] == b' ' || self.s[self.i] == b',') {
            self.i += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.s.get(self.i)?;
        if c.is_ascii_alphabetic() {
            self.i += 1;
            Some(c)
        } else {
            None
        }
    }

    fn has_number(&mut self) -> bool {
        self.skip();
        matches!(self.s.get(self.i), Some(c) if c.is_ascii_digit() || *c == b'-' || *c == b'.' || *c == b'+')
    }

    fn number(&mut self) -> f32 {
        self.skip();
        let start = self.i;
        let mut seen_dot = false;
        let mut seen_exp = false;
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        while let Some(&c) = self.s.get(self.i) {
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !seen_dot && !seen_exp {
                seen_dot = true;
                self.i += 1;
            } else if (c == b'e' || c == b'E') && !seen_exp {
                seen_exp = true;
                self.i += 1;
                if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.s[start..self.i])
            .ok()
            .and_then(|t| t.parse().ok())
            .unwrap_or(0.0)
    }

    /// Bandera de arco: un solo dígito, que puede ir pegado al siguiente.
    fn flag(&mut self) -> bool {
        self.skip();
        let c = self.s.get(self.i).copied().unwrap_or(b'0');
        self.i += 1;
        c == b'1'
    }
}

/// Aplana un trazado SVG en polilíneas con tolerancia `tol` (unidades de 24).
pub fn flatten(d: &str, tol: f32) -> Vec<Vec<Point>> {
    let mut tokens = Tokens {
        s: d.as_bytes(),
        i: 0,
    };
    let mut out: Vec<Vec<Point>> = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    let mut pos: Point = (0.0, 0.0);
    let mut start: Point = (0.0, 0.0);
    let mut last_ctrl: Option<Point> = None;
    let mut last_quad: Option<Point> = None;
    let mut cmd = b'M';
    loop {
        if let Some(c) = tokens.command() {
            cmd = c;
        } else if !tokens.has_number() {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { pos } else { (0.0, 0.0) };
        let upper = cmd.to_ascii_uppercase();
        let mut ctrl = None;
        let mut quad = None;
        match upper {
            b'M' => {
                if current.len() > 1 {
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
                pos = (base.0 + tokens.number(), base.1 + tokens.number());
                start = pos;
                current.push(pos);
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                pos = (base.0 + tokens.number(), base.1 + tokens.number());
                current.push(pos);
            }
            b'H' => {
                pos.0 = base.0 + tokens.number();
                current.push(pos);
            }
            b'V' => {
                pos.1 = base.1 + tokens.number();
                current.push(pos);
            }
            b'C' | b'S' => {
                let c1 = if upper == b'C' {
                    (base.0 + tokens.number(), base.1 + tokens.number())
                } else {
                    last_ctrl.map_or(pos, |c| (2.0 * pos.0 - c.0, 2.0 * pos.1 - c.1))
                };
                let c2 = (base.0 + tokens.number(), base.1 + tokens.number());
                let end = (base.0 + tokens.number(), base.1 + tokens.number());
                cubic(&mut current, pos, c1, c2, end, tol);
                ctrl = Some(c2);
                pos = end;
            }
            b'Q' | b'T' => {
                let c = if upper == b'Q' {
                    (base.0 + tokens.number(), base.1 + tokens.number())
                } else {
                    last_quad.map_or(pos, |c| (2.0 * pos.0 - c.0, 2.0 * pos.1 - c.1))
                };
                let end = (base.0 + tokens.number(), base.1 + tokens.number());
                let c1 = (
                    pos.0 + 2.0 / 3.0 * (c.0 - pos.0),
                    pos.1 + 2.0 / 3.0 * (c.1 - pos.1),
                );
                let c2 = (
                    end.0 + 2.0 / 3.0 * (c.0 - end.0),
                    end.1 + 2.0 / 3.0 * (c.1 - end.1),
                );
                cubic(&mut current, pos, c1, c2, end, tol);
                quad = Some(c);
                pos = end;
            }
            b'A' => {
                let rx = tokens.number().abs();
                let ry = tokens.number().abs();
                let rot = tokens.number();
                let large = tokens.flag();
                let sweep = tokens.flag();
                let end = (base.0 + tokens.number(), base.1 + tokens.number());
                arc(&mut current, pos, (rx, ry), rot, large, sweep, end, tol);
                pos = end;
            }
            b'Z' => {
                current.push(start);
                pos = start;
                out.push(std::mem::take(&mut current));
                current.push(start);
            }
            _ => break,
        }
        last_ctrl = ctrl;
        last_quad = quad;
    }
    if current.len() > 1 {
        out.push(current);
    }
    out
}

fn cubic(out: &mut Vec<Point>, p0: Point, c1: Point, c2: Point, p3: Point, tol: f32) {
    let len = dist(p0, c1) + dist(c1, c2) + dist(c2, p3);
    let n = ((len / tol).sqrt().ceil() as usize).clamp(1, 64);
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let a = u * u * u;
        let b = 3.0 * u * u * t;
        let c = 3.0 * u * t * t;
        let d = t * t * t;
        out.push((
            a * p0.0 + b * c1.0 + c * c2.0 + d * p3.0,
            a * p0.1 + b * c1.1 + c * c2.1 + d * p3.1,
        ));
    }
}

/// Arco elíptico SVG (conversión de extremos a centro, SVG 1.1 F.6.5).
#[allow(clippy::too_many_arguments)]
fn arc(
    out: &mut Vec<Point>,
    p0: Point,
    radii: (f32, f32),
    rotation: f32,
    large: bool,
    sweep: bool,
    p1: Point,
    tol: f32,
) {
    let (mut rx, mut ry) = radii;
    if rx == 0.0 || ry == 0.0 || p0 == p1 {
        out.push(p1);
        return;
    }
    let phi = rotation.to_radians();
    let (sin, cos) = phi.sin_cos();
    let dx = (p0.0 - p1.0) / 2.0;
    let dy = (p0.1 - p1.1) / 2.0;
    let x1 = cos * dx + sin * dy;
    let y1 = -sin * dx + cos * dy;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut coef = (num / den).max(0.0).sqrt();
    if large == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1 / ry;
    let cyp = -coef * ry * x1 / rx;
    let cx = cos * cxp - sin * cyp + (p0.0 + p1.0) / 2.0;
    let cy = sin * cxp + cos * cyp + (p0.1 + p1.1) / 2.0;
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let ux = (x1 - cxp) / rx;
    let uy = (y1 - cyp) / ry;
    let vx = (-x1 - cxp) / rx;
    let vy = (-y1 - cyp) / ry;
    let theta = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, vx, vy);
    if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    }
    let r = rx.max(ry);
    let step = 2.0 * (1.0 - tol / r).clamp(-1.0, 1.0).acos();
    let n = ((delta.abs() / step.max(0.01)).ceil() as usize).clamp(2, 128);
    for i in 1..=n {
        let t = theta + delta * i as f32 / n as f32;
        let (s, c) = t.sin_cos();
        let x = rx * c;
        let y = ry * s;
        out.push((cos * x - sin * y + cx, sin * x + cos * y + cy));
    }
}

fn dist(a: Point, b: Point) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todos_los_iconos_se_aplanan() {
        for (name, paths) in ICONS {
            for d in *paths {
                let lines = flatten(d, 0.1);
                assert!(!lines.is_empty(), "{name}: {d}");
                for line in &lines {
                    for &(x, y) in line {
                        assert!(
                            (-1.0..=25.0).contains(&x) && (-1.0..=25.0).contains(&y),
                            "{name} se sale del viewBox: ({x}, {y}) en {d}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn circulo_por_arcos() {
        let lines = flatten("M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0Z", 0.05);
        for &(x, y) in lines.iter().flatten() {
            let r = ((x - 12.0).powi(2) + (y - 12.0).powi(2)).sqrt();
            assert!((r - 3.0).abs() < 0.05, "radio {r}");
        }
    }

    #[test]
    fn banderas_de_arco_pegadas() {
        // `a2 2 0 012 2`: banderas 0 y 1 seguidas del número 2.
        let lines = flatten("M0 0a2 2 0 012 2", 0.05);
        let end = *lines[0].last().unwrap();
        assert!((end.0 - 2.0).abs() < 1e-3 && (end.1 - 2.0).abs() < 1e-3);
    }

    #[test]
    fn trazo_cubre_la_linea() {
        let mut canvas = Canvas::new(48, 48);
        assert!(draw(
            &mut canvas,
            "Minus",
            Rect::new(0.0, 0.0, 48.0, 48.0),
            2.0,
            Color::WHITE
        ));
        assert!(!draw(
            &mut canvas,
            "NoExiste",
            Rect::new(0.0, 0.0, 48.0, 48.0),
            2.0,
            Color::WHITE
        ));
    }
}
