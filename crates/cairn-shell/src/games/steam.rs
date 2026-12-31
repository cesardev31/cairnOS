//! Juegos instalados con Steam, leídos de sus propios archivos: las bibliotecas
//! (`libraryfolders.vdf`), una ficha por juego (`appmanifest_<id>.acf`), los que
//! la persona añadió a mano (`shortcuts.vdf`) y las imágenes que ya descargó.
use std::path::{Path, PathBuf};

use super::{Art, Found, Game, Places, Source};

/// Donde puede estar Steam: el de Flathub y el de cualquier otro paquete.
const ROOTS: [&str; 4] = [
    ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    ".var/app/com.valvesoftware.Steam/.steam/steam",
    ".local/share/Steam",
    ".steam/steam",
];
const FLATPAK: &str = "com.valvesoftware.Steam";
/// Herramientas que Steam instala como si fueran juegos.
const TOOLS: [&str; 5] = ["Steam Linux Runtime", "Proton ", "Steamworks Common", "Steamworks Shared", "SteamVR"];

/// Valor del formato de texto de Valve: `"clave" "valor"` o `"clave" { … }`.
#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Text(String),
    Map(Vec<(String, Vdf)>),
}

impl Vdf {
    pub fn parse(text: &str) -> Self {
        let mut chars = text.chars().peekable();
        Self::Map(Self::map(&mut chars, 0))
    }

    fn map(chars: &mut std::iter::Peekable<std::str::Chars>, depth: usize) -> Vec<(String, Self)> {
        let mut out = Vec::new();
        let mut key: Option<String> = None;
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    let mut value = String::new();
                    while let Some(c) = chars.next() {
                        match c {
                            '"' => break,
                            '\\' => value.push(match chars.next() {
                                Some('n') => '\n',
                                Some('t') => '\t',
                                Some(c) => c,
                                None => break,
                            }),
                            c => value.push(c),
                        }
                    }
                    match key.take() {
                        Some(k) => out.push((k, Self::Text(value))),
                        None => key = Some(value),
                    }
                }
                // Un archivo roto no debe agotar la pila.
                '{' if depth < 32 => {
                    let inner = Self::map(chars, depth + 1);
                    out.push((key.take().unwrap_or_default(), Self::Map(inner)));
                }
                '{' | '}' => break,
                '/' if chars.peek() == Some(&'/') => {
                    chars.by_ref().find(|c| *c == '\n');
                }
                _ => {}
            }
        }
        out
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        self.entries().iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }
    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Self::Text(t) => Some(t),
            Self::Map(_) => None,
        }
    }
    fn number(&self, key: &str) -> u64 {
        self.text(key).and_then(|t| t.parse().ok()).unwrap_or(0)
    }
    pub fn entries(&self) -> &[(String, Self)] {
        match self {
            Self::Map(m) => m,
            Self::Text(_) => &[],
        }
    }

    /// La variante binaria (`shortcuts.vdf`): tipo, clave, valor.
    pub fn parse_binary(bytes: &[u8]) -> Option<Self> {
        let mut at = 0;
        Self::binary_map(bytes, &mut at, 0).map(Self::Map)
    }

    fn binary_map(b: &[u8], at: &mut usize, depth: usize) -> Option<Vec<(String, Self)>> {
        fn string(b: &[u8], at: &mut usize) -> Option<String> {
            let end = b[*at..].iter().position(|c| *c == 0)?;
            let s = String::from_utf8_lossy(&b[*at..*at + end]).into_owned();
            *at += end + 1;
            Some(s)
        }
        let mut out = Vec::new();
        while let Some(&kind) = b.get(*at) {
            *at += 1;
            if kind == 8 {
                return Some(out);
            }
            let key = string(b, at)?;
            let value = match kind {
                0 if depth < 32 => Self::Map(Self::binary_map(b, at, depth + 1)?),
                1 => Self::Text(string(b, at)?),
                2 => {
                    let v = u32::from_le_bytes(b.get(*at..*at + 4)?.try_into().ok()?);
                    *at += 4;
                    Self::Text(v.to_string())
                }
                7 => {
                    let v = u64::from_le_bytes(b.get(*at..*at + 8)?.try_into().ok()?);
                    *at += 8;
                    Self::Text(v.to_string())
                }
                _ => return None,
            };
            out.push((key, value));
        }
        // El mapa de fuera puede acabar con el archivo.
        (depth == 0).then_some(out)
    }
}

/// Instalaciones de Steam, sin repetir las que son un enlace a otra.
fn roots(home: &Path) -> Vec<(PathBuf, bool)> {
    let mut out: Vec<(PathBuf, bool)> = Vec::new();
    for (i, root) in ROOTS.iter().enumerate() {
        if let Ok(path) = home.join(root).canonicalize()
            && path.join("steamapps").is_dir()
            && !out.iter().any(|(p, _)| *p == path)
        {
            out.push((path, i < 2));
        }
    }
    out
}

fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let text = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    if let Some(folders) = Vdf::parse(&text).get("libraryfolders") {
        for (_, folder) in folders.entries() {
            if let Some(path) = folder.text("path").and_then(|p| Path::new(p).canonicalize().ok())
                && !out.contains(&path)
            {
                out.push(path);
            }
        }
    }
    out
}

/// Archivos cuyo cambio indica que hay o falta un juego.
pub fn watched(home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for (root, _) in roots(home) {
        out.extend(libraries(&root).iter().map(|l| l.join("steamapps")));
        out.push(root.join("steamapps/libraryfolders.vdf"));
        out.extend(users(&root).into_iter().map(|u| u.join("config/shortcuts.vdf")));
    }
    out
}

fn users(root: &Path) -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir(root.join("userdata")) else { return Vec::new() };
    dir.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// Orden que abre `uri` con el Steam que tiene el juego, sin mostrar su ventana.
fn command(places: &Places, flatpak: bool, uri: &str) -> Vec<String> {
    let entry = places.desktop_entry(if flatpak { FLATPAK } else { "steam" });
    let mut args = entry.and_then(|e| crate::launch::exec_uri(&e, uri)).unwrap_or_else(|| {
        if flatpak {
            vec!["cairn".into(), "run".into(), FLATPAK.into(), uri.into()]
        } else {
            vec!["steam".into(), uri.into()]
        }
    });
    // Delante del `@@u` de Flatpak, si lo hay: es de Steam y no una dirección.
    let at = args.iter().position(|a| a.starts_with("@@") || a == uri).unwrap_or(args.len());
    args.insert(at, "-silent".into());
    args
}

fn is_tool(id: u64, name: &str, dir: &Path) -> bool {
    id == 228_980 || TOOLS.iter().any(|t| name.starts_with(t)) || dir.join("toolmanifest.vdf").is_file()
}

/// Los programas para Linux que trae un juego: sus ventanas se llaman como ellos, y no
/// `steam_app_<id>` como las de los juegos de Windows. Solo se miran las primeras carpetas:
/// los datos pueden ser miles de archivos en un disco lento.
fn programs(dir: &Path) -> Vec<String> {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let (mut out, mut seen) = (Vec::new(), 0);
    let mut pending = std::collections::VecDeque::from([(dir.to_path_buf(), 0)]);
    while let Some((dir, depth)) = pending.pop_front() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 4000 {
                return out;
            }
            let (Ok(kind), Ok(name)) = (e.file_type(), e.file_name().into_string()) else { continue };
            if kind.is_dir() {
                if depth < 3 {
                    pending.push_back((e.path(), depth + 1));
                }
                continue;
            }
            let library = name.ends_with(".so") || name.contains(".so.");
            if !kind.is_file() || library || out.contains(&name) || !e.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
                continue;
            }
            let mut start = [0; 4];
            if std::fs::File::open(e.path()).and_then(|mut f| f.read_exact(&mut start)).is_ok() && start == *b"\x7fELF" {
                out.push(name);
            }
        }
    }
    out
}

/// Imágenes de un juego: las que eligió la persona mandan sobre las de la tienda.
fn art(root: &Path, id: u64) -> Art {
    let cache = root.join("appcache/librarycache");
    let mut files: Vec<PathBuf> = Vec::new();
    let mut pending = vec![(cache.join(id.to_string()), 0)];
    while let Some((dir, depth)) = pending.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                if depth < 2 {
                    pending.push((path, depth + 1));
                }
            } else {
                files.push(path);
            }
        }
    }
    let named = |names: &[&str]| {
        names.iter().find_map(|n| {
            // Hasta 2024 estaban todas juntas, con el id delante.
            let old = cache.join(format!("{id}_{n}"));
            files.iter().find(|p| p.file_name().is_some_and(|f| f == *n)).cloned().or_else(|| old.is_file().then_some(old))
        })
    };
    let grids: Vec<PathBuf> = users(root).into_iter().map(|u| u.join("config/grid")).collect();
    let chosen = |suffix: &str| {
        grids.iter().find_map(|g| ["png", "jpg", "jpeg"].iter().map(|e| g.join(format!("{id}{suffix}.{e}"))).find(|p| p.is_file()))
    };
    Art {
        cover: chosen("p").or_else(|| named(&["library_600x900_2x.jpg", "library_600x900.jpg", "library_capsule_2x.jpg", "library_capsule.jpg"])),
        hero: chosen("_hero").or_else(|| named(&["library_hero.jpg"])),
        logo: chosen("_logo").or_else(|| named(&["logo.png"])),
        splash: named(&["library_header.jpg", "header.jpg"]),
        ..Art::default()
    }
}

pub fn find(places: &Places) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for (root, flatpak) in roots(&places.home) {
        for library in libraries(&root) {
            for e in std::fs::read_dir(library.join("steamapps")).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
                let doc = Vdf::parse(&text);
                let Some(app) = doc.get("AppState") else { continue };
                let (id, title) = (app.number("appid"), app.text("name").unwrap_or_default());
                let dir = library.join("steamapps/common").join(app.text("installdir").unwrap_or_default());
                // El 4 de `StateFlags` es «instalado del todo».
                if id == 0 || title.is_empty() || app.number("StateFlags") & 4 == 0 || is_tool(id, title, &dir) {
                    continue;
                }
                out.push(Found {
                    game: Game {
                        // Así se llama también la ventana de los de Windows.
                        id: format!("steam_app_{id}"),
                        name: super::clean_name(title),
                        source: Source::Steam,
                        exec: command(places, flatpak, &format!("steam://rungameid/{id}")),
                        windows: programs(&dir),
                        dir: Some(dir),
                        last_played: app.number("LastPlayed"),
                        size: app.number("SizeOnDisk"),
                        art: Art::default(),
                        hidden: false,
                    },
                    art: art(&root, id),
                });
            }
        }
        for user in users(&root) {
            let doc = std::fs::read(user.join("config/shortcuts.vdf")).ok().and_then(|b| Vdf::parse_binary(&b));
            for (_, s) in doc.as_ref().and_then(|d| d.get("shortcuts")).map_or(&[][..], Vdf::entries) {
                let (id, title) = (s.number("appid"), s.text("AppName").unwrap_or_default());
                if id == 0 || title.is_empty() {
                    continue;
                }
                let mut art = art(&root, id);
                art.icon = s.text("icon").map(|i| PathBuf::from(i.trim_matches('"'))).filter(|p| p.is_file());
                out.push(Found {
                    game: Game {
                        id: format!("steam_app_{id}"),
                        name: super::clean_name(title),
                        source: Source::Steam,
                        exec: command(places, flatpak, &format!("steam://rungameid/{}", (id << 32) | 0x0200_0000)),
                        dir: s.text("StartDir").map(|d| PathBuf::from(d.trim_matches('"'))).filter(|d| d.is_dir()),
                        windows: s.text("Exe").and_then(|e| e.trim_matches('"').rsplit(['/', '\\']).next()).filter(|e| !e.is_empty()).map(str::to_string).into_iter().collect(),
                        last_played: s.number("LastPlayTime"),
                        size: 0,
                        art: Art::default(),
                        hidden: false,
                    },
                    art,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texto_de_valve() {
        let doc = Vdf::parse("\"AppState\"\n{\n\t\"appid\"\t\t\"10\"\n // nota\n\t\"name\"\t\"A \\\"B\\\"\"\n\t\"Mapa\" { \"x\" \"1\" }\n}\n");
        let app = doc.get("appstate").unwrap();
        assert_eq!((app.number("appid"), app.text("name")), (10, Some("A \"B\"")));
        assert_eq!(app.get("mapa").unwrap().text("X"), Some("1"));
        // Roto o hostil: no se cae.
        Vdf::parse("\"a\" { \"b");
        Vdf::parse(&"{".repeat(100_000));
    }

    #[test]
    fn binario_de_valve() {
        let mut b = b"\x00shortcuts\x00\x000\x00\x02appid\x00".to_vec();
        b.extend(3_000_000_000u32.to_le_bytes());
        b.extend(b"\x01AppName\x00Mi juego\x00\x08\x08\x08");
        let doc = Vdf::parse_binary(&b).unwrap();
        let first = &doc.get("shortcuts").unwrap().entries()[0].1;
        assert_eq!((first.number("appid"), first.text("appname")), (3_000_000_000, Some("Mi juego")));
        for n in 0..b.len() {
            Vdf::parse_binary(&b[..n]);
        }
    }
}
