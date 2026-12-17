//! Fondos personales. Solo el escritorio mantiene un reproductor GIF.
use crate::{
    i18n::tr,
    paint::{Canvas, Rect},
    preferences,
};
use image::{AnimationDecoder, ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use std::{
    cell::RefCell,
    fs,
    io::{Cursor, Read},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    time::{Duration, Instant},
};

fn path() -> Option<PathBuf> {
    Some(preferences::path()?.with_file_name("wallpaper"))
}
pub fn available() -> bool {
    path().is_some_and(|p| p.is_file())
}
pub fn gif() -> bool {
    let mut sig = [0; 6];
    path()
        .and_then(|p| fs::File::open(p).ok())
        .is_some_and(|mut f| f.read_exact(&mut sig).is_ok() && sig.starts_with(b"GIF"))
}
fn decode(bytes: &[u8]) -> Option<RgbaImage> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let gif = reader.format() == Some(ImageFormat::Gif);
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || w.max(h) > 32768
        || w.max(h) > 128 * w.min(h)
        || w * h > if gif { 8_400_000 } else { 40_000_000 }
        || decoder.total_bytes() > 200_000_000
    {
        return None;
    }
    let orientation = decoder.orientation().ok()?;
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    Some(image.into_rgba8())
}

const LIMIT: u64 = 64 * 1024 * 1024;
fn read(file: PathBuf) -> Option<Vec<u8>> {
    let file = fs::File::open(file).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= LIMIT).then_some(bytes)
}

pub(crate) fn load_image(source: PathBuf) -> Option<RgbaImage> {
    decode(&read(source)?)
}

pub fn choose() -> Option<bool> {
    Some(import(choose_file()?).is_some())
}

pub(crate) fn choose_file() -> Option<PathBuf> {
    let out = crate::launch::localized("cairn-dialog")
        .args([
            "open",
            "--title",
            tr("Elegir imagen…"),
            "--accept",
            tr("Elegir"),
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let name = out
        .stdout
        .split(|b| *b == 0)
        .nth(1)
        .filter(|v| !v.is_empty())?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(name)))
}

fn import(source: PathBuf) -> Option<()> {
    let bytes = read(source)?;
    decode(&bytes)?;
    let dest = path()?;
    fs::create_dir_all(dest.parent()?).ok()?;
    let tmp = dest.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, bytes).ok()?;
    fs::rename(tmp, dest).ok()
}

/// Acción de Archivos. Conserva el encuadre elegido y no activa el movimiento.
pub fn set_from_file(source: PathBuf) -> std::io::Result<()> {
    import(source).ok_or_else(|| std::io::Error::other(tr("No se pudo cargar la imagen")))?;
    let mut prefs = preferences::load().unwrap_or_default();
    if prefs.wallpaper != "custom-fit" {
        prefs.wallpaper = "custom-cover".into();
    }
    preferences::save(&prefs)
}

fn paint(c: &mut Canvas, image: RgbaImage, fit: bool) {
    let (w, h) = image.dimensions();
    let (x, y) = (c.width as f32 / w as f32, c.height as f32 / h as f32);
    let scale = if fit { x.min(y) } else { x.max(y) };
    let (dw, dh) = ((w as f32 * scale).round(), (h as f32 * scale).round());
    // Reduce antes de convertir a los cuatro canales flotantes del lienzo.
    let image = if scale < 0.75 {
        image::imageops::thumbnail(&image, dw.max(1.) as u32, dh.max(1.) as u32)
    } else {
        image
    };
    let mut src = Canvas::new(image.width() as usize, image.height() as usize);
    for (dst, p) in src.data.iter_mut().zip(image.pixels()) {
        let a = p[3] as f32 / 255.;
        let f = a / 255.;
        *dst = [p[2] as f32 * f, p[1] as f32 * f, p[0] as f32 * f, a];
    }
    c.data.fill([0.11, 0.06, 0.05, 1.]);
    c.draw_canvas_scaled(
        &src,
        Rect::new(
            (c.width as f32 - dw) / 2.,
            (c.height as f32 - dh) / 2.,
            dw,
            dh,
        ),
        1.,
    );
}
pub fn draw(c: &mut Canvas, id: &str) {
    if id.starts_with("custom-")
        && let Some(img) = path().and_then(read).and_then(|b| decode(&b))
    {
        paint(c, img, id == "custom-fit");
    } else {
        crate::desktop_render::draw_wallpaper(c, crate::desktop_render::wallpaper(id))
    }
}

struct Player {
    frames: image::Frames<'static>,
    next: Instant,
}
thread_local! {static PLAYER:RefCell<Option<Player>>=const{RefCell::new(None)};}
pub fn reset() {
    PLAYER.set(None)
}
pub fn delay() -> Option<Duration> {
    PLAYER.with_borrow(|p| {
        p.as_ref()
            .map(|p| p.next.saturating_duration_since(Instant::now()))
    })
}
fn start() -> Option<Player> {
    frames(read(path()?)?)
}

fn frames(bytes: Vec<u8>) -> Option<Player> {
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    if w.saturating_mul(h) > 8_400_000 {
        return None;
    }
    Some(Player {
        frames: decoder.into_frames(),
        next: Instant::now(),
    })
}
pub fn desktop(c: &mut Canvas) {
    let prefs = preferences::cached().1.unwrap_or_default();
    if prefs.wallpaper == "custom-play"
        && !prefs.reduced_motion
        && PLAYER
            .with_borrow_mut(|slot| {
                let mut player = slot.take().or_else(start)?;
                let frame = match player.frames.next() {
                    Some(f) => f.ok()?,
                    None => {
                        player = start()?;
                        player.frames.next()?.ok()?
                    }
                };
                let delay = Duration::from(frame.delay()).max(Duration::from_millis(80));
                paint(c, frame.into_buffer(), false);
                player.next = Instant::now() + delay;
                *slot = Some(player);
                Some(())
            })
            .is_some()
    {
        return;
    }
    reset();
    draw(c, &prefs.wallpaper);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scales_without_distortion() {
        for (w, h) in [(8, 4), (4, 8), (1, 2), (2, 1)] {
            let mut c = Canvas::new(w, h);
            let img = RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
            paint(&mut c, img.clone(), false);
            assert!(c.data.iter().all(|p| p[2] == 1.));
            paint(&mut c, img, true);
            assert_eq!(
                c.data.iter().filter(|p| p[2] == 1.).count(),
                w.min(h).pow(2)
            );
        }
    }
    #[test]
    fn personal_modes_roundtrip() {
        for mode in ["custom-cover", "custom-fit", "custom-play"] {
            let p = preferences::parse(&format!("wallpaper={mode}\n"));
            assert_eq!(preferences::parse(&preferences::render(&p)).wallpaper, mode);
        }
    }

    #[test]
    fn gif_static_and_animated() {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            for red in [0, 255] {
                encoder
                    .encode_frame(image::Frame::new(RgbaImage::from_pixel(
                        4,
                        4,
                        image::Rgba([red, 0, 0, 255]),
                    )))
                    .unwrap();
            }
        }
        assert_eq!(decode(&bytes).unwrap()[(0, 0)][0], 0);
        let mut stream = frames(bytes).unwrap().frames;
        for red in [0, 255] {
            assert_eq!(stream.next().unwrap().unwrap().buffer()[(0, 0)][0], red);
        }
        assert!(stream.next().is_none());
    }
    #[test]
    fn rejects_broken() {
        assert!(decode(b"GIF89a").is_none())
    }
}
