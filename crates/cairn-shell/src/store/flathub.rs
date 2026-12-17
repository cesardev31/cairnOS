//! AppStream solo aporta contenido editorial. Nunca se ejecuta una orden del catálogo.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct Listing {
    pub developer: String,
    pub description: String,
    pub license: String,
    pub pictures: Vec<String>,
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
    let dir = PathBuf::from(std::env::var_os("HOME")?).join(".cache/cairn/tienda/flathub");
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

pub(super) fn listing(id: &str) -> (Listing, Option<Canvas>) {
    if id.is_empty()
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Default::default();
    }
    let data = cached(
        &format!("{id}.json"),
        &format!("https://flathub.org/api/v2/appstream/{id}"),
        |bytes| {
            let v: Value = serde_json::from_slice(bytes).ok()?;
            (v["id"] == id).then_some(v)
        },
    )
    .unwrap_or_default();
    let url = data["icon"]
        .as_str()
        .filter(|url| media(url))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("https://dl.flathub.org/media/icons/128x128/{id}.png"));
    // Ghostty publica su icono en el proyecto, sin ficha en Flathub.
    let icon = cached(&format!("{id}.png"), &url, png).or_else(|| {
        if id == "com.mitchellh.ghostty" {
            cached("ghostty-upstream.png", "https://raw.githubusercontent.com/ghostty-org/ghostty/main/images/icons/icon_128.png", png)
        } else { None }
    });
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
    (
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
        },
        icon,
    )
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
