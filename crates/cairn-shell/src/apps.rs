//! Catálogo de aplicaciones instaladas a partir de sus entradas de escritorio
//! (`/usr/share/applications`, `~/.local/share/applications`).
//!
//! Cada app se identifica en el dock y el lanzador por su id de dock: el nombre
//! corto de las apps del sistema (`terminal`, `archivos`…) o el id de su
//! entrada de escritorio (`org.xfce.mousepad`).

use std::path::{Path, PathBuf};

use crate::app_categories::Category;

/// Entradas que no se listan: la Terminal ya tiene la suya (`org.cairnos.Terminal`).
const HIDDEN: [&str; 3] = ["foot", "footclient", "foot-server"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppEntry {
    /// Id de dock (nombre corto del sistema o id de la entrada).
    pub id: String,
    pub desktop_id: String,
    pub name: String,
    pub generic: String,
    pub keywords: String,
    pub exec: Vec<String>,
    pub wm_class: Option<String>,
    /// Clave `Icon=`: nombre en el tema de iconos o ruta absoluta.
    pub icon: Option<String>,
    /// Clave `Categories=` tal cual (`Game;ActionGame;`).
    pub categories: String,
    pub category: Category,
    /// Está en la biblioteca de juegos.
    pub game: Option<Play>,
}

/// Lo que la caja de apps enseña de un juego además del nombre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Play {
    /// Portada vertical ya reducida.
    pub cover: Option<PathBuf>,
    /// Segundos desde 1970; 0 si nunca.
    pub last: u64,
}

impl AppEntry {
    /// ¿Coincide con la búsqueda? Ignora mayúsculas y tildes; mira nombre,
    /// nombre genérico y palabras clave.
    pub fn matches(&self, query: &str) -> bool {
        let query = normalize(query.trim());
        if query.is_empty() {
            return true;
        }
        let haystack = normalize(&format!("{} {} {}", self.name, self.generic, self.keywords));
        query.split_whitespace().all(|word| haystack.contains(word))
    }

    /// Puntuación para ordenar resultados: primero las que empiezan por la búsqueda.
    pub fn rank(&self, query: &str) -> u8 {
        let (name, query) = (normalize(&self.name), normalize(query.trim()));
        if query.is_empty() || name.starts_with(&query) {
            0
        } else if name.split_whitespace().any(|w| w.starts_with(&query)) {
            1
        } else {
            2
        }
    }
}

/// Minúsculas sin tildes ni diéresis.
pub fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

/// Id corto de una app del sistema a partir del id de su entrada.
pub fn system_id(desktop_id: &str) -> Option<&'static str> {
    [
        "archivos", "instalar", "navegador", "fotos", "codigo", "terminal", "notas",
        "calculadora", "juegos", "monitor", "tienda", "ajustes",
    ]
    .into_iter()
    .find(|app| crate::launch::desktop_id(app) == Some(desktop_id))
}

/// Analiza una entrada; `None` si no es una aplicación visible.
pub fn parse(desktop_id: &str, text: &str, lang: &str) -> Option<AppEntry> {
    let mut in_entry = false;
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry && let Some((k, v)) = line.split_once('=') {
            fields.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let get = |key: &str| fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    // `Name[es_CO]`, luego `Name[es]`, luego `Name`.
    let localized = |key: &str| {
        let short = lang.split('_').next().unwrap_or(lang);
        get(&format!("{key}[{lang}]"))
            .or_else(|| get(&format!("{key}[{short}]")))
            .or_else(|| get(key))
    };
    if get("Type").as_deref() != Some("Application")
        || get("NoDisplay").as_deref() == Some("true")
        || get("Hidden").as_deref() == Some("true")
    {
        return None;
    }
    let mut exec = crate::launch::exec_args(text)?;
    // Programas de consola con entrada propia (htop, neovim…): en la Terminal.
    if get("Terminal").as_deref() == Some("true") {
        exec.insert(0, "cairn-terminal".into());
    }
    let id = system_id(desktop_id).map(str::to_string)
        .or_else(|| get("X-Cairn-App").filter(|id| !id.is_empty()))
        .unwrap_or_else(|| desktop_id.to_string());
    let categories = get("Categories").unwrap_or_default();
    Some(AppEntry {
        category: Category::of(&id, &categories),
        id,
        desktop_id: desktop_id.to_string(),
        name: localized("Name")?,
        generic: localized("GenericName").unwrap_or_default(),
        keywords: localized("Keywords").unwrap_or_default().replace(';', " "),
        exec,
        wm_class: get("StartupWMClass"),
        icon: get("Icon").filter(|i| !i.is_empty()),
        categories,
        game: None,
    })
}

/// Directorios de datos XDG por orden de preferencia: `~/.local/share`, `cairn` y
/// `XDG_DATA_DIRS` (o, si no está, `/usr/local/share:/usr/share`).
pub fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".local/share"));
        // Programas instalados con `cairn`.
        dirs.push(Path::new(&home).join(".local/state/cairn/programs/current/share"));
        // Las de Flathub: `cairn` las instala para la cuenta con Flatpak.
        dirs.push(Path::new(&home).join(".local/share/flatpak/exports/share"));
    }
    let data = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| String::from("/usr/local/share:/usr/share"));
    for dir in data.split(':').filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

fn directories() -> Vec<PathBuf> {
    data_dirs().into_iter().map(|dir| dir.join("applications")).collect()
}

/// Todas las apps visibles, ordenadas por nombre. Las del usuario tapan a
/// las del sistema con el mismo id.
pub fn catalog() -> Vec<AppEntry> {
    let lang = language();
    catalog_in(&directories(), &lang)
}

/// Idioma de los nombres (`es_CO`).
pub fn language() -> String {
    match crate::preferences::cached().1 {
        Some(p) => crate::i18n::locale(&p.language, &p.region),
        None => std::env::var("LANG").unwrap_or_default().split('.').next().unwrap_or("").to_string(),
    }
}

/// Las apps visibles de esas carpetas; las primeras tapan a las siguientes.
pub fn catalog_in(directories: &[PathBuf], lang: &str) -> Vec<AppEntry> {
    let installer_media = Path::new("/usr/share/cairnos/installer/manifest.json").exists();
    let mut apps: Vec<AppEntry> = Vec::new();
    for dir in directories {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(desktop_id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".desktop"))
            else {
                continue;
            };
            if HIDDEN.contains(&desktop_id)
                || apps.iter().any(|a| a.desktop_id == desktop_id)
                || (desktop_id == "org.cairnos.Installer" && !installer_media)
            {
                continue;
            }
            if let Some(app) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| parse(desktop_id, &text, lang))
            {
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| normalize(&a.name));
    apps
}

/// Id de dock de una ventana según su `app_id` Wayland: app del sistema, entrada
/// con el mismo id o `StartupWMClass`, o el propio `app_id`.
pub fn dock_id_for(app_id: &str, catalog: &[AppEntry]) -> String {
    if let Some(id) = crate::launch::dock_app_id(app_id) {
        return id.to_string();
    }
    // Telegram añade al suyo la huella de la carpeta donde está: `id._<32 cifras>`.
    let app_id = match app_id.rsplit_once("._") {
        Some((id, mark)) if mark.len() == 32 && mark.bytes().all(|b| b.is_ascii_hexdigit()) => id,
        _ => app_id,
    };
    let lower = app_id.to_lowercase();
    catalog
        .iter()
        .find(|a| {
            a.id.to_lowercase() == lower || a.desktop_id.to_lowercase() == lower
                || a.wm_class.as_deref().is_some_and(|c| c.to_lowercase() == lower)
                || a.name.to_lowercase() == lower
                || a.exec.first().and_then(|e| Path::new(e).file_name())
                    .is_some_and(|e| e.to_string_lossy().to_lowercase() == lower)
        })
        .map(|a| a.id.clone())
        .unwrap_or_else(|| app_id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notificacion_encuentra_su_app() {
        let brave = AppEntry {
            id: "navegador".into(),
            desktop_id: "brave-browser.desktop".into(),
            name: "Brave".into(),
            generic: String::new(),
            keywords: String::new(),
            exec: Vec::new(),
            wm_class: Some("brave-browser".into()),
            icon: Some("brave-browser".into()),
            ..AppEntry::default()
        };
        let catalog = vec![brave];
        assert_eq!(notification_app(&catalog, "brave-browser", "Brave").as_deref(), Some("navegador"));
        assert_eq!(notification_app(&catalog, "", "Brave").as_deref(), Some("navegador"));
        assert_eq!(notification_app(&catalog, "", "otra"), None);
    }

    const MOUSEPAD: &str = "[Desktop Entry]\nType=Application\nName=Mousepad\nName[es]=Editor de texto\nGenericName=Text Editor\nGenericName[es]=Editor\nKeywords[es]=texto;notas;\nExec=mousepad %F\nStartupWMClass=Mousepad\n\n[Desktop Action new]\nName=Nueva\nExec=mousepad --new\n";

    #[test]
    fn entrada_localizada() {
        let app = parse("org.xfce.mousepad", MOUSEPAD, "es_CO").unwrap();
        assert_eq!(app.id, "org.xfce.mousepad");
        assert_eq!(app.name, "Editor de texto");
        assert_eq!(app.exec, vec!["mousepad"]);
        assert!(parse("x", "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n", "es").is_none());
        let system = parse("org.cairnos.Terminal", "[Desktop Entry]\nType=Application\nName=Terminal\nExec=foot\n", "es").unwrap();
        assert_eq!(system.id, "terminal");
    }

    #[test]
    fn programas_de_consola_en_la_terminal() {
        let app = parse("htop", "[Desktop Entry]\nType=Application\nName=Htop\nExec=htop\nTerminal=true\n", "es").unwrap();
        assert_eq!(app.exec, ["cairn-terminal", "htop"]);
    }

    #[test]
    fn busqueda_sin_tildes() {
        let app = parse("org.xfce.mousepad", MOUSEPAD, "es").unwrap();
        assert!(app.matches("EDITOR"));
        assert!(app.matches("notas"));
        assert!(app.matches("edi tex"));
        assert!(!app.matches("navegador"));
        let photos = AppEntry { name: "Imágenes".into(), ..app.clone() };
        assert!(photos.matches("image"));
        assert_eq!(photos.rank("ima"), 0);
    }

    #[test]
    fn la_huella_de_la_carpeta_no_cuenta() {
        assert_eq!(dock_id_for("org.telegram.desktop._023d4009d7ff6bfa2363e883ec2f16df", &[]), "org.telegram.desktop");
        assert_eq!(dock_id_for("org.ejemplo._corto", &[]), "org.ejemplo._corto");
    }

    #[test]
    fn programa_cairn_conserva_el_id_fijado_y_su_icono() {
        let app = parse("cairn-code", "[Desktop Entry]\nType=Application\nName=Code\nExec=/usr/bin/cairn run code -- /opt/code/code\nIcon=cairn-code\nX-Cairn-App=code\n", "es").unwrap();
        assert_eq!(app.id, "code");
        assert_eq!(app.icon.as_deref(), Some("cairn-code"));
        assert_eq!(dock_id_for("code", &[app]), "code");
    }

    #[test]
    fn id_de_dock_por_app_id() {
        let app = parse("org.xfce.mousepad", MOUSEPAD, "es").unwrap();
        let catalog = vec![app];
        assert_eq!(dock_id_for("foot", &catalog), "terminal");
        assert_eq!(dock_id_for("Mousepad", &catalog), "org.xfce.mousepad");
        assert_eq!(dock_id_for("desconocida", &catalog), "desconocida");
    }
}

/// Id de dock de la app que envió una notificación, a partir de la pista
/// `desktop-entry` (`brave-browser`) o del nombre (`Brave`), para pintar su icono.
pub fn notification_app(catalog: &[AppEntry], entry: &str, app: &str) -> Option<String> {
    let entry = entry.trim_end_matches(".desktop").to_lowercase();
    let app = app.trim().to_lowercase();
    if entry.is_empty() && app.is_empty() {
        return None;
    }
    let stem = |a: &AppEntry| a.desktop_id.trim_end_matches(".desktop").to_lowercase();
    let exact = catalog.iter().find(|a| {
        !entry.is_empty()
            && (stem(a) == entry || a.wm_class.as_deref().is_some_and(|c| c.to_lowercase() == entry) || a.id == entry)
    });
    let named = || {
        catalog.iter().find(|a| {
            !app.is_empty()
                && (a.name.to_lowercase() == app
                    || label_for(&a.id, catalog).to_lowercase() == app
                    || stem(a).split(['-', '.']).any(|part| part == app))
        })
    };
    exact.or_else(named).map(|a| a.id.clone())
}

/// Nombre visible de un id de dock: app del sistema, entrada del catálogo o el id.
pub fn label_for(id: &str, catalog: &[AppEntry]) -> String {
    let system = match id {
        "archivos" => "Archivos",
        "navegador" => "Navegador",
        "fotos" => "Fotos",
        "codigo" => "Código",
        "terminal" => "Terminal",
        "notas" => "Notas",
        "calculadora" => "Calculadora",
        "juegos" => "Juegos",
        "monitor" => "Monitor",
        "tienda" => "Tienda",
        "ajustes" => "Ajustes",
        crate::DIALOG_APP_ID => "CairnOS",
        _ => "",
    };
    if !system.is_empty() {
        return crate::i18n::tr(system).to_string();
    }
    catalog
        .iter()
        .find(|a| a.id == id)
        .map(|a| a.name.clone())
        .unwrap_or_else(|| id.rsplit('.').next().unwrap_or(id).to_string())
}
