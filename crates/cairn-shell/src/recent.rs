//! Archivos recientes del usuario para la Bandeja de la isla.
//!
//! Fuente principal: `~/.local/share/recently-used.xbel`, el registro estándar
//! que escriben Archivos (`add`), GTK y otras aplicaciones. Si no existe o está
//! vacío, se usan los archivos modificados más recientemente en las carpetas
//! personales.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::island::RecentFile;

/// Máximo de archivos que muestra la Bandeja (`files.slice(0, 6)`).
pub const LIMIT: usize = 6;

/// Carpetas personales donde buscar si no hay registro de recientes.
const FOLDERS: [&str; 8] = [
    "", "Escritorio", "Documentos", "Descargas", "Imágenes", "Música", "Vídeos", "Desktop",
];

fn registry(home: &Path) -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share")).join("recently-used.xbel")
}

/// Anota que se acaba de abrir `path`. Lo demás del registro queda igual.
pub fn add(home: &Path, path: &Path, mime: &str) {
    let file = registry(home);
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let text = with_entry(&old, &crate::launch::uri(path), mime, &iso(now));
    if let Err(e) = crate::clipboard::write_atomic(&file, text.as_bytes()) {
        eprintln!("recientes: {}: {e}", file.display());
    }
}

fn with_entry(xbel: &str, uri: &str, mime: &str, stamp: &str) -> String {
    let uri = uri.replace('&', "&amp;").replace('\'', "&apos;").replace('"', "&quot;").replace('<', "&lt;");
    const EMPTY: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xbel version=\"1.0\"\n      xmlns:bookmark=\"http://www.freedesktop.org/standards/desktop-bookmarks\"\n      xmlns:mime=\"http://www.freedesktop.org/standards/shared-mime-info\"\n>\n</xbel>\n";
    let mut text = if xbel.contains("</xbel>") { xbel.to_string() } else { EMPTY.to_string() };
    let mut added = stamp.to_string();
    // Una sola entrada por archivo, con la fecha en que entró la primera vez.
    while let Some(start) = text.find(&format!("<bookmark href=\"{uri}\"")) {
        let Some(end) = text[start..].find("</bookmark>") else { break };
        added = attribute(text[start..].split('>').next().unwrap_or(""), "added").unwrap_or(stamp).to_string();
        let line = text[..start].rfind('\n').map_or(start, |n| if text[n..start].trim().is_empty() { n } else { start });
        text.replace_range(line..start + end + "</bookmark>".len(), "");
    }
    let entry = format!(
        "  <bookmark href=\"{uri}\" added=\"{added}\" modified=\"{stamp}\" visited=\"{stamp}\">\n    <info>\n      <metadata owner=\"http://freedesktop.org\">\n        <mime:mime-type type=\"{mime}\"/>\n        <bookmark:applications>\n          <bookmark:application name=\"cairn-files\" exec=\"&apos;cairn-files --open %u&apos;\" modified=\"{stamp}\" count=\"1\"/>\n        </bookmark:applications>\n      </metadata>\n    </info>\n  </bookmark>\n"
    );
    let close = text.rfind("</xbel>").unwrap_or(text.len());
    let gap = if text[..close].ends_with('\n') { "" } else { "\n" };
    text.insert_str(close, &format!("{gap}{entry}"));
    text
}

/// Fecha ISO 8601 en UTC.
fn iso(unix: u64) -> String {
    let (days, s) = ((unix / 86_400) as i64, unix % 86_400);
    // Días desde 0000-03-01 (algoritmo «civil from days» de Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

pub fn load(home: &Path) -> Vec<RecentFile> {
    let mut files = std::fs::read_to_string(registry(home))
        .map(|xbel| from_xbel(&xbel))
        .unwrap_or_default();
    files.retain(|f| f.path.is_file());
    files.truncate(LIMIT);
    if files.is_empty() {
        files = newest_in(home);
    }
    files
}

/// Entradas `file://` del registro XBEL, de la más reciente a la más antigua.
pub fn from_xbel(xbel: &str) -> Vec<RecentFile> {
    let mut entries: Vec<(String, RecentFile)> = Vec::new();
    for chunk in xbel.split("<bookmark ").skip(1) {
        let tag = chunk.split('>').next().unwrap_or("");
        let Some(href) = attribute(tag, "href") else {
            continue;
        };
        let Some(path) = href.strip_prefix("file://") else {
            continue;
        };
        // `file://host/ruta` o `file:///ruta`.
        let path = &path[path.find('/').unwrap_or(0)..];
        let path = PathBuf::from(percent_decode(&unescape(path)));
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let stamp = attribute(tag, "visited")
            .or_else(|| attribute(tag, "modified"))
            .or_else(|| attribute(tag, "added"))
            .unwrap_or_default()
            .to_string();
        if let Some(existing) = entries.iter_mut().find(|(_, f)| f.path == path) {
            existing.0 = existing.0.clone().max(stamp);
            continue;
        }
        entries.push((stamp, RecentFile { name, path }));
    }
    // Las marcas ISO 8601 en UTC se ordenan como texto.
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    entries.into_iter().map(|(_, f)| f).collect()
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = format!(" {tag}").find(&key)? + key.len() - 1;
    let rest = &tag[start..];
    rest.find('"').map(|end| &rest[..end])
}

fn unescape(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(value) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(value);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Archivos visibles modificados más recientemente en las carpetas personales.
fn newest_in(home: &Path) -> Vec<RecentFile> {
    let mut found: Vec<(SystemTime, RecentFile)> = Vec::new();
    for folder in FOLDERS {
        let Ok(entries) = std::fs::read_dir(home.join(folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let time = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            found.push((time, RecentFile { name, path: entry.path() }));
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().take(LIMIT).map(|(_, f)| f).collect()
}

/// Icono lucide según la extensión (imagen, código, texto, audio, vídeo…).
pub fn icon_for(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "avif" | "bmp" => "FileImage",
        "rs" | "py" | "js" | "ts" | "sh" | "c" | "h" | "cpp" | "json" | "toml" | "yaml"
        | "yml" | "html" | "css" | "jsx" => "FileCode",
        "mp3" | "ogg" | "flac" | "wav" | "opus" | "m4a" => "FileAudio",
        "mp4" | "mkv" | "webm" | "mov" | "avi" => "FileVideo",
        "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "bz2" => "FileArchive",
        _ => "FileText",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anotar_uno_abierto() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_825_600), "2000-02-29T12:00:00Z");
        assert_eq!(iso(1_798_712_345), "2026-12-31T10:19:05Z");
        let first = with_entry("", "file:///home/a/uno.txt", "text/plain", "2026-01-01T00:00:00Z");
        let two = with_entry(&first, "file:///home/a/Tom%20&%20Ana's.png", "image/png", "2026-01-02T00:00:00Z");
        let again = with_entry(&two, "file:///home/a/uno.txt", "text/plain", "2026-01-03T00:00:00Z");
        let names: Vec<String> = from_xbel(&again).into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["uno.txt", "Tom & Ana's.png"]);
        assert_eq!(again.matches("<bookmark ").count(), 2);
        assert!(again.contains("added=\"2026-01-01T00:00:00Z\" modified=\"2026-01-03"), "{again}");
        assert!(again.ends_with("</bookmark>\n</xbel>\n"), "{again}");
    }

    #[test]
    fn lee_el_registro_xbel_en_orden() {
        let xbel = r#"<?xml version="1.0" encoding="UTF-8"?>
<xbel version="1.0">
  <bookmark href="file:///home/cairn/Documentos/notas%20de%20viaje.txt" added="2026-12-10T10:00:00Z" modified="2026-12-10T10:00:00Z" visited="2026-12-10T10:00:00Z">
  </bookmark>
  <bookmark href="https://ejemplo.org/" added="2026-12-14T10:00:00Z" visited="2026-12-14T10:00:00Z"/>
  <bookmark href="file:///home/cairn/Im%C3%A1genes/cima.png" added="2026-12-12T09:00:00Z" visited="2026-12-13T09:00:00Z">
  </bookmark>
  <bookmark href="file:///home/cairn/R&amp;D.md" added="2026-12-11T09:00:00Z">
  </bookmark>
</xbel>"#;
        let files = from_xbel(xbel);
        let names: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["cima.png", "R&D.md", "notas de viaje.txt"]);
        assert_eq!(files[0].path, PathBuf::from("/home/cairn/Imágenes/cima.png"));
    }

    #[test]
    fn sin_registro_usa_los_archivos_mas_nuevos() {
        let home = std::env::temp_dir().join(format!("cairn-recientes-{}", std::process::id()));
        let docs = home.join("Documentos");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("informe.txt"), "a").unwrap();
        std::fs::write(home.join(".oculto"), "b").unwrap();
        let files = load(&home);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "informe.txt");
    }

    #[test]
    fn iconos_por_extension() {
        assert_eq!(icon_for("cima.PNG"), "FileImage");
        assert_eq!(icon_for("main.rs"), "FileCode");
        assert_eq!(icon_for("LEEME"), "FileText");
    }
}
