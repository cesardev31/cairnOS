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

/// Carpeta de imágenes de `user-dirs.dirs` (o `~/Imágenes`), sin salir de `home`.
pub fn pictures_dir(home: &Path, dirs: &str) -> PathBuf {
    dirs.lines()
        .filter_map(|l| l.strip_prefix("XDG_PICTURES_DIR="))
        .filter_map(|v| v.trim().trim_matches('"').strip_prefix("$HOME/").map(|r| home.join(r)))
        .find(|p| p.starts_with(home) && !p.components().any(|c| matches!(c, std::path::Component::ParentDir)))
        .unwrap_or_else(|| home.join("Imágenes"))
}

/// Ruta libre «Capturas de pantalla/Captura de pantalla AAAA-MM-DD HH-MM-SS.png».
pub fn screenshot_path() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let dirs = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let folder = pictures_dir(&home, &dirs).join("Capturas de pantalla");
    std::fs::create_dir_all(&folder).ok()?;
    let t = crate::clock::local_time();
    let stem = format!(
        "Captura de pantalla {:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    );
    (0..100)
        .map(|n| folder.join(if n == 0 { format!("{stem}.png") } else { format!("{stem} ({n}).png") }))
        .find(|p| !p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_carpeta_de_imagenes_no_escapa_de_la_cuenta() {
        let home = Path::new("/home/ana");
        assert_eq!(pictures_dir(home, "XDG_PICTURES_DIR=\"$HOME/Fotos\"\n"), home.join("Fotos"));
        assert_eq!(pictures_dir(home, "XDG_PICTURES_DIR=\"$HOME/../x\"\n"), home.join("Imágenes"));
        assert_eq!(pictures_dir(home, ""), home.join("Imágenes"));
    }
}
