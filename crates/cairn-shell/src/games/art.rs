//! Copias reducidas de las imágenes de cada juego. Las tiendas no dan lo mismo:
//! Steam trae portada vertical, fondo y título; Xbox, un cuadrado y una
//! pantalla de inicio; otras apps, solo su icono. Aquí se completa lo que falta
//! con lo que hay, para que todas las portadas se vean de la misma familia.
use std::path::{Path, PathBuf};

use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};

use super::Art;

const COVER: (u32, u32) = (400, 600);
const HERO: (u32, u32) = (1280, 420);
const LOGO: (u32, u32) = (560, 220);
const ICON: u32 = 256;
/// Versión de las composiciones: al cambiarla se rehacen.
const RECIPE: &str = "2";

fn open(path: &Option<PathBuf>) -> Option<RgbaImage> {
    let path = path.as_ref()?;
    if std::fs::metadata(path).ok()?.len() > 64 * 1024 * 1024 {
        return None;
    }
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let picture = reader.decode().map_err(|e| eprintln!("cairn-games: {}: {e}", path.display())).ok()?;
    (picture.width() > 0 && picture.height() > 0).then(|| picture.to_rgba8())
}

/// Llena `w`×`h` recortando lo que sobra por los lados que hagan falta.
fn fill(src: &RgbaImage, w: u32, h: u32, top: f32) -> RgbaImage {
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let scale = (w as f32 / sw).max(h as f32 / sh);
    let (cw, ch) = ((w as f32 / scale).min(sw), (h as f32 / scale).min(sh));
    let crop = imageops::crop_imm(src, ((sw - cw) / 2.) as u32, ((sh - ch) * top) as u32, (cw as u32).max(1), (ch as u32).max(1)).to_image();
    imageops::resize(&crop, w, h, FilterType::CatmullRom)
}

/// Reduce hasta que quepa; nunca amplía.
fn fit(src: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let scale = (w as f32 / src.width() as f32).min(h as f32 / src.height() as f32).min(1.);
    let size = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    imageops::resize(src, size(src.width()), size(src.height()), FilterType::CatmullRom)
}

/// Fondo desenfocado y opaco del color de la imagen, a `light` de su brillo.
fn backdrop(src: &RgbaImage, w: u32, h: u32, light: f32) -> RgbaImage {
    // Se desenfoca en pequeño: es lo mismo y cuesta cien veces menos.
    let (sw, sh) = ((w / 10).max(8), (h / 10).max(8));
    let mut small = fill(src, sw, sh, 0.5);
    // Los iconos tienen esquinas transparentes: se rellenan con su color medio.
    let mut mean = [0f32; 4];
    for px in small.pixels() {
        let a = f32::from(px[3]);
        for i in 0..3 {
            mean[i] += f32::from(px[i]) * a;
        }
        mean[3] += a;
    }
    let mean = if mean[3] > 0. { [mean[0] / mean[3], mean[1] / mean[3], mean[2] / mean[3]] } else { [90., 90., 140.] };
    for px in small.pixels_mut() {
        let a = f32::from(px[3]) / 255.;
        *px = Rgba([0, 1, 2, 3].map(|i| if i == 3 { 255 } else { ((f32::from(px[i]) * a + mean[i] * (1. - a)) * light) as u8 }));
    }
    imageops::resize(&imageops::blur(&small, 4.), w, h, FilterType::CatmullRom)
}

/// Multiplica la opacidad de cada punto por `keep(x, y)`.
fn fade(picture: &mut RgbaImage, keep: impl Fn(f32, f32) -> f32) {
    for (x, y, px) in picture.enumerate_pixels_mut() {
        px[3] = (f32::from(px[3]) * keep(x as f32 + 0.5, y as f32 + 0.5).clamp(0., 1.)) as u8;
    }
}

fn round(picture: &mut RgbaImage, radius: f32) {
    let (w, h) = (picture.width() as f32, picture.height() as f32);
    fade(picture, |x, y| {
        let (dx, dy) = ((x - w / 2.).abs() - w / 2. + radius, (y - h / 2.).abs() - h / 2. + radius);
        0.5 - (dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius)
    });
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Imagen apaisada o cuadrada fundida en su propio fondo.
fn cover_from(square: &RgbaImage) -> RgbaImage {
    let (w, h) = COVER;
    let mut out = backdrop(square, w, h, 0.8);
    let mut art = imageops::resize(square, w, (square.height() * w / square.width()).max(1), FilterType::CatmullRom);
    let (ah, edge) = (art.height() as f32, 56.);
    if art.height() < h {
        fade(&mut art, |_, y| smooth(y / edge) * smooth((ah - y) / edge));
    }
    imageops::overlay(&mut out, &art, 0, (i64::from(h) - i64::from(art.height())) / 2);
    out
}

fn cover_from_icon(icon: &RgbaImage) -> RgbaImage {
    let (w, h) = COVER;
    let mut out = backdrop(icon, w, h, 0.55);
    let side = 208;
    let icon = fill(icon, side, side, 0.5);
    imageops::overlay(&mut out, &icon, i64::from((w - side) / 2), i64::from((h - side) / 2 - 24));
    out
}

/// Fondo para una imagen que ya lleva el título: nítida a la derecha y fundida
/// hacia la izquierda, donde va el texto.
fn hero_from(splash: &RgbaImage) -> RgbaImage {
    let (w, h) = HERO;
    // El fondo continúa el borde izquierdo de la imagen.
    let edge = imageops::crop_imm(splash, 0, 0, (splash.width() / 14).max(1), splash.height()).to_image();
    let mut out = backdrop(&edge, w, h, 1.);
    let aw = (splash.width() * h / splash.height()).clamp(1, w);
    let mut art = fill(splash, aw, h, 0.5);
    let edge = aw as f32 * 0.3;
    fade(&mut art, |x, _| smooth(x / edge));
    imageops::overlay(&mut out, &art, i64::from(w - aw), 0);
    out
}

fn compose(art: &Art) -> [(&'static str, Option<RgbaImage>); 4] {
    let (cover, square, splash, hero, logo, icon) =
        (open(&art.cover), open(&art.square), open(&art.splash), open(&art.hero), open(&art.logo), open(&art.icon));
    let wide = splash.as_ref().or(square.as_ref());
    let tall = match (&cover, &square, wide, &icon) {
        (Some(c), ..) => Some(if c.width() >= COVER.0 { fill(c, COVER.0, COVER.1, 0.5) } else { fill(c, c.width(), c.width() * 3 / 2, 0.5) }),
        (_, Some(s), ..) | (_, None, Some(s), _) => Some(cover_from(s)),
        (.., Some(i)) => Some(cover_from_icon(i)),
        _ => None,
    };
    let back = match (&hero, wide, &tall) {
        (Some(p), ..) => Some(fill(p, HERO.0.min(p.width()), HERO.0.min(p.width()) * HERO.1 / HERO.0, 0.35)),
        (_, Some(p), _) => Some(hero_from(p)),
        (.., Some(p)) => Some(backdrop(p, HERO.0 / 2, HERO.1 / 2, 0.7)),
        _ => None,
    };
    let small = match (icon.filter(|i| i.width() >= 96), &square, &tall) {
        (Some(i), ..) => Some(fit(&i, ICON, ICON)),
        (_, Some(s), _) => Some((s, 0.5)).map(tile),
        // De una portada, la parte de arriba: abajo suele estar el título.
        (.., Some(c)) => Some((c, 0.25)).map(tile),
        _ => None,
    };
    [("cover", tall), ("hero", back), ("logo", logo.map(|l| fit(&l, LOGO.0, LOGO.1))), ("icon", small)]
}

/// Icono cuadrado de esquinas redondas, con el aire que llevan los demás.
fn tile((src, top): (&RgbaImage, f32)) -> RgbaImage {
    let side = ICON * 7 / 8;
    let mut tile = fill(src, side, side, top);
    round(&mut tile, side as f32 * 0.22);
    let mut out = RgbaImage::new(ICON, ICON);
    imageops::replace(&mut out, &tile, i64::from((ICON - side) / 2), i64::from((ICON - side) / 2));
    out
}

fn file_name(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}

/// Prepara las copias de un juego; si las imágenes no cambiaron, usa las que hay.
pub fn store(art: &Art, id: &str, cache: &Path) -> Art {
    let base = file_name(id);
    let file = |kind: &str| cache.join(format!("{base}@{kind}.png"));
    let list = cache.join(format!("{base}@from"));
    let mut from = String::from(RECIPE);
    for path in [&art.cover, &art.square, &art.splash, &art.hero, &art.logo, &art.icon] {
        match path {
            Some(p) => from.push_str(&format!("\n{} {}", super::modified(p), p.display())),
            None => from.push_str("\n-"),
        }
    }
    if std::fs::read_to_string(&list).ok().as_ref() != Some(&from) {
        for (kind, picture) in compose(art) {
            let (path, tmp) = (file(kind), cache.join(format!("{base}@{kind}.tmp")));
            let done = picture.is_some_and(|p| {
                let saved = p.save_with_format(&tmp, image::ImageFormat::Png).map_err(|e| e.to_string());
                saved.and_then(|()| std::fs::rename(&tmp, &path).map_err(|e| e.to_string())).map_err(|e| eprintln!("cairn-games: {}: {e}", path.display())).is_ok()
            });
            if !done {
                let _ = std::fs::remove_file(&path);
            }
        }
        let _ = std::fs::write(&list, &from);
    }
    let ready = |kind| Some(file(kind)).filter(|p| p.is_file());
    Art { cover: ready("cover"), hero: ready("hero"), logo: ready("logo"), icon: ready("icon"), ..Art::default() }
}

/// Borra las imágenes de los juegos que ya no están.
pub fn forget_others(ids: &[&str], cache: &Path) {
    let keep: Vec<String> = ids.iter().map(|i| file_name(i)).collect();
    for e in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.rsplit_once('@').is_some_and(|(id, _)| !keep.iter().any(|k| k == id)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
