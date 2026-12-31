//! Tipos MIME por extensión y apps predeterminadas (`mimeapps.list`).

use std::path::{Path, PathBuf};

use crate::apps::{data_dirs, normalize};

/// Extensiones habituales.
const TYPES: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("heic", "image/heic"),
    ("svg", "image/svg+xml"),
    ("bmp", "image/bmp"),
    ("ico", "image/x-icon"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("mp4", "video/mp4"),
    ("m4v", "video/mp4"),
    ("webm", "video/webm"),
    ("mkv", "video/x-matroska"),
    ("mov", "video/quicktime"),
    ("avi", "video/x-msvideo"),
    ("mpg", "video/mpeg"),
    ("mp3", "audio/mpeg"),
    ("flac", "audio/flac"),
    ("ogg", "audio/ogg"),
    ("oga", "audio/ogg"),
    ("opus", "audio/ogg"),
    ("wav", "audio/x-wav"),
    ("m4a", "audio/mp4"),
    ("aac", "audio/aac"),
    ("txt", "text/plain"),
    ("log", "text/plain"),
    ("conf", "text/plain"),
    ("md", "text/markdown"),
    ("csv", "text/csv"),
    ("html", "text/html"),
    ("htm", "text/html"),
    ("css", "text/css"),
    ("js", "text/javascript"),
    ("ts", "text/x-typescript"),
    ("jsx", "text/javascript"),
    ("py", "text/x-python"),
    ("rs", "text/rust"),
    ("c", "text/x-csrc"),
    ("h", "text/x-chdr"),
    ("cpp", "text/x-c++src"),
    ("sh", "application/x-shellscript"),
    ("json", "application/json"),
    ("xml", "application/xml"),
    ("toml", "application/toml"),
    ("yaml", "application/yaml"),
    ("yml", "application/yaml"),
    ("pdf", "application/pdf"),
    ("epub", "application/epub+zip"),
    ("zip", "application/zip"),
    ("tar", "application/x-tar"),
    ("gz", "application/gzip"),
    ("xz", "application/x-xz"),
    ("zst", "application/zstd"),
    ("7z", "application/x-7z-compressed"),
    ("rar", "application/vnd.rar"),
    ("iso", "application/x-cd-image"),
    ("doc", "application/msword"),
    ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    ("xls", "application/vnd.ms-excel"),
    ("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
    ("ppt", "application/vnd.ms-powerpoint"),
    ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("ods", "application/vnd.oasis.opendocument.spreadsheet"),
    ("odp", "application/vnd.oasis.opendocument.presentation"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
    ("torrent", "application/x-bittorrent"),
    ("tgz", "application/x-compressed-tar"),
    ("txz", "application/x-xz-compressed-tar"),
    ("bz2", "application/x-bzip"),
    ("cab", "application/vnd.ms-cab-compressed"),
    ("deb", "application/vnd.debian.binary-package"),
    ("rpm", "application/x-rpm"),
    ("appimage", "application/vnd.appimage"),
];

/// Tipo MIME de un archivo por su extensión.
pub fn of(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    TYPES.iter().find(|(e, _)| *e == ext).map_or("application/octet-stream", |(_, t)| t)
}

/// ¿Encaja `mime` con `pattern` (`image/*`, `image/png`, `*/*`)?
pub fn matches(pattern: &str, mime: &str) -> bool {
    match pattern.split_once('/') {
        Some(("*", _)) => true,
        Some((top, "*")) => mime.split('/').next() == Some(top),
        // Todo lo que es texto también es `text/plain`.
        _ if pattern == "text/plain" => mime.starts_with("text/"),
        _ => pattern.eq_ignore_ascii_case(mime),
    }
}

/// Glob de nombres de archivo: `*`, `?` y conjuntos `[Pp]`; sin distinguir mayúsculas.
pub fn glob(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some(('*', rest)) => (0..=n.len()).any(|i| go(rest, &n[i..])),
            Some(('?', rest)) => !n.is_empty() && go(rest, &n[1..]),
            Some(('[', rest)) if rest.contains(&']') => {
                let end = rest.iter().position(|c| *c == ']').unwrap_or(0);
                n.first().is_some_and(|c| rest[..end].contains(c)) && go(&rest[end + 1..], &n[1..])
            }
            Some((c, rest)) => n.first() == Some(c) && go(rest, &n[1..]),
        }
    }
    let lower = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
    go(&lower(pattern), &lower(name))
}

/// Glifo del tipo de archivo.
pub fn glyph(name: &str) -> &'static str {
    let mime = of(name);
    match mime.split('/').next() {
        Some("image") => "FileImage",
        Some("video") => "FileVideo",
        Some("audio") => "FileAudio",
        _ => match mime {
            "text/plain" | "text/markdown" | "application/pdf" | "text/csv" => "FileText",
            "application/x-shellscript" => "FileTerminal",
            "application/json" | "application/xml" | "application/toml" | "application/yaml" => "FileCode",
            m if m.starts_with("text/") => "FileCode",
            m if m.contains("zip") || m.contains("tar") || m.contains("rar") || m.contains("7z") || m.contains("xz") || m.contains("zstd") || m.contains("bzip") || m.contains("cab-") => "FileArchive",
            m if m.contains("word") || m.contains("opendocument") || m.contains("officedocument") => "FileText",
            _ => "File",
        },
    }
}

/// Archivos `mimeapps.list` de más a menos prioridad.
fn lists() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")));
    out.extend(config.map(|c| c.join("mimeapps.list")));
    out.push("/etc/xdg/mimeapps.list".into());
    out.extend(data_dirs().into_iter().map(|d| d.join("applications/mimeapps.list")));
    out
}

/// Valor de `key` dentro de `[section]`.
fn lookup(text: &str, section: &str, key: &str) -> Vec<String> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == section;
        } else if inside
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            return v.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
        }
    }
    Vec::new()
}

/// App predeterminada (id de entrada, sin `.desktop`) para un tipo.
pub fn default_app(mime: &str) -> Option<String> {
    let installed = |id: &str| data_dirs().iter().any(|d| d.join("applications").join(id).exists());
    lists()
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .flat_map(|t| lookup(&t, "[Default Applications]", mime))
        .find(|id| installed(id))
        .map(|id| id.trim_end_matches(".desktop").to_string())
}

/// App elegida para un tipo en un `mimeapps.list` concreto.
pub fn default_in(list: &Path, mime: &str) -> Option<String> {
    let text = std::fs::read_to_string(list).ok()?;
    let id = lookup(&text, "[Default Applications]", mime).into_iter().next()?;
    Some(id.trim_end_matches(".desktop").to_string())
}

/// Guarda la app predeterminada del usuario para un tipo.
pub fn set_default(list: &Path, mime: &str, id: &str) -> std::io::Result<()> {
    let text = std::fs::read_to_string(list).unwrap_or_default();
    if let Some(dir) = list.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = list.with_extension("list.nuevo");
    std::fs::write(&tmp, with_default(&text, mime, id))?;
    std::fs::rename(tmp, list)
}

fn with_default(text: &str, mime: &str, id: &str) -> String {
    const SECTION: &str = "[Default Applications]";
    let entry = format!("{mime}={id}.desktop;");
    let mut out: Vec<String> = Vec::new();
    let (mut inside, mut done) = (false, false);
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t == SECTION;
            out.push(line.into());
            if inside && !done {
                out.push(entry.clone());
                done = true;
            }
        } else if !(inside && t.split_once('=').is_some_and(|(k, _)| k.trim() == mime)) {
            out.push(line.into());
        }
    }
    if !done {
        out.push(SECTION.into());
        out.push(entry);
    }
    out.join("\n") + "\n"
}

/// Orden natural: sin distinguir mayúsculas ni tildes y con los números por valor.
pub fn natural_key(name: &str) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let (mut digits, mut letters) = (String::new(), String::new());
    for c in normalize(name).chars() {
        if c.is_ascii_digit() {
            if !letters.is_empty() {
                out.push((u64::MAX, std::mem::take(&mut letters)));
            }
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push((digits.parse().unwrap_or(u64::MAX - 1), String::new()));
                digits.clear();
            }
            letters.push(c);
        }
    }
    if !digits.is_empty() {
        out.push((digits.parse().unwrap_or(u64::MAX - 1), String::new()));
    }
    if !letters.is_empty() {
        out.push((u64::MAX, letters));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        assert!(glob("*.[Pp][Nn][Gg]", "Foto.PNG"));
        assert!(glob("*.tar.*", "a.tar.gz"));
        assert!(!glob("*.png", "a.jpg"));
        assert!(matches("image/*", of("x.JPG")));
        assert!(matches("text/plain", of("main.rs")));
        assert!(!matches("image/*", of("x.pdf")));
    }

    #[test]
    fn default_is_replaced_once_and_keeps_the_rest() {
        let t = with_default("[Added Associations]\na/b=x;\n[Default Applications]\nx/y=old.desktop\nz/w=k.desktop\n", "x/y", "new");
        assert_eq!(lookup(&t, "[Default Applications]", "x/y"), ["new.desktop"]);
        assert_eq!(lookup(&t, "[Default Applications]", "z/w"), ["k.desktop"]);
        assert_eq!(t.matches("x/y").count(), 1);
        assert_eq!(lookup(&with_default("", "x/y", "n"), "[Default Applications]", "x/y"), ["n.desktop"]);
    }

    #[test]
    fn numbers_sort_by_value() {
        let mut v = vec!["foto 10", "Foto 2", "árbol"];
        v.sort_by_key(|n| natural_key(n));
        assert_eq!(v, ["árbol", "Foto 2", "foto 10"]);
    }
}
