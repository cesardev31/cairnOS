//! Juegos de Xbox y PC Game Pass instalados con Nexus Launcher. Solo se leen
//! sus fichas de instalación (título y carpeta) y el `MicrosoftGame.config` que
//! trae cada juego; nunca sus archivos de cuenta.
use std::path::{Path, PathBuf};

use super::{Art, Found, Game, Places, Source};

const ENTRY: &str = "org.xodusgaming.nexus";

fn profile(home: &Path) -> PathBuf {
    home.join(".local/share/nexus/profile")
}

/// Fichas `rust-install-<id>.json`, con el id que entiende `--launch-game`.
fn records(home: &Path) -> Vec<(String, PathBuf)> {
    let Ok(dir) = std::fs::read_dir(profile(home)) else { return Vec::new() };
    let mut out: Vec<_> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_prefix("rust-install-")?.strip_suffix(".json")?;
            let safe = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            safe.then(|| (id.to_string(), e.path()))
        })
        .collect();
    out.sort();
    out
}

pub fn watched(home: &Path) -> Vec<PathBuf> {
    records(home).into_iter().map(|r| r.1).chain([profile(home)]).collect()
}

/// Valor de un atributo XML (`clave="valor"`), sin distinguir a qué etiqueta pertenece.
fn attribute(xml: &str, key: &str) -> Option<String> {
    let mut rest = xml;
    loop {
        let at = rest.find(key)?;
        let before = rest[..at].chars().next_back();
        rest = &rest[at + key.len()..];
        if before.is_some_and(char::is_whitespace)
            && let Some(value) = rest.trim_start().strip_prefix('=').and_then(|v| v.trim_start().strip_prefix('"'))
        {
            let value = value.split('"').next()?;
            return Some(value.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"));
        }
    }
}

/// Archivo de un juego por su ruta de Windows: con `\\` y sin respetar mayúsculas (unos
/// traen `MicrosoftGame.config` y otros `MicrosoftGame.Config`).
fn file(dir: &Path, path: &str) -> Option<PathBuf> {
    let mut at = dir.to_path_buf();
    for name in path.split(['\\', '/']).filter(|n| !n.is_empty() && *n != ".") {
        if name == ".." {
            return None;
        }
        let exact = at.join(name);
        at = if exact.exists() {
            exact
        } else {
            let same = |e: &std::fs::DirEntry| e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(name));
            std::fs::read_dir(&at).ok()?.flatten().find(same)?.path()
        };
    }
    at.is_file().then_some(at)
}

pub fn find(places: &Places) -> Vec<Found> {
    let Some(entry) = places.desktop_entry(ENTRY) else { return Vec::new() };
    let Some(command) = crate::launch::exec_args(&entry) else { return Vec::new() };
    let mut out = Vec::new();
    for (id, path) in records(&places.home) {
        let Some(doc) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
        let dir = Path::new(&text(&doc["library"]["path"])).join(text(&doc["directoryName"]));
        if doc["state"] != "complete" || text(&doc["directoryName"]).is_empty() || !dir.is_dir() {
            continue;
        }
        let config = file(&dir, "MicrosoftGame.config").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let picture = |key: &str| file(&dir, &attribute(&config, key)?);
        let title = Some(text(&doc["title"])).filter(|t| !t.is_empty()).or_else(|| attribute(&config, "DefaultDisplayName"));
        // `Executable Name="Juego.exe"`: Wine llama así a su ventana.
        let window = config.split("<Executable ").nth(1).and_then(|e| attribute(&format!(" {e}"), "Name"));
        let log = profile(&places.home).join(format!("rust-game-diagnostics/{id}.log"));
        out.push(Found {
            game: Game {
                name: super::clean_name(&title.unwrap_or_else(|| text(&doc["directoryName"]))),
                source: Source::Xbox,
                exec: command.iter().cloned().chain(["--launch-game".into(), id.clone()]).collect(),
                dir: Some(dir.clone()),
                windows: window.and_then(|w| Some(w.replace('\\', "/").rsplit('/').next()?.to_lowercase())).into_iter().collect(),
                // Nexus no guarda cuándo se jugó: el registro se reescribe en cada partida.
                last_played: super::modified(&log),
                size: doc["installPayload"]["logicalBytes"].as_u64().or(doc["bytes"].as_u64()).unwrap_or(0),
                art: Art::default(),
                hidden: false,
                id: format!("nexus-{id}"),
            },
            art: Art {
                square: picture("Square480x480Logo").or_else(|| picture("Square150x150Logo")).or_else(|| picture("StoreLogo")),
                splash: picture("SplashScreenImage"),
                ..Art::default()
            },
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archivos_sin_mirar_mayusculas() {
        let dir = std::env::temp_dir().join(format!("cairn-nexus-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Assets")).unwrap();
        std::fs::write(dir.join("MicrosoftGame.Config"), "").unwrap();
        std::fs::write(dir.join("Assets/Logo.png"), "").unwrap();
        assert_eq!(file(&dir, "MicrosoftGame.config"), Some(dir.join("MicrosoftGame.Config")));
        assert_eq!(file(&dir, "\\assets\\LOGO.PNG"), Some(dir.join("Assets/Logo.png")));
        assert_eq!((file(&dir, "Assets"), file(&dir, "..\\x"), file(&dir, "no.png")), (None, None, None));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn atributos() {
        let xml = "<ShellVisuals DefaultDisplayName=\"A &amp; B\"\n  StoreLogo = \"s.png\" XStoreLogo=\"no\"/>";
        assert_eq!(attribute(xml, "DefaultDisplayName").as_deref(), Some("A & B"));
        assert_eq!(attribute(xml, "StoreLogo").as_deref(), Some("s.png"));
        assert_eq!(attribute(xml, "Logo"), None);
    }
}
