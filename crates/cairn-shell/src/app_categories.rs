//! Categorías de la caja de apps, las mismas de la Tienda.
//!
//! Cada app dice de qué es en `Categories=` y de ahí sale la suya; si no
//! convence, «Mover a…» la cambia y queda en `~/.config/cairn/app-categories.conf`
//! (`<categoría> <app>`, una por línea).
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Category {
    Games,
    Internet,
    Office,
    Creative,
    Media,
    Development,
    #[default]
    Utilities,
}

impl Category {
    pub const ALL: [Self; 7] = [Self::Games, Self::Internet, Self::Office, Self::Creative, Self::Media, Self::Development, Self::Utilities];

    pub fn id(self) -> &'static str {
        match self {
            Self::Games => "games",
            Self::Internet => "internet",
            Self::Office => "office",
            Self::Creative => "creative",
            Self::Media => "media",
            Self::Development => "development",
            Self::Utilities => "utilities",
        }
    }

    /// Nombre, en español: se traduce al mostrarlo.
    pub fn name(self) -> &'static str {
        match self {
            Self::Games => "Juegos",
            Self::Internet => "Internet",
            Self::Office => "Oficina",
            Self::Creative => "Creación",
            Self::Media => "Multimedia",
            Self::Development => "Desarrollo",
            Self::Utilities => "Utilidades",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Games => "Gamepad2",
            Self::Internet => "Globe",
            Self::Office => "Briefcase",
            Self::Creative => "Palette",
            Self::Media => "Music",
            Self::Development => "Code",
            Self::Utilities => "SlidersHorizontal",
        }
    }

    /// La de una app según su id de dock y su clave `Categories=`. Muchas traen
    /// varias: decide la más concreta.
    pub fn of(id: &str, categories: &str) -> Self {
        match id {
            "juegos" => return Self::Games,
            "navegador" => return Self::Internet,
            "notas" => return Self::Office,
            "fotos" => return Self::Media,
            "codigo" => return Self::Development,
            _ if crate::launch::desktop_id(id).is_some() => return Self::Utilities,
            _ => {}
        }
        let has = |any: &[&str]| categories.split(';').any(|c| any.contains(&c.trim()));
        const RULES: [(Category, &[&str]); 7] = [
            (Category::Games, &["Game"]),
            (Category::Development, &["Development", "IDE"]),
            (Category::Internet, &["WebBrowser", "Email", "InstantMessaging", "Chat", "IRCClient", "VideoConference"]),
            (Category::Office, &["Office", "Education", "Science"]),
            (Category::Creative, &["Graphics", "Photography", "AudioVideoEditing"]),
            (Category::Media, &["AudioVideo", "Audio", "Video", "Music", "Player"]),
            (Category::Internet, &["Network"]),
        ];
        RULES.into_iter().find(|(_, any)| has(any)).map_or(Self::Utilities, |r| r.0)
    }
}

pub fn path(home: &Path) -> PathBuf {
    home.join(".config/cairn/app-categories.conf")
}

pub fn chosen(home: &Path) -> HashMap<String, Category> {
    let text = std::fs::read_to_string(path(home)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let (category, app) = l.trim().split_once(' ')?;
            Some((app.trim().to_string(), Category::ALL.into_iter().find(|c| c.id() == category)?))
        })
        .collect()
}

/// Pone `app` en `category`, o la devuelve a la suya con `None`.
pub fn choose(home: &Path, app: &str, category: Option<Category>) -> std::io::Result<()> {
    let mut all: Vec<_> = chosen(home).into_iter().filter(|(a, _)| a != app).map(|(a, c)| (a, c.id())).collect();
    all.extend(category.map(|c| (app.to_string(), c.id())));
    all.sort();
    let text: String = all.iter().map(|(app, category)| format!("{category} {app}\n")).collect();
    let path = path(home);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_app_en_su_sitio() {
        for (id, categories, want) in [
            ("com.brave.Browser", "Network;WebBrowser;", Category::Internet),
            ("com.slack.Slack", "GNOME;GTK;Network;InstantMessaging;", Category::Internet),
            ("com.valvesoftware.Steam", "Network;FileTransfer;Game;", Category::Games),
            ("com.visualstudio.code", "TextEditor;Development;IDE;", Category::Development),
            ("org.libreoffice.LibreOffice.draw", "Office;FlowChart;Graphics;", Category::Office),
            ("org.mozilla.Thunderbird", "Office;Network;Email;", Category::Internet),
            ("org.gimp.GIMP", "Graphics;2DGraphics;RasterGraphics;", Category::Creative),
            ("com.spotify.Client", "Audio;Music;Player;AudioVideo;", Category::Media),
            ("org.kde.kdenlive", "Qt;KDE;AudioVideo;AudioVideoEditing;", Category::Creative),
            ("org.qbittorrent.qBittorrent", "Network;FileTransfer;P2P;Qt;", Category::Internet),
            ("com.mitchellh.ghostty", "System;TerminalEmulator;", Category::Utilities),
            ("terminal", "System;TerminalEmulator;", Category::Utilities),
            ("notas", "Utility;", Category::Office),
            ("rara", "", Category::Utilities),
        ] {
            assert_eq!(Category::of(id, categories), want, "{id}");
        }
    }

    #[test]
    fn lo_que_mueve_la_persona_se_recuerda() {
        let home = std::env::temp_dir().join(format!("cairn-categorias-{}", std::process::id()));
        choose(&home, "a.b.c", Some(Category::Office)).unwrap();
        choose(&home, "x", Some(Category::Games)).unwrap();
        choose(&home, "a.b.c", Some(Category::Media)).unwrap();
        choose(&home, "x", None).unwrap();
        choose(&home, "x", Some(Category::Games)).unwrap();
        assert_eq!(std::fs::read_to_string(path(&home)).unwrap(), "media a.b.c\ngames x\n");
        assert_eq!(chosen(&home)["a.b.c"], Category::Media);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn los_nombres_estan_en_todos_los_idiomas() {
        let table = include_str!("../data/messages.tsv");
        for name in Category::ALL.map(Category::name).into_iter().chain(["Todas"]) {
            assert!(table.lines().any(|l| l.split('\t').next() == Some(name)), "{name}");
        }
    }
}
