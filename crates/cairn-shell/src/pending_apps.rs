//! Apps elegidas al instalar CairnOS que la Tienda termina en la primera sesión:
//! `~/.config/cairn/pending-apps`, una por línea con el id de Flathub.
//! `browser=ID` y `app=ID` no se pudieron descargar al instalar; `x11=ID` ya
//! está, pero necesita la compatibilidad con X11 del sistema, que pide la
//! contraseña. La Tienda vacía la lista y lo que falle se reintenta luego.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: String,
    /// Es el navegador elegido: al instalarse queda como predeterminado.
    pub browser: bool,
    /// Ya instalada: falta la compatibilidad con X11.
    pub x11: bool,
}

pub fn path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/cairn/pending-apps"))
}

pub fn parse(text: &str) -> Vec<Pending> {
    let mut out: Vec<Pending> = Vec::new();
    for line in text.lines() {
        let Some((kind, id)) = line.trim().split_once('=') else { continue };
        if !matches!(kind, "browser" | "app" | "x11") || !crate::preferences::app_id(id) || out.iter().any(|p| p.id == id) {
            continue;
        }
        out.push(Pending { id: id.into(), browser: kind == "browser", x11: kind == "x11" });
    }
    // El navegador primero: es lo que más falta hace.
    out.sort_by_key(|p| !p.browser);
    out
}

pub fn render(list: &[Pending]) -> String {
    list.iter().map(|p| format!("{}={}\n", if p.browser { "browser" } else if p.x11 { "x11" } else { "app" }, p.id)).collect()
}

pub fn load() -> Vec<Pending> {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn exists() -> bool {
    !load().is_empty()
}

/// Quita `id` de la lista; sin nada más, borra el archivo.
pub fn done(id: &str) -> std::io::Result<()> {
    let Some(path) = path() else { return Ok(()) };
    let rest: Vec<Pending> = load().into_iter().filter(|p| p.id != id).collect();
    if rest.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, render(&rest))?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_goes_first_and_bad_lines_are_ignored() {
        let list = parse("app=org.gimp.GIMP\nbrowser=org.mozilla.firefox\napp=$(rm -rf ~)\nnada\napp=org.gimp.GIMP\notra=org.x.Y\nx11=com.valvesoftware.Steam\n");
        assert_eq!(
            list,
            [
                Pending { id: "org.mozilla.firefox".into(), browser: true, x11: false },
                Pending { id: "org.gimp.GIMP".into(), browser: false, x11: false },
                Pending { id: "com.valvesoftware.Steam".into(), browser: false, x11: true },
            ]
        );
        assert_eq!(parse(&render(&list)), list);
    }
}
