//! Carpetas personales de `~/.config/user-dirs.dirs`.

use std::path::{Path, PathBuf};

/// Carpetas personales de `user-dirs.dirs` (clave, icono).
const USER_DIRS: [(&str, &str); 6] = [
    ("XDG_DESKTOP_DIR", "Monitor"),
    ("XDG_DOCUMENTS_DIR", "FileText"),
    ("XDG_DOWNLOAD_DIR", "FileDown"),
    ("XDG_PICTURES_DIR", "FileImage"),
    ("XDG_MUSIC_DIR", "Music2"),
    ("XDG_VIDEOS_DIR", "Film"),
];

/// Las que existen: (clave, icono, ruta).
pub fn list(home: &Path) -> Vec<(&'static str, &'static str, PathBuf)> {
    let text = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    USER_DIRS
        .iter()
        .filter_map(|(key, icon)| {
            let value = text.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))?;
            let value = value.trim().trim_matches('"');
            let path = match value.strip_prefix("$HOME/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(value),
            };
            (path != home && path.is_dir()).then_some((*key, *icon, path))
        })
        .collect()
}

/// Carpeta personal de una clave (`XDG_PICTURES_DIR`…), si existe.
pub fn get(home: &Path, key: &str) -> Option<PathBuf> {
    list(home).into_iter().find(|(k, ..)| *k == key).map(|(.., path)| path)
}
