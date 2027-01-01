//! Biblioteca de juegos: junta los de Steam, Epic Games y Xbox (Nexus Launcher) y las
//! apps que se declaran juego, vengan de donde vengan.
//!
//! Mirar los discos puede tardar (el de los juegos suele ser mecánico y estar
//! dormido), así que lo hace un proceso aparte, `cairn-games --scan`, que deja
//! la lista y las imágenes ya reducidas en `~/.cache/cairn/games`. El shell y la
//! app Juegos solo leen eso.
//!
//! Qué es un juego, en orden: lo que dijo la persona (`~/.config/cairn/games.conf`),
//! lo que instaló una tienda de juegos, y las entradas de la categoría `Game`
//! que no sean una tienda, un lanzador ni un emulador.
mod art;
pub mod closing;
mod epic;
mod nexus;
pub mod shelf;
mod steam;
#[cfg(test)]
mod tests;
pub(crate) mod ui;

use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::app_categories::Category;
use crate::apps::{AppEntry, Play};
pub use ui::run;

/// Cambia cuando cambia lo que se guarda: obliga a mirar de nuevo.
const FORMAT: &str = "4";

/// Entradas de la categoría `Game` que abren juegos pero no son uno.
const LAUNCHERS: [&str; 16] = [
    "com.valvesoftware.Steam", "steam", "org.xodusgaming.nexus", "com.heroicgameslauncher.hgl", "net.lutris.Lutris",
    "com.usebottles.bottles", "io.itch.itch", "io.github.sharkwouter.Minigalaxy", "page.kramo.Cartridges",
    "com.epicgames.launcher", "epic-games-launcher", "EpicGamesLauncher", "io.github.achetagames.epic_asset_manager",
    "com.vysp3r.ProtonPlus", "net.davidotek.pupgui2", "com.moonlight_stream.Moonlight",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Steam,
    Epic,
    Xbox,
    App,
}

impl Source {
    pub const ALL: [Self; 4] = [Self::Steam, Self::Epic, Self::Xbox, Self::App];

    pub fn id(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Epic => "epic",
            Self::Xbox => "xbox",
            Self::App => "app",
        }
    }
    /// Nombre de la tienda; las apps sueltas no son de ninguna.
    pub fn store(self) -> Option<&'static str> {
        match self {
            Self::Steam => Some("Steam"),
            Self::Epic => Some("Epic Games"),
            Self::Xbox => Some("Xbox"),
            Self::App => None,
        }
    }
}

/// Imágenes de un juego. Al buscarlo son los archivos de la tienda; en la
/// biblioteca, las copias reducidas (solo `cover`, `hero`, `logo` e `icon`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Art {
    /// Vertical, 2:3.
    pub cover: Option<PathBuf>,
    pub square: Option<PathBuf>,
    /// Apaisada con el título dentro.
    pub splash: Option<PathBuf>,
    /// Apaisada sin texto.
    pub hero: Option<PathBuf>,
    /// Título con fondo transparente.
    pub logo: Option<PathBuf>,
    pub icon: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    /// También es su id en el Dock y el lanzador.
    pub id: String,
    pub name: String,
    pub source: Source,
    pub exec: Vec<String>,
    pub dir: Option<PathBuf>,
    /// Otros `app_id` que puede tener su ventana, además del propio `id`.
    pub windows: Vec<String>,
    /// Segundos desde 1970; 0 si nunca.
    pub last_played: u64,
    pub size: u64,
    pub art: Art,
    /// La persona dijo que no es un juego.
    pub hidden: bool,
}

pub struct Found {
    pub game: Game,
    pub art: Art,
}

/// Dónde está cada cosa: las pruebas usan un árbol propio.
#[derive(Debug, Clone)]
pub struct Places {
    pub home: PathBuf,
    pub data: Vec<PathBuf>,
}

impl Places {
    pub fn user() -> Option<Self> {
        Some(Self { home: PathBuf::from(std::env::var_os("HOME")?), data: crate::apps::data_dirs() })
    }
    fn cache(&self) -> PathBuf {
        self.home.join(".cache/cairn/games")
    }
    fn library(&self) -> PathBuf {
        self.cache().join("library.json")
    }
    fn choices(&self) -> PathBuf {
        self.home.join(".config/cairn/games.conf")
    }
    fn played(&self) -> PathBuf {
        self.home.join(".local/state/cairn/games-played")
    }
    fn applications(&self) -> Vec<PathBuf> {
        self.data.iter().map(|d| d.join("applications")).collect()
    }
    /// Texto de la entrada de escritorio `id`.
    pub fn desktop_entry(&self, id: &str) -> Option<String> {
        self.applications().iter().find_map(|d| std::fs::read_to_string(d.join(format!("{id}.desktop"))).ok())
    }
}

/// Sin las marcas legales, que solo estorban al leer y al buscar.
pub fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !matches!(c, '™' | '®' | '©')).collect();
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Segundos de la última modificación; 0 si no existe.
fn modified(path: &Path) -> u64 {
    let time = std::fs::metadata(path).and_then(|m| m.modified());
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

fn write_atomic(path: &Path, text: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Lo que dijo la persona de cada app: `yes <id>` o `no <id>`.
fn choices(places: &Places) -> HashMap<String, bool> {
    let text = std::fs::read_to_string(places.choices()).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let (word, id) = l.trim().split_once(' ')?;
            Some((id.trim().to_string(), match word { "yes" => true, "no" => false, _ => return None }))
        })
        .collect()
}

pub fn choose(places: &Places, id: &str, game: bool) -> std::io::Result<()> {
    let mut all: Vec<_> = choices(places).into_iter().filter(|(k, _)| k != id).collect();
    all.push((id.to_string(), game));
    all.sort();
    // Que no lo siga reteniendo en Juegos un «Mover a…» de antes.
    if !game && crate::app_categories::chosen(&places.home).get(id) == Some(&Category::Games) {
        crate::app_categories::choose(&places.home, id, None)?;
    }
    let text: String = all.iter().map(|(id, yes)| format!("{} {id}\n", if *yes { "yes" } else { "no" })).collect();
    write_atomic(&places.choices(), text.as_bytes())
}

/// Última partida lanzada desde CairnOS: `<segundos> <id>`.
fn played(places: &Places) -> HashMap<String, u64> {
    let text = std::fs::read_to_string(places.played()).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once(' ')).filter_map(|(at, id)| Some((id.to_string(), at.parse().ok()?))).collect()
}

/// Apunta que se acaba de abrir `id`, si está en la biblioteca.
pub fn note_played(places: &Places, id: &str) {
    if !library(places).iter().any(|g| g.id == id) {
        return;
    }
    let mut all = played(places);
    all.insert(id.to_string(), std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by(|a, b| b.1.cmp(&a.1));
    let text: String = all.iter().take(500).map(|(id, at)| format!("{at} {id}\n")).collect();
    if let Err(e) = write_atomic(&places.played(), text.as_bytes()) {
        eprintln!("cairn-games: {e}");
    }
}

/// ¿Es un juego según su entrada de escritorio?
fn declared(app: &AppEntry) -> bool {
    let mut categories = app.categories.split(';').map(str::trim);
    categories.clone().any(|c| c == "Game")
        && !categories.any(|c| c == "Emulator" || c == "PackageManager")
        && crate::launch::desktop_id(&app.id).is_none()
        && !LAUNCHERS.contains(&app.desktop_id.as_str())
}

/// Accesos directos a un juego que ya sale por su tienda.
fn shortcut(app: &AppEntry) -> bool {
    app.exec.iter().any(|a| a.starts_with("steam://rungameid/") || a.starts_with("com.epicgames.launcher://apps/") || a == "--launch-game" || a == "--open-game")
}

fn find(places: &Places) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    let choices = choices(places);
    let apps = crate::apps::catalog_in(&places.applications(), &crate::apps::language());
    let others: Vec<AppEntry> = apps.iter().filter(|a| !shortcut(a)).cloned().collect();
    let apps = apps.into_iter().filter(|a| !shortcut(a) && (declared(a) || choices.get(&a.id) == Some(&true)));
    let apps = apps.map(|a| Found {
        art: Art { icon: a.icon.as_deref().and_then(|i| crate::app_icons::find(i, &places.data)), ..Art::default() },
        game: Game {
            id: a.id,
            name: clean_name(&a.name),
            source: Source::App,
            exec: a.exec,
            dir: None,
            windows: a.wm_class,
            last_played: 0,
            size: 0,
            art: Art::default(),
            hidden: false,
        },
    });
    for found in steam::find(places).into_iter().chain(epic::find(places)).chain(nexus::find(places)).chain(apps) {
        let mut found = found;
        if found.game.source != Source::App {
            // Un programa del juego que se llama como una app instalada es de la app.
            found.game.windows.retain(|w| crate::launch::dock_app_id(w).is_none() && crate::apps::dock_id_for(w, &others) == *w);
        }
        if !out.iter().any(|f| f.game.id == found.game.id) {
            out.push(found);
        }
    }
    out
}

/// Huella barata de todo lo que puede cambiar la lista.
fn stamp(places: &Places) -> String {
    let mut watched = steam::watched(&places.home);
    watched.extend(epic::watched(&places.home));
    watched.extend(nexus::watched(&places.home));
    watched.extend(places.applications());
    watched.push(places.choices());
    let mut text = format!("{FORMAT} {}", crate::apps::language());
    for path in watched {
        let time = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        text.push_str(&format!("\n{} {}", time.map_or(0, |t| t.as_nanos()), path.display()));
    }
    crate::thumbnails::md5(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn read(places: &Places) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(places.library()).ok()?).ok()
}

/// ¿Cambió algo desde la última vez que se miró?
pub fn outdated(places: &Places) -> bool {
    read(places).is_none_or(|doc| doc["stamp"].as_str() != Some(&stamp(places)))
}

/// Busca los juegos, prepara sus imágenes y guarda la biblioteca.
pub fn scan(places: &Places) -> std::io::Result<usize> {
    // La huella, antes de mirar: si algo cambia a mitad, la próxima vez se repite.
    let stamp = stamp(places);
    let found = find(places);
    let cache = places.cache();
    std::fs::create_dir_all(&cache)?;
    let mut games = Vec::new();
    for Found { game, art } in found {
        let art = art::store(&art, &game.id, &cache);
        let path = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().into_owned());
        games.push(serde_json::json!({
            "id": game.id, "name": game.name, "source": game.source.id(), "exec": game.exec,
            "dir": path(&game.dir), "windows": game.windows, "played": game.last_played, "size": game.size,
            "cover": path(&art.cover), "hero": path(&art.hero), "logo": path(&art.logo), "icon": path(&art.icon),
        }));
    }
    let ids: Vec<&str> = games.iter().filter_map(|g| g["id"].as_str()).collect();
    art::forget_others(&ids, &cache);
    let count = games.len();
    write_atomic(&places.library(), serde_json::json!({ "stamp": stamp, "games": games }).to_string().as_bytes())?;
    // Para el compositor, que solo necesita saber qué ventanas son de un juego.
    let windows: String = library(places)
        .iter()
        .flat_map(|g| {
            let word = if g.hidden { "no" } else { "yes" };
            std::iter::once(&g.id).chain(&g.windows).map(move |name| format!("{word} {name}\n"))
        })
        .collect();
    write_atomic(&crate::game_meter::windows_path(&places.home), windows.as_bytes())?;
    Ok(count)
}

/// La biblioteca guardada: lo último jugado primero y el resto por nombre.
pub fn library(places: &Places) -> Vec<Game> {
    let Some(doc) = read(places) else { return Vec::new() };
    let (choices, played) = (choices(places), played(places));
    let mut games: Vec<Game> = doc["games"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let path = |key: &str| g[key].as_str().map(PathBuf::from);
            let id = g["id"].as_str()?.to_string();
            Some(Game {
                name: g["name"].as_str()?.to_string(),
                source: Source::ALL.into_iter().find(|s| g["source"] == s.id()).unwrap_or(Source::App),
                exec: g["exec"].as_array()?.iter().filter_map(|a| a.as_str().map(str::to_string)).collect(),
                dir: path("dir"),
                windows: g["windows"].as_array().into_iter().flatten().filter_map(|w| w.as_str().map(str::to_string)).collect(),
                last_played: g["played"].as_u64().unwrap_or(0).max(played.get(&id).copied().unwrap_or(0)),
                size: g["size"].as_u64().unwrap_or(0),
                art: Art { cover: path("cover"), hero: path("hero"), logo: path("logo"), icon: path("icon"), ..Art::default() },
                hidden: choices.get(&id) == Some(&false),
                id,
            })
        })
        .filter(|g| !g.exec.is_empty())
        .collect();
    games.sort_by_cached_key(|g| (std::cmp::Reverse(g.last_played), crate::apps::normalize(&g.name)));
    games
}

/// Mira de nuevo en segundo plano, si hace falta, sin ocupar al que llama.
pub fn refresh(force: bool) {
    // Pedidos sin atender: solo mira un hilo y repite si llegan más mientras tanto.
    static ASKED: std::sync::Mutex<(bool, u32)> = std::sync::Mutex::new((false, 0));
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let working = asked.1 > 0;
    *asked = (asked.0 || force, asked.1 + 1);
    drop(asked);
    if working {
        return;
    }
    std::thread::spawn(move || {
        loop {
            let (force, seen) = {
                let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
                (std::mem::take(&mut asked.0), asked.1)
            };
            if let Some(places) = Places::user()
                && (force || outdated(&places))
                && let Err(e) = std::process::Command::new("cairn-games").arg("--scan").stdout(std::process::Stdio::null()).status()
            {
                eprintln!("cairn-games: {e}");
            }
            let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
            if asked.1 == seen {
                asked.1 = 0;
                return;
            }
            // Los que llegaron durante la búsqueda se atienden juntos.
            asked.1 = 1;
        }
    });
}

/// Catálogo del lanzador: las apps y los juegos de las tiendas, que no tienen
/// entrada propia, cada uno en la categoría que dice la persona o la suya.
pub fn catalog() -> Vec<AppEntry> {
    let mut apps = crate::apps::catalog();
    if let Some(places) = Places::user() {
        add_to(&mut apps, library(&places));
        sort_out(&mut apps, &crate::app_categories::chosen(&places.home));
    }
    apps
}

fn sort_out(apps: &mut [AppEntry], chosen: &HashMap<String, Category>) {
    for app in apps {
        // Los de la biblioteca están siempre en Juegos.
        if app.game.is_none() && let Some(category) = chosen.get(&app.id) {
            app.category = *category;
        }
    }
}

/// «Mover a…» en la caja de apps. Llevar algo a Juegos lo mete en la
/// biblioteca, y sacarlo de ahí lo quita.
pub fn move_to(id: &str, category: Category) {
    let Some(places) = Places::user() else { return };
    if let Err(e) = crate::app_categories::choose(&places.home, id, Some(category)) {
        eprintln!("cairn-shell: {}: {e}", crate::app_categories::path(&places.home).display());
    }
    if is_game(id).is_some_and(|game| game != (category == Category::Games)) {
        mark(id, category == Category::Games);
    }
}

fn add_to(apps: &mut Vec<AppEntry>, games: Vec<Game>) {
    let before = apps.len();
    for g in games {
        let play = (!g.hidden).then(|| Play { cover: g.art.cover.clone(), last: g.last_played });
        if let Some(app) = apps.iter_mut().find(|a| a.id == g.id) {
            app.game = play;
            // Quitado de Juegos: vuelve a donde estaría si no lo fuera.
            app.category = if g.hidden { Category::of("", &app.categories.replace("Game", "")) } else { Category::Games };
            continue;
        }
        // Con un acceso directo ya hecho (los crean las tiendas) no sale dos veces.
        if let Some(app) = apps.iter_mut().find(|a| g.exec.iter().any(|x| x.contains("://") && a.exec.contains(x))) {
            app.game = play;
            app.wm_class.push(g.id);
            app.wm_class.extend(g.windows);
            continue;
        }
        if g.source == Source::App {
            continue;
        }
        apps.push(AppEntry {
            desktop_id: g.id.clone(),
            id: g.id,
            name: g.name,
            generic: String::new(),
            keywords: format!("{} {}", crate::i18n::tr("Juego"), g.source.store().unwrap_or_default()),
            exec: g.exec,
            wm_class: g.windows,
            icon: g.art.icon.map(|p| p.to_string_lossy().into_owned()),
            category: if g.hidden { Category::Utilities } else { Category::Games },
            categories: "Game;".into(),
            game: play,
        });
    }
    if apps.len() > before {
        apps.sort_by_key(|a| crate::apps::normalize(&a.name));
    }
}

/// ¿Está `id` en la biblioteca? `None` si no se puede elegir (una app de CairnOS o una tienda).
pub fn is_game(id: &str) -> Option<bool> {
    if crate::launch::desktop_id(id).is_some() || LAUNCHERS.contains(&id) {
        return None;
    }
    Some(library(&Places::user()?).iter().any(|g| g.id == id && !g.hidden))
}

/// El juego de la biblioteca al que pertenece una ventana.
fn owner(games: Vec<Game>, app: &str) -> Option<Game> {
    let same = |id: &str| id.trim_end_matches(".desktop").eq_ignore_ascii_case(app);
    games.into_iter().find(|g| same(&g.id) || g.windows.iter().any(|w| same(w)))
}

/// Nombre de las ventanas de Windows que no traen el suyo: así llegan todas las de Nexus.
const NAMELESS: &str = "steam_app_0";

/// El juego de una ventana sin nombre propio, por su título. Muchos lo acortan:
/// «Hollow Knight» es «Hollow Knight: Voidheart Edition».
pub fn by_title(app: &str, title: &str, catalog: &[AppEntry]) -> Option<String> {
    if app != NAMELESS {
        return None;
    }
    titled(title, catalog.iter().filter(|a| a.game.is_some()).map(|a| (a.id.as_str(), a.name.as_str())))
}

fn titled<'a>(title: &str, games: impl Iterator<Item = (&'a str, &'a str)>) -> Option<String> {
    let title = crate::apps::normalize(&clean_name(title));
    let begins = |name: &str| title.chars().count() > 3 && name.strip_prefix(&title).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric));
    let games: Vec<(&str, String)> = games.map(|(id, name)| (id, crate::apps::normalize(&clean_name(name)))).collect();
    let same = games.iter().find(|(_, name)| *name == title && !title.is_empty());
    same.or_else(|| games.iter().find(|(_, name)| begins(name))).map(|(id, _)| id.to_string())
}

/// Lo que es una ventana para la consola.
#[derive(Debug, Clone, PartialEq)]
pub enum Window {
    /// Un juego de la biblioteca.
    Known(String),
    /// Un juego que la biblioteca no conoce.
    Unknown,
    /// Otra cosa, también un juego que la persona dijo que no lo es.
    Other,
}

pub fn window(games: &[Game], app: &str, title: &str) -> Window {
    let same = |id: &str| id.trim_end_matches(".desktop").eq_ignore_ascii_case(app);
    let found = games.iter().find(|g| same(&g.id) || g.windows.iter().any(|w| same(w)));
    let by_title = || titled(title, games.iter().map(|g| (g.id.as_str(), g.name.as_str()))).filter(|_| app == NAMELESS);
    match found.map(|g| g.id.clone()).or_else(by_title) {
        Some(id) if games.iter().any(|g| g.id == id && g.hidden) => Window::Other,
        Some(id) => Window::Known(id),
        None if crate::game_meter::windows_game(app) => Window::Unknown,
        None => Window::Other,
    }
}

/// El juego que se está ejecutando, por su carpeta: algún programa trabaja en ella o la lleva
/// en su orden. Sirve para las ventanas que no dicen de quién son, como los avisos de un juego
/// de Windows («Error»). Con varios a la vez no se sabe.
pub fn running(proc: &Path, games: &[Game]) -> Option<String> {
    let mut found: Option<&Game> = None;
    for entry in std::fs::read_dir(proc).ok()?.flatten().filter(|e| e.file_name().as_encoded_bytes().iter().all(u8::is_ascii_digit)) {
        let place = std::fs::read_link(entry.path().join("cwd")).unwrap_or_default();
        let order = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let inside = |dir: &Path| place.starts_with(dir) || order.split(|b| *b == 0).any(|a| Path::new(std::ffi::OsStr::from_bytes(a)).starts_with(dir));
        let Some(game) = games.iter().find(|g| g.dir.as_deref().is_some_and(inside)) else { continue };
        if found.is_some_and(|f| f.id != game.id) {
            return None;
        }
        found = Some(game);
    }
    found.map(|g| g.id.clone())
}

/// Una partida guardada por el medidor, con el nombre del juego.
#[derive(Debug, Clone, PartialEq)]
pub struct Played {
    pub name: String,
    pub started: u64,
    pub seconds: f64,
    pub fps: f64,
    pub low: f64,
}

/// Las últimas partidas, la más reciente primero.
pub fn sessions(text: &str, games: &[Game], most: usize) -> Vec<Played> {
    text.lines()
        .rev()
        .filter_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            let app = v["app"].as_str()?;
            // Quien no se reconoce por su ventana, por su título; y si no, el título mismo.
            let title = clean_name(v["title"].as_str().unwrap_or_default());
            let named = || games.iter().find(|g| crate::apps::normalize(&g.name) == crate::apps::normalize(&title)).cloned();
            let name = owner(games.to_vec(), app).or_else(named).map(|g| g.name);
            let plain = app.strip_suffix(".exe").or(app.strip_suffix(".EXE")).unwrap_or(app);
            Some(Played {
                name: name.unwrap_or_else(|| if title.is_empty() { plain.to_string() } else { title }),
                started: v["started"].as_u64()?,
                seconds: v["seconds"].as_f64()?,
                fps: v["fps"].as_f64()?,
                low: v["low"].as_f64()?,
            })
        })
        .take(most)
        .collect()
}

/// Las de esta persona.
pub fn last_sessions(most: usize) -> Vec<Played> {
    let text = crate::game_meter::sessions_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let games = Places::user().filter(|_| !text.is_empty()).map(|p| library(&p)).unwrap_or_default();
    sessions(&text, &games, most)
}

/// Que algo es un juego, o no, desde cualquier menú.
pub fn mark(id: &str, game: bool) {
    let Some(places) = Places::user() else { return };
    match choose(&places, id, game) {
        Ok(()) => refresh(true),
        Err(e) => eprintln!("cairn-games: {}: {e}", places.choices().display()),
    }
}
