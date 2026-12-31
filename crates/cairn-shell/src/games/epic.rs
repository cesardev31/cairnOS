//! Juegos instalados con el Epic Games Launcher para Linux (el de octubre de
//! 2026, `com.epicgames.eglv2`). Se leen su diario de instalaciones y su
//! catálogo; nunca la carpeta `auth`. El formato es interno de Epic y puede
//! cambiar: lo que no se entienda se salta.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Art, Found, Game, Places, Source};

/// Carpeta de datos y entradas de escritorio: el de Flathub y el paquete de Epic.
const LAUNCHERS: [(&str, &[&str]); 2] = [
    (".var/app/com.epicgames.launcher/data/com.epicgames.eglv2", &["com.epicgames.launcher"]),
    (".local/share/com.epicgames.eglv2", &["epic-games-launcher", "EpicGamesLauncher"]),
];
/// Los que sirven las imágenes de la tienda.
const HOSTS: [&str; 2] = [".epicgames.com", ".epicgames.net"];

/// `installations.jsonl`: una cabecera y, después, una línea por cada cambio.
/// De cada instalación vale la última.
fn installations(text: &str) -> Vec<Value> {
    let mut order: Vec<Value> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else { continue };
        let Some(id) = record["installationId"].as_str().map(str::to_string) else { continue };
        match at.get(&id) {
            Some(i) => order[*i] = record,
            None => {
                at.insert(id, order.len());
                order.push(record);
            }
        }
    }
    // Los complementos cuelgan de su juego y comparten su carpeta.
    order.retain(|r| r["complete"] == true && r["deleted"] != true && r["parentInstallationId"].as_str().is_none_or(str::is_empty));
    order
}

/// La dirección que usan los accesos directos del propio launcher.
fn address(record: &Value) -> Option<String> {
    let part = |key: &str| {
        let v = record[key].as_str()?;
        (!v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))).then_some(v)
    };
    Some(format!("com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch&silent=true", part("namespace")?, part("itemId")?, part("artifactId")?))
}

/// Imagen del catálogo por orden de preferencia.
fn picture<'a>(item: &'a Value, kinds: &[&str]) -> Option<&'a str> {
    let all = item["keyImages"].as_array()?;
    kinds.iter().find_map(|k| all.iter().find(|i| i["type"] == *k)?["url"].as_str())
}

fn allowed(url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#']).next());
    host.is_some_and(|h| HOSTS.iter().any(|end| h.ends_with(end)) && !h.contains(['@', ':']))
}

/// Epic solo guarda la dirección de sus portadas: se bajan una vez, ya pequeñas.
fn download(url: &str, size: (u32, u32), target: &Path) -> Option<PathBuf> {
    if target.is_file() {
        return Some(target.to_path_buf());
    }
    if !allowed(url) {
        return None;
    }
    let tmp = target.with_extension("part");
    let url = format!("{url}{}w={}&h={}&resize=1", if url.contains('?') { '&' } else { '?' }, size.0, size.1);
    let done = std::process::Command::new("curl")
        .args(["-fsS", "--proto", "=https", "--max-time", "20", "--max-filesize", "16000000", "-A", "curl", "-o"])
        .arg(&tmp)
        .arg("--")
        .arg(&url)
        .status()
        .is_ok_and(|s| s.success());
    if done && std::fs::rename(&tmp, target).is_ok() {
        return Some(target.to_path_buf());
    }
    let _ = std::fs::remove_file(&tmp);
    None
}

pub fn watched(home: &Path) -> Vec<PathBuf> {
    LAUNCHERS.iter().map(|l| home.join(l.0).join("installations.jsonl")).collect()
}

pub fn find(places: &Places) -> Vec<Found> {
    let mut out = Vec::new();
    for (data, entries) in LAUNCHERS {
        let data = places.home.join(data);
        let Ok(text) = std::fs::read_to_string(data.join("installations.jsonl")) else { continue };
        let Some(entry) = entries.iter().find_map(|e| places.desktop_entry(e)) else { continue };
        let catalog: Value = std::fs::read(data.join("cache/prod/catalog-cache.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for record in installations(&text) {
            let (Some(uri), Some(dir)) = (address(&record), record["dir"].as_str().map(PathBuf::from)) else { continue };
            let artifact = record["artifactId"].as_str().unwrap_or_default();
            let item = &catalog["items"][record["itemId"].as_str().unwrap_or_default()]["item"];
            let engine = record["namespace"] == "ue" || record["isFab"] == true || artifact.starts_with("UE_");
            if engine || !item["mainGameItem"].is_null() || !dir.is_dir() {
                continue;
            }
            let Some(exec) = crate::launch::exec_uri(&entry, &uri) else { continue };
            let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let id = format!("epic-{artifact}");
            let image = |kinds: &[&str], size: (u32, u32), name: &str| {
                download(picture(item, kinds)?, size, &places.cache().join(format!("{id}@{name}.source")))
            };
            let art = Art {
                cover: image(&["DieselGameBoxTall", "OfferImageTall"], (600, 800), "tall"),
                splash: image(&["DieselGameBox", "DieselGameBoxWide", "OfferImageWide"], (1280, 720), "wide"),
                logo: image(&["DieselGameBoxLogo"], (560, 220), "title"),
                ..Art::default()
            };
            let exe = record["launchExecutable"].as_str().unwrap_or_default().replace('\\', "/");
            out.push(Found {
                game: Game {
                    id,
                    name: super::clean_name(item["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(&folder)),
                    source: Source::Epic,
                    exec,
                    dir: Some(dir),
                    windows: exe.rsplit('/').next().filter(|e| !e.is_empty()).map(str::to_lowercase).into_iter().collect(),
                    last_played: 0,
                    size: 0,
                    art: Art::default(),
                    hidden: false,
                },
                art,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vale_la_ultima_linea_y_los_complementos_no_salen() {
        let text = concat!(
            "{\"version\":1,\"entries\":3}\n",
            "{\"installationId\":\"a\",\"complete\":false,\"dir\":\"/x\"}\n",
            "{\"installationId\":\"b\",\"complete\":true,\"dir\":\"/y\"}\n",
            "{\"installationId\":\"c\",\"complete\":true,\"dir\":\"/x\",\"parentInstallationId\":\"a\"}\n",
            "{\"installationId\":\"a\",\"complete\":true,\"dir\":\"/z\"}\n",
            "{\"installationId\":\"b\",\"complete\":false,\"dir\":\"/y\"}\n",
            "{\"installationId\":\"d\",\"compl"
        );
        let all = installations(text);
        assert_eq!(all.iter().map(|r| r["dir"].as_str().unwrap()).collect::<Vec<_>>(), ["/z"]);
    }

    #[test]
    fn solo_imagenes_de_epic() {
        assert!(allowed("https://cdn1.epicgames.com/a/b.jpg"));
        assert!(allowed("https://media-cdn.epicgames.com?x"));
        for bad in ["http://cdn1.epicgames.com/a", "https://epicgames.com.malo.org/a", "https://malo.org/.epicgames.com", "file:///etc/passwd", "https://a@b.epicgames.com/"] {
            assert!(!allowed(bad), "{bad}");
        }
    }
}
