//! Recorte de pantalla (Super + Mayús + S): el compositor congela la pantalla
//! en un PNG temporal y aquí se elige qué guardar, como Recortes de Windows:
//! - arrastrar marca una zona;
//! - un clic sin arrastrar toma la ventana bajo el puntero;
//! - Intro toma la pantalla completa; Esc cancela.
//!
//! El resultado se guarda en «Imágenes/Capturas de pantalla» y se pone en el
//! portapapeles como `image/png`.

use std::path::{Path, PathBuf};

use crate::desktop_render::{TextPainter, TextStyle};
use crate::i18n::tr;
use crate::paint::{Canvas, Color, Rect};

/// Pantalla congelada que deja el compositor.
pub fn frozen_path() -> Option<PathBuf> {
    crate::hotkeys::snip_path()
}

/// Carpeta de imágenes de `user-dirs.dirs` (o `~/Imágenes`), sin salir de `home`.
pub fn pictures_dir(home: &Path, dirs: &str) -> PathBuf {
    dirs.lines()
        .filter_map(|l| l.strip_prefix("XDG_PICTURES_DIR="))
        .filter_map(|v| v.trim().trim_matches('"').strip_prefix("$HOME/").map(|r| home.join(r)))
        .find(|p| p.starts_with(home) && !p.components().any(|c| matches!(c, std::path::Component::ParentDir)))
        .unwrap_or_else(|| home.join("Imágenes"))
}

/// Ruta libre «Capturas de pantalla/Captura de pantalla AAAA-MM-DD HH-MM-SS.png».
pub fn screenshot_path() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let dirs = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let folder = pictures_dir(&home, &dirs).join("Capturas de pantalla");
    std::fs::create_dir_all(&folder).ok()?;
    let t = crate::clock::local_time();
    let stem = format!(
        "Captura de pantalla {:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    );
    (0..100)
        .map(|n| folder.join(if n == 0 { format!("{stem}.png") } else { format!("{stem} ({n}).png") }))
        .find(|p| !p.exists())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Region(Rect),
    Window(Rect),
    Screen,
}

pub struct Snip {
    /// Pantalla congelada en RGBA (sin premultiplicar, opaca).
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
    /// La misma imagen lista para pintar.
    frozen: Canvas,
    /// Ventanas visibles (en coordenadas de la salida), de la de arriba a la de abajo.
    pub windows: Vec<Rect>,
    /// Inicio del arrastre y posición actual del puntero.
    pub press: Option<(f32, f32)>,
    pub pointer: (f32, f32),
}

/// Menos que esto entre pulsar y soltar es un clic, no una zona.
const DRAG: f32 = 6.0;

impl Snip {
    pub fn load(path: &Path, windows: Vec<Rect>) -> Result<Self, String> {
        let picture = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let rgba = picture.into_raw();
        let mut frozen = Canvas::new(width, height);
        for (px, c) in frozen.data.iter_mut().zip(rgba.chunks_exact(4)) {
            *px = [c[2] as f32 / 255.0, c[1] as f32 / 255.0, c[0] as f32 / 255.0, 1.0];
        }
        Ok(Self { rgba, width, height, frozen, windows, press: None, pointer: (0.0, 0.0) })
    }

    /// Zona que se está marcando, si el arrastre ya pasó de un clic.
    pub fn dragged(&self) -> Option<Rect> {
        let (x0, y0) = self.press?;
        let (x1, y1) = self.pointer;
        if (x1 - x0).abs() < DRAG && (y1 - y0).abs() < DRAG {
            return None;
        }
        Some(Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()))
    }

    /// Ventana bajo el puntero (la de más arriba).
    pub fn window_at(&self, x: f32, y: f32) -> Option<Rect> {
        self.windows.iter().copied().find(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
    }

    /// Lo que se tomaría ahora mismo: la zona arrastrada o la ventana señalada.
    pub fn highlighted(&self) -> Option<Rect> {
        self.dragged().or_else(|| self.window_at(self.pointer.0, self.pointer.1))
    }

    /// Al soltar el botón: qué se eligió.
    pub fn release(&mut self) -> Option<Choice> {
        let choice = match self.dragged() {
            Some(r) => Some(Choice::Region(r)),
            None => self.window_at(self.pointer.0, self.pointer.1).map(Choice::Window).or(Some(Choice::Screen)),
        };
        self.press = None;
        choice
    }

    /// PNG del recorte elegido (`scale`: píxeles de la imagen por unidad de la salida).
    pub fn crop_png(&self, choice: Choice, scale: f32) -> Result<(Vec<u8>, (u32, u32)), String> {
        let full = Rect::new(0.0, 0.0, self.width as f32, self.height as f32);
        let r = match choice {
            Choice::Screen => full,
            Choice::Region(r) | Choice::Window(r) => Rect::new(r.x * scale, r.y * scale, r.w * scale, r.h * scale),
        };
        let x0 = (r.x.round().max(0.0) as usize).min(self.width);
        let y0 = (r.y.round().max(0.0) as usize).min(self.height);
        let x1 = ((r.x + r.w).round().max(0.0) as usize).min(self.width);
        let y1 = ((r.y + r.h).round().max(0.0) as usize).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return Err("recorte vacío".into());
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut out = Vec::with_capacity(w * h * 4);
        for y in y0..y1 {
            out.extend_from_slice(&self.rgba[(y * self.width + x0) * 4..(y * self.width + x1) * 4]);
        }
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(&out).map_err(|e| e.to_string())?;
        }
        Ok((png, (w as u32, h as u32)))
    }

    /// Pinta la pantalla congelada, oscurecida salvo lo que se tomaría.
    pub fn draw(&self, canvas: &mut Canvas, accent: Color, text: &mut dyn TextPainter) {
        let (cw, ch) = (canvas.width as f32, canvas.height as f32);
        if (self.width, self.height) == (canvas.width, canvas.height) {
            canvas.data.copy_from_slice(&self.frozen.data);
        } else {
            canvas.data.fill([0.0, 0.0, 0.0, 1.0]);
            canvas.draw_canvas_scaled(&self.frozen, Rect::new(0.0, 0.0, cw, ch), 1.0);
        }
        let dim = Color::BLACK.with_alpha(0.45);
        match self.highlighted() {
            Some(r) => {
                let r = Rect::new(r.x.max(0.0), r.y.max(0.0), r.w.min(cw - r.x.max(0.0)), r.h.min(ch - r.y.max(0.0)));
                canvas.fill_rect(Rect::new(0.0, 0.0, cw, r.y), dim);
                canvas.fill_rect(Rect::new(0.0, r.y + r.h, cw, ch - r.y - r.h), dim);
                canvas.fill_rect(Rect::new(0.0, r.y, r.x, r.h), dim);
                canvas.fill_rect(Rect::new(r.x + r.w, r.y, cw - r.x - r.w, r.h), dim);
                canvas.stroke_rounded(r, 2.0, 2.0, accent);
                let s = TextStyle { size_px: 12.5, weight: 600.0, display: false, color: Color::WHITE };
                let label = format!("{} × {}", r.w.round(), r.h.round());
                let tw = text.measure(&label, s);
                let ly = if r.y > 30.0 { r.y - 26.0 } else { r.y + r.h + 6.0 };
                let pill = Rect::new(r.x, ly.min(ch - 22.0), tw + 16.0, 20.0);
                canvas.fill_rounded(pill, 10.0, Color::hex(0x16182e).with_alpha(0.9));
                text.draw(canvas, pill.x + 8.0, pill.y + 14.5, &label, s);
            }
            None => canvas.fill_rect(Rect::new(0.0, 0.0, cw, ch), dim),
        }
        let s = TextStyle { size_px: 13.5, weight: 500.0, display: false, color: Color::WHITE };
        let hint = tr("Arrastra para elegir una zona · clic en una ventana · Intro: pantalla completa · Esc: cancelar");
        let tw = text.measure(hint, s);
        let bar = Rect::new((cw - tw) * 0.5 - 18.0, 18.0, tw + 36.0, 36.0);
        canvas.fill_rounded(bar, 18.0, Color::hex(0x16182e).with_alpha(0.92));
        canvas.stroke_rounded(bar, 18.0, 1.0, Color::WHITE.with_alpha(0.14));
        text.draw(canvas, bar.x + 18.0, bar.y + 23.0, hint, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snip() -> Snip {
        let (width, height) = (200usize, 100usize);
        let mut rgba = vec![0u8; width * height * 4];
        for y in 0..height {
            for x in 0..width {
                rgba[(y * width + x) * 4..][..4].copy_from_slice(&[x as u8, y as u8, 7, 255]);
            }
        }
        Snip {
            frozen: Canvas::new(width, height),
            rgba,
            width,
            height,
            windows: vec![Rect::new(10.0, 10.0, 50.0, 40.0), Rect::new(0.0, 0.0, 150.0, 90.0)],
            press: None,
            pointer: (0.0, 0.0),
        }
    }

    #[test]
    fn clic_toma_la_ventana_y_arrastre_la_zona() {
        let mut s = snip();
        s.press = Some((20.0, 20.0));
        s.pointer = (22.0, 21.0);
        assert_eq!(s.release(), Some(Choice::Window(Rect::new(10.0, 10.0, 50.0, 40.0))));
        s.press = Some((120.0, 60.0));
        s.pointer = (100.0, 30.0);
        assert_eq!(s.release(), Some(Choice::Region(Rect::new(100.0, 30.0, 20.0, 30.0))));
        // Fuera de toda ventana, un clic toma la pantalla.
        s.press = Some((190.0, 95.0));
        s.pointer = (190.0, 95.0);
        assert_eq!(s.release(), Some(Choice::Screen));
    }

    #[test]
    fn recorta_los_pixeles_exactos() {
        let s = snip();
        let (png, size) = s.crop_png(Choice::Region(Rect::new(100.0, 30.0, 20.0, 30.0)), 1.0).unwrap();
        assert_eq!(size, (20, 30));
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut buf).unwrap();
        assert_eq!(&buf[..4], &[100, 30, 7, 255]);
        // Fuera de la pantalla se recorta al borde.
        let (_, size) = s.crop_png(Choice::Region(Rect::new(190.0, 90.0, 50.0, 50.0)), 1.0).unwrap();
        assert_eq!(size, (10, 10));
        assert_eq!(s.crop_png(Choice::Screen, 1.0).unwrap().1, (200, 100));
    }

    #[test]
    fn carpeta_de_imagenes_de_user_dirs() {
        let home = Path::new("/home/a");
        assert_eq!(pictures_dir(home, "XDG_PICTURES_DIR=\"$HOME/Fotos\"\n"), PathBuf::from("/home/a/Fotos"));
        assert_eq!(pictures_dir(home, "XDG_PICTURES_DIR=\"$HOME/../x\"\n"), PathBuf::from("/home/a/Imágenes"));
    }
}
