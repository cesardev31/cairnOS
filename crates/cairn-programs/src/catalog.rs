//! Catálogo del canal estable de Nixpkgs y traducción de un nombre a sus binarios.
use crate::net;
use crate::profile::{Program, store_name};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Canal estable. Se cambia aquí con cada versión de CairnOS.
const CHANNEL: &str = "26.11";

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub version: String,
    pub command: String,
    /// Vacío si se puede instalar; si no, el motivo.
    pub blocked: String,
    pub outputs: Vec<String>,
    pub description: String,
}

pub struct Catalog {
    entries: Vec<Entry>,
}

fn cache() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("falta HOME")?;
    let directory = PathBuf::from(home).join(".cache/cairn/programs");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    Ok(directory)
}

pub fn downloads() -> Result<PathBuf, String> {
    let directory = cache()?.join("descargas");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    Ok(directory)
}

/// Para los instaladores de fabricantes: aparte, porque `descargas` se vacía al
/// terminar de instalar programas de Nixpkgs.
pub fn installers() -> Result<PathBuf, String> {
    let cache = cache()?;
    for entry in fs::read_dir(&cache).into_iter().flatten().flatten() {
        let pid = entry.file_name().to_str().and_then(|n| n.strip_prefix("instaladores-")?.parse::<u32>().ok());
        if pid.is_some_and(|p| !PathBuf::from(format!("/proc/{p}")).exists()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    let directory = cache.join(format!("instaladores-{}", std::process::id()));
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    Ok(directory)
}

fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Nombres que la gente escribe y que en Nixpkgs se llaman de otra manera.
fn alias(name: &str) -> &str {
    match name {
        "python" => "python3",
        "node" | "npm" => "nodejs",
        "nvim" => "neovim",
        "rg" => "ripgrep",
        "rust" => "rustc",
        "golang" => "go",
        "code" => "vscodium",
        other => other,
    }
}

/// Programa del índice de Nixpkgs; `None` para los conjuntos internos.
fn entry(name: &str, p: &Value) -> Option<Entry> {
    // Los conjuntos internos (python3Packages.x…) no son programas sueltos.
    if name.contains('.') || name.contains(char::is_whitespace) {
        return None;
    }
    let meta = &p["meta"];
    let flag = |key: &str| meta[key].as_bool().unwrap_or(false);
    let blocked = if flag("unfree") {
        "es un programa propietario y Nixpkgs no lo distribuye ya compilado"
    } else if flag("insecure") {
        "tiene fallos de seguridad conocidos sin corregir"
    } else if flag("broken") || meta["available"].as_bool() == Some(false) {
        "no está disponible para este equipo"
    } else {
        ""
    };
    let mut outputs: Vec<String> = meta["outputsToInstall"]
        .as_array()
        .map(|a| a.iter().filter_map(|o| o.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    if outputs.is_empty() {
        outputs.push("out".into());
    }
    Some(Entry {
        name: name.to_owned(),
        version: one_line(p["version"].as_str().filter(|v| !v.is_empty()).unwrap_or("-")).replace(' ', "_"),
        command: one_line(meta["mainProgram"].as_str().unwrap_or("")),
        blocked: blocked.into(),
        outputs,
        description: one_line(meta["description"].as_str().unwrap_or("")),
    })
}

/// Lee el índice de Nixpkgs en flujo: cada paquete se convierte en `Entry` y se
/// suelta antes de leer el siguiente. Cargado entero como `Value` ocupaba varios
/// GB, y en un equipo de 4 GB dejaba el sistema sin memoria.
fn entries(reader: impl std::io::Read) -> Result<Vec<Entry>, String> {
    use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, Visitor};
    struct Packages;
    impl<'de> DeserializeSeed<'de> for Packages {
        type Value = Vec<Entry>;
        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Vec<Entry>, D::Error> {
            d.deserialize_map(self)
        }
    }
    impl<'de> Visitor<'de> for Packages {
        type Value = Vec<Entry>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("los paquetes de Nixpkgs")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Vec<Entry>, A::Error> {
            let mut list = Vec::new();
            while let Some(name) = map.next_key::<String>()? {
                let package: Value = map.next_value()?;
                list.extend(entry(&name, &package));
            }
            Ok(list)
        }
    }
    struct Root;
    impl<'de> Visitor<'de> for Root {
        type Value = Option<Vec<Entry>>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("el índice de Nixpkgs")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut packages = None;
            while let Some(key) = map.next_key::<String>()? {
                if key == "packages" {
                    packages = Some(map.next_value_seed(Packages)?);
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(packages)
        }
    }
    let mut json = serde_json::Deserializer::from_reader(std::io::BufReader::new(reader));
    let list = json
        .deserialize_map(Root)
        .map_err(|e| format!("catálogo dañado: {e}"))?
        .ok_or("catálogo con formato desconocido")?;
    if list.is_empty() {
        return Err("el catálogo llegó vacío".into());
    }
    Ok(list)
}

impl Catalog {
    /// Usa la copia local si tiene menos de un día, o la descarga.
    pub fn load(refresh: bool) -> Result<Self, String> {
        let file = cache()?.join(format!("catalogo-{CHANNEL}.tsv"));
        let fresh = fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age < Duration::from_secs(86400));
        if refresh || !fresh {
            match Self::download(&file) {
                Ok(()) => {}
                Err(e) if refresh || !file.exists() => return Err(e),
                Err(e) => eprintln!("No se pudo actualizar el catálogo ({e}); uso el guardado."),
            }
        }
        let text = fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let entries = text
            .lines()
            .filter_map(|line| {
                let f: Vec<&str> = line.split('\t').collect();
                let [name, version, command, blocked, outputs, description] = f[..] else { return None };
                Some(Entry {
                    name: name.into(),
                    version: version.into(),
                    command: command.into(),
                    blocked: blocked.into(),
                    outputs: outputs.split(' ').map(str::to_owned).collect(),
                    description: description.into(),
                })
            })
            .collect();
        Ok(Self { entries })
    }

    fn download(file: &PathBuf) -> Result<(), String> {
        eprintln!("Actualizando el catálogo…");
        let packed = net::get(&format!("https://channels.nixos.org/nixos-{CHANNEL}/packages.json.br"), 64 << 20)?;
        let reader = brotli_decompressor::Decompressor::new(packed.as_slice(), 1 << 16);
        let text: String = entries(reader)?
            .iter()
            .map(|e| {
                let outputs = e.outputs.join(" ");
                format!("{}\t{}\t{}\t{}\t{outputs}\t{}\n", e.name, e.version, e.command, e.blocked, e.description)
            })
            .collect();
        let temporary = file.with_extension("nuevo");
        fs::write(&temporary, text)
            .and_then(|_| fs::rename(&temporary, file))
            .map_err(|e| e.to_string())
    }

    pub fn find(&self, name: &str) -> Result<&Entry, String> {
        let wanted = alias(name);
        if let Some(entry) = self.entries.iter().find(|e| e.name == wanted) {
            return Ok(entry);
        }
        let mut near: Vec<&str> =
            self.entries.iter().filter(|e| e.command == name).map(|e| e.name.as_str()).collect();
        near.extend(self.search(name).iter().map(|e| e.name.as_str()));
        near.dedup();
        near.truncate(5);
        Err(if near.is_empty() {
            format!("no encontré «{name}». Prueba con: cairn search {name}")
        } else {
            format!("no encontré «{name}». ¿Será alguno de estos? {}", near.join(", "))
        })
    }

    /// Los más parecidos primero: nombre u orden exactos, comienzo, nombre, descripción.
    pub fn search(&self, query: &str) -> Vec<&Entry> {
        let query = query.to_lowercase();
        let mut found: Vec<(u8, usize, &Entry)> = self
            .entries
            .iter()
            .filter_map(|e| {
                let name = e.name.to_lowercase();
                let rank = if name == query || e.command == query {
                    0
                } else if name.starts_with(&query) {
                    1
                } else if name.contains(&query) {
                    2
                } else if e.description.to_lowercase().contains(&query) {
                    3
                } else {
                    return None;
                };
                Some((rank, name.len(), e))
            })
            .collect();
        found.sort_by_key(|(rank, length, e)| (*rank, *length, e.name.as_str()));
        found.into_iter().map(|(_, _, e)| e).collect()
    }
}

/// Binarios de x86_64 que compiló Hydra para un programa del canal estable.
pub fn resolve(entry: &Entry) -> Result<Program, String> {
    if !entry.blocked.is_empty() {
        return Err(format!("{}: {}", entry.name, entry.blocked));
    }
    // Neovim se arma al instalarlo con Nix; el programa ya compilado es este otro.
    let job = if entry.name == "neovim" { "neovim-unwrapped" } else { &entry.name };
    let url = format!(
        "https://hydra.nixos.org/job/nixos/release-{CHANNEL}/nixpkgs.{job}.x86_64-linux/latest-finished"
    );
    let body = net::get(&url, 16 << 20).map_err(|e| match e.as_str() {
        "no existe" => format!("{} no está compilado en Nixpkgs; no se puede instalar", entry.name),
        _ => e,
    })?;
    let json: Value = serde_json::from_slice(&body).map_err(|_| "respuesta inesperada de Nixpkgs")?;
    build(entry, &json)
}

fn build(entry: &Entry, json: &Value) -> Result<Program, String> {
    let outputs = &json["buildoutputs"];
    let mut paths = Vec::new();
    for output in &entry.outputs {
        if let Some(path) = outputs[output]["path"].as_str() {
            store_name(path).ok_or("ruta de paquete inválida")?;
            paths.push(path.to_owned());
        }
    }
    if paths.is_empty() {
        return Err(format!("{}: Nixpkgs no publicó sus binarios", entry.name));
    }
    // `nixname` es «nombre-versión»: la versión empieza en el primer «-» seguido de cifra.
    let full = json["nixname"].as_str().unwrap_or("");
    let version = full
        .char_indices()
        .find(|(i, c)| *c == '-' && full.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit))
        .map_or(entry.version.as_str(), |(i, _)| &full[i + 1..]);
    Ok(Program { name: entry.name.clone(), version: one_line(version).replace(' ', "_"), paths })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogo_y_busqueda() {
        let json = br#"{"version":2,"packages":{"git":{"version":"2","meta":{"mainProgram":"git","description":"control\tde versiones","available":true}},
            "gitui":{"version":"1","meta":{"available":true}},"neovim":{"version":"1","meta":{"mainProgram":"nvim","available":true}},
            "spotify":{"version":"1","meta":{"unfree":true}},"py.x":{"version":"1","meta":{}}},"commit":"x"}"#;
        let c = Catalog { entries: entries(&json[..]).unwrap() };
        assert!(entries(&br#"{"version":2}"#[..]).unwrap_err().contains("formato"));
        assert_eq!(c.entries.len(), 4);
        assert_eq!(c.search("git")[0].name, "git");
        assert_eq!(c.find("nvim").unwrap().name, "neovim");
        assert!(c.find("gitu").unwrap_err().contains("gitui"));
        assert!(resolve(c.find("spotify").unwrap()).unwrap_err().contains("propietario"));
        let built: Value = serde_json::from_str(
            r#"{"nixname":"git-2.56.1","buildoutputs":{"out":{"path":"/nix/store/b532kbnryf5cnyzrvbwvrzw0qp14vq5y-git-2.56.1"}}}"#,
        )
        .unwrap();
        assert_eq!(build(c.find("git").unwrap(), &built).unwrap().version, "2.56.1");
    }
}
