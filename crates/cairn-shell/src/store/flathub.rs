//! AppStream solo aporta contenido editorial. Nunca se ejecuta una orden del catálogo.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct Listing {
    pub developer: String,
    pub description: String,
    pub license: String,
    pub pictures: Vec<String>,
    /// Bytes que se descargan, sin las bibliotecas que comparte con otras apps.
    pub size: u64,
    pub permissions: Vec<&'static str>,
}

fn plain(html: &str) -> String {
    let mut text = String::new();
    let mut tag = false;
    for c in html.chars().take(16000) {
        match c {
            '<' => {
                tag = true;
                text.push(' ');
            }
            '>' => tag = false,
            _ if !tag => text.push(c),
            _ => {}
        }
    }
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn cached<T>(key: &str, url: &str, parse: impl Fn(&[u8]) -> Option<T>) -> Option<T> {
    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    // Sin HOME (el asistente del medio de instalación puede no tenerlo) se usa /tmp.
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = home.join(".cache/cairn/tienda/flathub");
    let path = dir.join(key);
    let old = std::fs::read(&path).ok().and_then(|b| parse(&b));
    if old.is_some()
        && path
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() < 86400)
    {
        return old;
    }
    let Ok(out) = Command::new("/usr/bin/curl")
        .args([
            "-q",
            "-fsSL",
            "--proto",
            "=https",
            "--connect-timeout",
            "4",
            "--max-time",
            "12",
            "--max-filesize",
            "4194304",
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .output()
    else {
        return old;
    };
    let Some(value) = out.status.success().then(|| parse(&out.stdout)).flatten() else {
        return old;
    };
    let tmp = dir.join(format!(
        ".{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&tmp, out.stdout).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
    Some(value)
}

fn png(bytes: &[u8]) -> Option<Canvas> {
    let w = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    if w > 2048 || h > 2048 || w.saturating_mul(h) > 2200000 {
        return None;
    }
    crate::app_icons::decode_png(bytes)
}

fn media(url: &str) -> bool {
    url.starts_with("https://dl.flathub.org/media/") && url.ends_with(".png")
}

fn valid(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

/// Icono publicado: del índice que ya descargó `cairn` o, si falta, de la red.
pub(super) fn icon(id: &str, index: &Path) -> Option<Canvas> {
    if !valid(id) {
        return None;
    }
    let local = (!index.as_os_str().is_empty())
        .then(|| std::fs::read(index.join(format!("{id}.png"))).ok())
        .flatten()
        .and_then(|b| png(&b));
    // Ghostty publica su icono en el proyecto, sin ficha en Flathub.
    local.or_else(|| match id {
        "com.mitchellh.ghostty" => cached(
            "ghostty-upstream.png",
            "https://raw.githubusercontent.com/ghostty-org/ghostty/main/images/icons/icon_128.png",
            png,
        ),
        _ => cached(&format!("{id}.png"), &format!("https://dl.flathub.org/media/icons/128x128/{id}.png"), png).or_else(|| {
            let data = appstream(id)?;
            cached(&format!("{id}.png"), data["icon"].as_str().filter(|url| media(url))?, png)
        }),
    })
}

fn appstream(id: &str) -> Option<Value> {
    cached(
        &format!("{id}.json"),
        &format!("https://flathub.org/api/v2/appstream/{id}"),
        |bytes| {
            let v: Value = serde_json::from_slice(bytes).ok()?;
            (v["id"] == id).then_some(v)
        },
    )
}

/// Orden de popularidad: las más instaladas el último mes, de mayor a menor.
pub(super) fn popular() -> Vec<String> {
    (1..=4)
        .filter_map(|page| {
            cached(
                &format!("populares-{page}.json"),
                &format!("https://flathub.org/api/v2/collection/popular?page={page}&per_page=250"),
                |bytes| {
                    let v: Value = serde_json::from_slice(bytes).ok()?;
                    let hits = v["hits"].as_array()?;
                    Some(hits.iter().filter_map(|h| h["app_id"].as_str()).map(str::to_owned).collect::<Vec<_>>())
                },
            )
        })
        .flatten()
        .collect()
}

/// Permisos con los que se instala, en palabras de quien la va a usar.
fn permissions(v: &Value) -> Vec<&'static str> {
    let has = |group: &str, test: &dyn Fn(&str) -> bool| {
        v[group].as_array().into_iter().flatten().filter_map(|x| x.as_str()).any(test)
    };
    let mut out = Vec::new();
    if has("shared", &|x| x == "network") {
        out.push("Internet");
    }
    if has("filesystems", &|x| matches!(x.split(':').next(), Some("host" | "home"))) {
        out.push("Todos tus archivos");
    } else if has("filesystems", &|x| {
        x.strip_prefix("xdg-").is_some_and(|d| !["run", "config", "cache", "data"].iter().any(|p| d.starts_with(p)))
    }) {
        out.push("Algunas carpetas");
    }
    if has("devices", &|x| x == "all") {
        out.push("Cámara y mandos");
    }
    if has("sockets", &|x| x == "pulseaudio") {
        out.push("Sonido");
    }
    out
}

pub(super) fn listing(id: &str) -> Listing {
    if !valid(id) {
        return Default::default();
    }
    let data = appstream(id).unwrap_or_default();
    let summary = cached(
        &format!("{id}.resumen.json"),
        &format!("https://flathub.org/api/v2/summary/{id}"),
        |bytes| serde_json::from_slice::<Value>(bytes).ok().filter(Value::is_object),
    )
    .unwrap_or_default();
    let pictures = data["screenshots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|shot| {
            shot["sizes"]
                .as_array()?
                .iter()
                .filter(|s| s["src"].as_str().is_some_and(media))
                .min_by_key(|s| {
                    s["width"]
                        .as_str()
                        .and_then(|w| w.parse::<u32>().ok())
                        .unwrap_or(0)
                        .abs_diff(680)
                })
                .and_then(|s| s["src"].as_str())
                .map(str::to_owned)
        })
        .take(6)
        .collect();
    Listing {
        developer: plain(data["developer_name"].as_str().unwrap_or_default()),
        description: plain(
            data["description"]
                .as_str()
                .or_else(|| data["summary"].as_str())
                .unwrap_or_default(),
        ),
        license: plain(data["project_license"].as_str().unwrap_or_default()),
        pictures,
        size: summary["download_size"].as_u64().unwrap_or(0),
        permissions: permissions(&summary["metadata"]["permissions"]),
    }
}

pub(super) fn screenshot(url: &str) -> Option<Canvas> {
    if !media(url) {
        return None;
    }
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    url.hash(&mut hash);
    cached(&format!("shot-{:016x}.png", hash.finish()), url, png)
}
