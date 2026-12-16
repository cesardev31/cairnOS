//! Catálogo de la tienda (`data/store.tsv`) y descargas oficiales de fabricantes.
use crate::net;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    /// Programa de Nixpkgs.
    Nix(&'static str),
    /// Dirección fija del fabricante, siempre con la última versión.
    Url(&'static str),
    /// Repositorio de Debian del fabricante: base, lista y paquete.
    Apt(&'static str, &'static str, &'static str),
    /// Última versión publicada en GitHub: proyecto y final del archivo.
    GitHub(&'static str, &'static str),
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: &'static str,
    pub title: &'static str,
    pub origin: Origin,
    pub category: &'static str,
    pub flathub: &'static str,
    pub hue: &'static str,
    pub glyph: &'static str,
    pub featured: bool,
    pub summary: &'static str,
}

pub fn items() -> Vec<Item> {
    include_str!("../data/store.tsv").lines().filter(|l| !l.starts_with('#')).filter_map(parse).collect()
}

fn parse(line: &'static str) -> Option<Item> {
    let f: Vec<&str> = line.split('\t').collect();
    let [id, title, origin, category, flathub, hue, glyph, featured, summary] = f[..] else { return None };
    let (kind, rest) = origin.split_once(':')?;
    let words: Vec<&str> = rest.split(' ').collect();
    let origin = match (kind, words.as_slice()) {
        ("nix", [name]) => Origin::Nix(name),
        ("url", [url]) => Origin::Url(url),
        ("apt", [base, list, name]) => Origin::Apt(base, list, name),
        ("github", [project, end]) => Origin::GitHub(project, end),
        _ => return None,
    };
    Some(Item { id, title, origin, category, flathub, hue, glyph, featured: featured == "1", summary })
}

impl Item {
    /// Icono publicado en Flathub, para lo que no lo trae en su paquete.
    pub fn icon(&self) -> Option<Vec<u8>> {
        let url = format!("https://dl.flathub.org/repo/appstream/x86_64/icons/128x128/{}.png", self.flathub);
        (!self.flathub.is_empty()).then(|| net::get(&url, 1 << 20).ok())?.filter(|b| b.starts_with(b"\x89PNG"))
    }

    pub fn json(&self) -> Value {
        let (source, name) = match &self.origin {
            Origin::Nix(name) => ("nix", *name),
            _ => ("official", ""),
        };
        json!({"id": self.id, "title": self.title, "source": source, "program": name, "category": self.category, "flathub": self.flathub,
               "hue": self.hue, "glyph": self.glyph, "featured": self.featured, "summary": self.summary})
    }
}

/// Archivo que hay que descargar y, si el fabricante la publica, su suma SHA-256.
#[derive(Debug, PartialEq)]
pub struct Download {
    pub url: String,
    pub sha256: Option<String>,
    /// Versión anunciada; vacía si solo se sabe al abrir el archivo.
    pub version: String,
}

fn safe(url: &str) -> Result<(), String> {
    if url.starts_with("https://") && !url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\') {
        Ok(())
    } else {
        Err("el fabricante respondió con una dirección no válida".into())
    }
}

fn sum(text: &str) -> Option<String> {
    (text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_lowercase())
}

pub fn latest(origin: &Origin) -> Result<Download, String> {
    let found = match origin {
        Origin::Nix(_) => return Err("uso interno".into()),
        Origin::Url(url) => Download { url: (*url).into(), sha256: None, version: String::new() },
        Origin::Apt(base, list, name) => {
            let text = net::get(&format!("{base}/{list}"), 64 << 20)?;
            from_packages(&String::from_utf8_lossy(&text), base, name).ok_or("el fabricante ya no publica este programa")?
        }
        Origin::GitHub(project, end) => {
            let body = net::get(&format!("https://api.github.com/repos/{project}/releases/latest"), 16 << 20)?;
            let json: Value = serde_json::from_slice(&body).map_err(|_| "respuesta inesperada de GitHub")?;
            from_release(&json, end).ok_or("la última versión no trae un archivo para Linux")?
        }
    };
    safe(&found.url)?;
    Ok(found)
}

/// La versión más reciente de `name` en una lista `Packages`.
fn from_packages(text: &str, base: &str, name: &str) -> Option<Download> {
    let field = |block: &str, key: &str| block.lines().find_map(|l| Some(l.strip_prefix(key)?.strip_prefix(": ")?.trim().to_owned()));
    text.split("\n\n")
        .filter(|b| field(b, "Package").as_deref() == Some(name))
        .filter_map(|b| {
            let version = field(b, "Version")?;
            let file = field(b, "Filename")?;
            Some(Download { url: format!("{base}/{}", file.trim_start_matches("./")), sha256: Some(sum(&field(b, "SHA256")?)?), version })
        })
        .max_by_key(|d| numbers(&d.version))
}

fn numbers(version: &str) -> Vec<u64> {
    version.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

fn from_release(json: &Value, end: &str) -> Option<Download> {
    let asset = json["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(end)))?;
    Some(Download {
        url: asset["browser_download_url"].as_str()?.into(),
        sha256: asset["digest"].as_str().and_then(|d| sum(d.strip_prefix("sha256:")?)),
        version: json["tag_name"].as_str().unwrap_or("").trim_start_matches('v').into(),
    })
}

/// Descarga a `directory` y comprueba la suma. Conserva el nombre del archivo, del
/// que sale la versión de los `.tar`.
pub fn fetch(download: &Download, directory: &Path) -> Result<PathBuf, String> {
    use sha2::{Digest, Sha256};
    let path = net::fetch_named(&download.url, directory)?;
    if let Some(expected) = &download.sha256 {
        let mut hash = Sha256::new();
        std::io::copy(&mut std::fs::File::open(&path).map_err(|e| e.to_string())?, &mut hash).map_err(|e| e.to_string())?;
        let real: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if real != *expected {
            return Err("la descarga no coincide con la suma que publica el fabricante; no se instaló".into());
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_store_row_is_understood() {
        let rows = include_str!("../data/store.tsv").lines().filter(|l| !l.starts_with('#')).count();
        let items = items();
        assert_eq!(items.len(), rows);
        let ids: std::collections::HashSet<_> = items.iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), rows, "ids repetidos");
        for i in &items {
            assert!(["internet", "office", "create", "media", "dev", "util", "games"].contains(&i.category), "{}", i.id);
            assert!(u32::from_str_radix(i.hue, 16).is_ok());
            if let Origin::Url(u) | Origin::Apt(u, ..) = i.origin {
                safe(u).unwrap();
            }
        }
    }

    #[test]
    fn vendor_lists_give_the_newest_version_with_its_sum() {
        let hash = "a".repeat(64);
        let text = ["1.2.9", "1.2.10", "1.1.99"]
            .map(|v| format!("Package: app\nVersion: 1:{v}\nFilename: pool/app_{v}.deb\nSHA256: {hash}\n"))
            .join("\n")
            + "\nPackage: otra\nVersion: 9\nFilename: x\nSHA256: 1\n";
        let d = from_packages(&text, "https://x.com", "app").unwrap();
        assert_eq!((d.url.as_str(), d.version.as_str()), ("https://x.com/pool/app_1.2.10.deb", "1:1.2.10"));
        assert_eq!(d.sha256, Some(hash));
        let json = json!({"tag_name": "v2", "assets": [{"name": "a_arm64.deb"}, {"name": "a_amd64.deb", "browser_download_url": "https://g/a", "digest": "sha256:zz"}]});
        assert_eq!(from_release(&json, "_amd64.deb"), Some(Download { url: "https://g/a".into(), sha256: None, version: "2".into() }));
        assert!(safe("http://x").is_err() && safe("https://x/\"\noutput = \"/a").is_err());
    }
}
