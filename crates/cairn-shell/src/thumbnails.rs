//! Servicio de miniaturas (`org.freedesktop.thumbnails.Thumbnailer1`, la
//! interfaz de tumbler) en el bus de sesión. Archivos (Thunar) le pide la
//! vista previa de las imágenes y la lee de `~/.cache/thumbnails/<tamaño>/`
//! según la especificación de miniaturas de freedesktop: PNG con el nombre
//! MD5 de la URI y las claves `Thumb::URI` y `Thumb::MTime`.
//!
//! Corre en hilos propios del escritorio: uno atiende el bus y otro decodifica.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Mutex;

use zbus::interface;

const PATH: &str = "/org/freedesktop/thumbnails/Thumbnailer1";
const IFACE: &str = "org.freedesktop.thumbnails.Thumbnailer1";
const NAME: &str = "org.freedesktop.thumbnails.Thumbnailer1";

/// Tipos que sabe leer (los formatos del crate `image` compilados).
pub const MIME_TYPES: [&str; 8] =
    ["image/png", "image/jpeg", "image/pjpeg", "image/gif", "image/webp", "image/bmp", "image/x-bmp", "image/x-ms-bmp"];

/// Las imágenes más grandes se dejan con su icono: decodificarlas cuesta más
/// que lo que aporta la vista previa.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

static CONNECTION: OnceLock<zbus::Connection> = OnceLock::new();

/// Lado máximo de cada tamaño de la especificación.
pub fn flavor_size(flavor: &str) -> Option<u32> {
    match flavor {
        "normal" => Some(128),
        "large" => Some(256),
        "x-large" => Some(512),
        "xx-large" => Some(1024),
        _ => None,
    }
}

struct Job {
    handle: u32,
    uris: Vec<String>,
    flavor: String,
}

struct Service {
    next: AtomicU32,
    jobs: Mutex<Sender<Job>>,
}

#[interface(name = "org.freedesktop.thumbnails.Thumbnailer1")]
impl Service {
    fn queue(&self, uris: Vec<String>, _mime_types: Vec<String>, flavor: String, _scheduler: String, _handle_to_unqueue: u32) -> u32 {
        let handle = self.next.fetch_add(1, Ordering::Relaxed);
        let _ = self.jobs.lock().map(|tx| tx.send(Job { handle, uris, flavor }));
        handle
    }

    /// Las miniaturas se hacen en orden y rápido; no se retiran a medias.
    fn dequeue(&self, _handle: u32) {}

    fn get_supported(&self) -> (Vec<String>, Vec<String>) {
        (MIME_TYPES.iter().map(|_| "file".to_string()).collect(), MIME_TYPES.iter().map(|m| m.to_string()).collect())
    }

    fn get_schedulers(&self) -> Vec<String> {
        vec!["default".into(), "foreground".into(), "background".into()]
    }

    fn get_flavors(&self) -> Vec<String> {
        ["normal", "large", "x-large", "xx-large"].map(String::from).to_vec()
    }
}

macro_rules! emit {
    ($signal:expr, $body:expr) => {
        if let Some(connection) = CONNECTION.get() {
            let _ = zbus::block_on(connection.emit_signal(None::<()>, PATH, IFACE, $signal, $body));
        }
    };
}

fn work(jobs: Receiver<Job>, cache: PathBuf) {
    for job in jobs {
        emit!("Started", &job.handle);
        let Some(size) = flavor_size(&job.flavor) else {
            emit!("Error", &(job.handle, job.uris.clone(), 0i32, format!("Tamaño desconocido: {}", job.flavor)));
            emit!("Finished", &job.handle);
            continue;
        };
        let mut ready = Vec::new();
        let mut failed = Vec::new();
        for uri in job.uris {
            match make(&uri, size, &cache.join(&job.flavor)) {
                Ok(()) => ready.push(uri),
                Err(error) => failed.push((uri, error)),
            }
        }
        if !ready.is_empty() {
            emit!("Ready", &(job.handle, ready));
        }
        for (uri, error) in failed {
            emit!("Error", &(job.handle, vec![uri], 1i32, error));
        }
        emit!("Finished", &job.handle);
    }
}

/// `~/.cache/thumbnails` (o `$XDG_CACHE_HOME/thumbnails`).
pub fn cache_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache")))
        .map(|c| c.join("thumbnails"))
}

/// Ruta local de una URI `file://` (con los `%XX` decodificados).
pub fn uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

/// Nombre del archivo de la miniatura: MD5 de la URI en hexadecimal.
pub fn thumbnail_name(uri: &str) -> String {
    md5(uri.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>() + ".png"
}

/// Crea la miniatura de `uri` en `dir` (no amplía las imágenes pequeñas).
pub fn make(uri: &str, size: u32, dir: &Path) -> Result<(), String> {
    use image::ImageDecoder;
    let path = uri_path(uri).ok_or("Solo se admiten archivos locales")?;
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_BYTES {
        return Err("Imagen demasiado grande".into());
    }
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let reader = image::ImageReader::open(&path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    picture.apply_orientation(orientation);
    let (w, h) = (picture.width(), picture.height());
    let scale = (size as f32 / w.max(h).max(1) as f32).min(1.0);
    let (tw, th) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let small = image::imageops::thumbnail(&picture.to_rgba8(), tw, th);

    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        if let Some(parent) = dir.parent() {
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let target = dir.join(thumbnail_name(uri));
    let temporary = dir.join(format!(".{}.{}", thumbnail_name(uri), std::process::id()));
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&temporary).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), tw, th);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.add_text_chunk("Thumb::URI".into(), uri.into()).map_err(|e| e.to_string())?;
        encoder.add_text_chunk("Thumb::MTime".into(), mtime.to_string()).map_err(|e| e.to_string())?;
        encoder.add_text_chunk("Thumb::Size".into(), meta.len().to_string()).map_err(|e| e.to_string())?;
        encoder.add_text_chunk("Software".into(), "CairnOS".into()).map_err(|e| e.to_string())?;
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(small.as_raw()).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        std::fs::rename(&temporary, &target).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// Arranca el servicio. Si otro proceso (tumbler) ya tiene el nombre, se queda sin él.
pub fn spawn() {
    let Some(cache) = cache_dir() else { return };
    let (tx, rx) = channel();
    std::thread::spawn(move || work(rx, cache));
    std::thread::spawn(move || {
        let service = Service { next: AtomicU32::new(1), jobs: Mutex::new(tx) };
        let result: zbus::Result<()> = zbus::block_on(async move {
            let connection = zbus::connection::Builder::session().name(NAME).serve_at(PATH, service).build().await?;
            let _ = CONNECTION.set(connection);
            eprintln!("{{\"shell\":\"thumbnails\",\"bus\":true}}");
            std::future::pending::<()>().await;
            Ok(())
        });
        if let Err(error) = result {
            eprintln!("{{\"shell\":\"thumbnails\",\"bus\":false,\"error\":{:?}}}", error.to_string());
        }
    });
}

/// MD5 (RFC 1321): solo para nombrar miniaturas, como pide la especificación.
pub fn md5(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let mut state = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    let mut data = input.to_vec();
    let bits = (input.len() as u64).wrapping_mul(8);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bits.to_le_bytes());
    for block in data.chunks(64) {
        let m: Vec<u32> = block.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_conocido() {
        let hex = |d: [u8; 16]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(md5(b"The quick brown fox jumps over the lazy dog")), "9e107d9d372bb6826bd81d3542a419d6");
        // Ejemplo de la especificación de miniaturas.
        assert_eq!(thumbnail_name("file:///home/jens/photos/me.png"), "c6ee772d9e49320e97ec29a7eb5b1697.png");
    }

    #[test]
    fn uri_con_espacios_y_acentos() {
        assert_eq!(uri_path("file:///home/a/Im%C3%A1genes/Imagen%20pegada.png").unwrap(), PathBuf::from("/home/a/Imágenes/Imagen pegada.png"));
        assert!(uri_path("smb://x/y.png").is_none());
    }

    #[test]
    fn crea_la_miniatura_con_sus_claves() {
        let dir = std::env::temp_dir().join(format!("cairn-thumbs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("foto grande.png");
        image::RgbaImage::from_pixel(800, 400, image::Rgba([200, 30, 30, 255])).save(&source).unwrap();
        let uri = "file://".to_string() + &source.to_string_lossy().replace(' ', "%20");
        make(&uri, flavor_size("normal").unwrap(), &dir.join("normal")).unwrap();
        let out = dir.join("normal").join(thumbnail_name(&uri));
        let decoder = png::Decoder::new(std::fs::File::open(&out).unwrap());
        let reader = decoder.read_info().unwrap();
        let info = reader.info();
        assert_eq!((info.width, info.height), (128, 64));
        let keys: Vec<_> = info.uncompressed_latin1_text.iter().map(|t| (t.keyword.clone(), t.text.clone())).collect();
        assert!(keys.contains(&("Thumb::URI".into(), uri.clone())));
        assert!(keys.iter().any(|(k, v)| k == "Thumb::MTime" && v.parse::<u64>().unwrap() > 0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Prueba manual en una sesión real: `cargo test … thumbnails::live -- --ignored`
/// deja el servicio en el bus `CAIRN_THUMBNAILS_SECS` segundos (30 por omisión).
#[cfg(test)]
mod live {
    #[test]
    #[ignore]
    fn servicio_en_el_bus() {
        super::spawn();
        let secs = std::env::var("CAIRN_THUMBNAILS_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
        std::thread::sleep(std::time::Duration::from_secs(secs));
    }
}
