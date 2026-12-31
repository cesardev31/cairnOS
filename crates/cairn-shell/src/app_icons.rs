//! Iconos propios de las apps de terceros (Brave, …): el dock, el lanzador y
//! las vistas previas los dibujan en lugar del mosaico Cairn de color.
//!
//! Las apps del sistema (Terminal, Archivos, Fotos…) conservan su mosaico con
//! glifo lucide. Para el resto se usa la clave `Icon=` de su entrada de
//! escritorio, resuelta en el tema `hicolor` de cada directorio de datos XDG
//! (y en `pixmaps`). Solo se leen PNG: un icono únicamente SVG cae al mosaico
//! con la inicial.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::paint::Canvas;

/// Ids de dock con mosaico propio de Cairn. El Navegador no está: es Brave y
/// lleva el icono de Brave.
pub const NATIVE: [&str; 11] = [
    "archivos", "terminal", "instalar", "fotos", "notas", "calculadora", "juegos", "monitor", "tienda",
    "ajustes", crate::dock::LAUNCHER_ID,
];

/// Cada cuánto se vuelve a buscar un icono que faltaba.
const RETRY: std::time::Duration = std::time::Duration::from_secs(10);

/// Tamaños buscados en `hicolor`, de mayor a menor (se reduce mejor que se amplía).
const SIZES: [u32; 10] = [512, 256, 192, 128, 96, 64, 48, 32, 24, 16];

#[derive(Default)]
struct Registry {
    /// Id de dock → nombre o ruta del icono (`Icon=`).
    names: HashMap<String, String>,
    /// Icono decodificado por nombre. Si no había PNG utilizable se guarda
    /// cuándo se miró: puede llegar después (el índice de Flathub, una app que
    /// termina de instalarse) y se vuelve a buscar pasado `RETRY`.
    images: HashMap<String, Result<Canvas, std::time::Instant>>,
    /// Los últimos tamaños pedidos de cada uno: reducirlos en cada cuadro se notaba.
    sized: HashMap<String, Vec<(u32, Canvas)>>,
}

/// Tamaños que se recuerdan de cada icono (dock, caja de apps, barra, títulos).
const SIZED: usize = 5;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
/// Lado con el que se guarda un icono: nada lo dibuja mayor, y a 512 px ocupa 4 MB.
const KEPT: usize = 256;

/// Los que un hilo ya abrió, a la espera de que alguien los pida.
static OPENED: std::sync::Mutex<Vec<(String, Option<Canvas>)>> = std::sync::Mutex::new(Vec::new());

/// Abre en segundo plano los iconos registrados que falten, para que la primera vez que
/// se dibujen (al abrir la caja de apps) ya estén.
pub fn warm() {
    let missing: Vec<String> = REGISTRY.with(|r| {
        let r = r.borrow();
        r.names.values().filter(|n| !r.images.contains_key(*n)).cloned().collect()
    });
    if missing.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for name in missing {
            let image = load(&name);
            OPENED.lock().unwrap_or_else(|e| e.into_inner()).push((name, image));
        }
    });
}

impl Registry {
    fn take_opened(&mut self) {
        let opened = std::mem::take(&mut *OPENED.lock().unwrap_or_else(|e| e.into_inner()));
        for (name, image) in opened {
            self.images.entry(name).or_insert_with(|| image.ok_or_else(std::time::Instant::now));
        }
    }
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

/// Asocia el id de dock `id` con su icono `icon`. Las apps nativas se ignoran.
pub fn register(id: &str, icon: &str) {
    if NATIVE.contains(&id) || icon.is_empty() {
        return;
    }
    REGISTRY.with(|r| {
        r.borrow_mut().names.entry(id.to_string()).or_insert_with(|| icon.to_string());
    });
}

/// Registra los iconos del catálogo de apps.
pub fn register_catalog(catalog: &[crate::apps::AppEntry]) {
    for app in catalog {
        if let Some(icon) = &app.icon {
            register(&app.id, icon);
        }
    }
}

/// Icono de `id` reducido a `size` px de lado, si la app tiene uno propio.
pub fn image(id: &str, size: u32) -> Option<Canvas> {
    if size == 0 {
        return None;
    }
    REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        let name = r.names.get(id)?.clone();
        if let Some((_, ready)) = r.sized.get(&name).and_then(|all| all.iter().find(|(s, _)| *s == size)) {
            return Some(ready.clone());
        }
        r.take_opened();
        let stale = matches!(r.images.get(&name), Some(Err(when)) if when.elapsed() >= RETRY);
        if stale || !r.images.contains_key(&name) {
            let found = load(&name).ok_or_else(std::time::Instant::now);
            r.images.insert(name.clone(), found);
        }
        let source = r.images.get(&name)?.as_ref().ok()?;
        let shown = scale(source, size as usize, size as usize);
        let sizes = r.sized.entry(name).or_default();
        if sizes.len() == SIZED {
            sizes.remove(0);
        }
        sizes.push((size, shown.clone()));
        Some(shown)
    })
}

/// Ruta del PNG de `icon`: ruta absoluta o búsqueda en `hicolor` y `pixmaps`.
pub fn resolve(icon: &str, data_dirs: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(icon);
    if path.is_absolute() {
        return (path.extension().is_some_and(|e| e == "png") && path.is_file()).then(|| path.to_path_buf());
    }
    for dir in data_dirs {
        for size in SIZES {
            let candidate = dir.join(format!("icons/hicolor/{size}x{size}/apps/{icon}.png"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    data_dirs
        .iter()
        .map(|dir| dir.join(format!("pixmaps/{icon}.png")))
        .find(|p| p.is_file())
}

/// Icono que publica Flathub en su índice: muchas apps solo llevan dentro un SVG.
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn published(icon: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let path = Path::new(&home).join(".local/share/flatpak/appstream/flathub/x86_64/active/icons/128x128").join(format!("{icon}.png"));
    (!icon.contains('/') && path.is_file()).then_some(path)
}

/// PNG de `icon` en el sistema o, si no hay, el que publica Flathub.
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub fn find(icon: &str, data_dirs: &[PathBuf]) -> Option<PathBuf> {
    resolve(icon, data_dirs).or_else(|| published(icon))
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn load(icon: &str) -> Option<Canvas> {
    let path = find(icon, &crate::apps::data_dirs())?;
    let image = decode_png(&std::fs::read(path).ok()?)?;
    let side = image.width.max(image.height);
    if side <= KEPT {
        return Some(image);
    }
    let fit = |n: usize| (n * KEPT / side).max(1);
    Some(scale(&image, fit(image.width), fit(image.height)))
}

#[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
fn load(_icon: &str) -> Option<Canvas> {
    None
}

/// PNG (cualquier tipo de color, 8 o 16 bits) a lienzo premultiplicado.
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub fn decode_png(bytes: &[u8]) -> Option<Canvas> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    let mut canvas = Canvas::new(w, h);
    for y in 0..h {
        let row = &buffer[y * info.line_size..];
        for x in 0..w {
            let px = &row[x * channels..x * channels + channels];
            let (r, g, b, a) = match channels {
                1 => (px[0], px[0], px[0], 255),
                2 => (px[0], px[0], px[0], px[1]),
                3 => (px[0], px[1], px[2], 255),
                _ => (px[0], px[1], px[2], px[3]),
            };
            let a = a as f32 / 255.0;
            canvas.data[y * w + x] = [b as f32 / 255.0 * a, g as f32 / 255.0 * a, r as f32 / 255.0 * a, a];
        }
    }
    Some(canvas)
}

/// Reescala un lienzo premultiplicado: media por área al reducir, bilineal al ampliar.
pub fn scale(src: &Canvas, w: usize, h: usize) -> Canvas {
    let mut out = Canvas::new(w, h);
    if src.width == 0 || src.height == 0 || w == 0 || h == 0 {
        return out;
    }
    let (sx, sy) = (src.width as f32 / w as f32, src.height as f32 / h as f32);
    for y in 0..h {
        for x in 0..w {
            out.data[y * w + x] = if sx > 1.0 || sy > 1.0 {
                area(src, x as f32 * sx, y as f32 * sy, sx.max(1.0), sy.max(1.0))
            } else {
                bilinear(src, (x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5)
            };
        }
    }
    out
}

fn area(src: &Canvas, x0: f32, y0: f32, fw: f32, fh: f32) -> [f32; 4] {
    let mut sum = [0.0f32; 4];
    let mut total = 0.0;
    let (x1, y1) = (x0 + fw, y0 + fh);
    for y in y0.floor() as usize..(y1.ceil() as usize).min(src.height) {
        let wy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).max(0.0);
        for x in x0.floor() as usize..(x1.ceil() as usize).min(src.width) {
            let wx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).max(0.0);
            let weight = wx * wy;
            let px = src.data[y * src.width + x];
            for i in 0..4 {
                sum[i] += px[i] * weight;
            }
            total += weight;
        }
    }
    if total > 0.0 { sum.map(|v| v / total) } else { sum }
}

fn bilinear(src: &Canvas, x: f32, y: f32) -> [f32; 4] {
    let x = x.clamp(0.0, (src.width - 1) as f32);
    let y = y.clamp(0.0, (src.height - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(src.width - 1), (y0 + 1).min(src.height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |x: usize, y: usize| src.data[y * src.width + x];
    let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bottom = c[i] + (d[i] - c[i]) * fx;
        top + (bottom - top) * fy
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busca_el_mayor_png_de_hicolor_y_pixmaps() {
        let root = std::env::temp_dir().join(format!("cairn-icons-{}", std::process::id()));
        let share = root.join("share");
        for size in ["48x48", "128x128"] {
            let dir = share.join(format!("icons/hicolor/{size}/apps"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("brave-browser.png"), b"x").unwrap();
        }
        std::fs::create_dir_all(share.join("pixmaps")).unwrap();
        std::fs::write(share.join("pixmaps/vieja.png"), b"x").unwrap();
        let dirs = vec![share.clone()];
        assert_eq!(
            resolve("brave-browser", &dirs),
            Some(share.join("icons/hicolor/128x128/apps/brave-browser.png"))
        );
        assert_eq!(resolve("vieja", &dirs), Some(share.join("pixmaps/vieja.png")));
        assert_eq!(resolve("no-existe", &dirs), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn las_apps_nativas_no_cambian_de_icono() {
        register("terminal", "foot");
        register("navegador-prueba", "no-existe");
        assert!(image("terminal", 48).is_none());
        // Registrada pero sin PNG: mosaico de siempre.
        assert!(image("navegador-prueba", 48).is_none());
    }

    #[test]
    fn reescalar_conserva_color_y_transparencia() {
        let mut src = Canvas::new(4, 4);
        for (i, px) in src.data.iter_mut().enumerate() {
            *px = if i % 4 < 2 { [0.0, 0.0, 1.0, 1.0] } else { [0.0; 4] };
        }
        let half = scale(&src, 2, 2);
        assert_eq!(half.data[0], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(half.data[1], [0.0; 4]);
        let double = scale(&src, 8, 8);
        assert_eq!(double.data[0], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(double.data[7], [0.0; 4]);
    }

    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    #[test]
    fn decodifica_png_rgba_premultiplicado() {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        }
        let canvas = decode_png(&bytes).unwrap();
        assert_eq!(canvas.data[0], [0.0, 0.0, 1.0, 1.0]);
        let half = 128.0 / 255.0;
        assert!((canvas.data[1][0] - half).abs() < 1e-6 && (canvas.data[1][3] - half).abs() < 1e-6);
    }
}
