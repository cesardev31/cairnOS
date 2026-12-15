//! Archivos recientes del usuario para la Bandeja de la isla.
//!
//! Fuente principal: `~/.local/share/recently-used.xbel`, el registro estándar
//! que escriben GTK (Thunar incluido) y otras aplicaciones. Si no existe o está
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

pub fn load(home: &Path) -> Vec<RecentFile> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let mut files = std::fs::read_to_string(data.join("recently-used.xbel"))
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
