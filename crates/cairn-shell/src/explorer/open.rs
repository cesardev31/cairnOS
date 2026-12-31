//! Con qué app se abre cada archivo.

use std::path::{Path, PathBuf};

use crate::{apps, i18n, launch, mime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Id de la entrada, sin `.desktop`.
    pub desktop_id: String,
    pub name: String,
    /// Id del icono en el escritorio.
    pub icon: String,
    entry: String,
    mimes: Vec<String>,
}

/// Tipo del archivo; sin una extensión conocida, mira si es texto.
pub fn kind(path: &Path) -> &'static str {
    let by_name = mime::of(&path.file_name().unwrap_or_default().to_string_lossy());
    if by_name == "application/octet-stream" && super::workers::text_lines(path).is_some() { "text/plain" } else { by_name }
}

/// Apps instaladas que dicen abrir algún tipo de archivo.
pub fn installed() -> Vec<App> {
    let lang = i18n::language().locale;
    let mut out: Vec<App> = Vec::new();
    for dir in apps::data_dirs() {
        for item in std::fs::read_dir(dir.join("applications")).into_iter().flatten().flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".desktop") else { continue };
            if out.iter().any(|a| a.desktop_id == id) {
                continue;
            }
            let Ok(entry) = std::fs::read_to_string(item.path()) else { continue };
            // Este explorador y las que no se muestran no son una elección.
            let Some(app) = apps::parse(id, &entry, lang) else { continue };
            let mimes = entry.lines().find_map(|l| l.strip_prefix("MimeType=")).unwrap_or_default();
            let mimes: Vec<String> = mimes.split(';').filter(|m| !m.is_empty()).map(str::to_string).collect();
            if mimes.is_empty() || app.id == "archivos" {
                continue;
            }
            out.push(App { desktop_id: id.into(), name: app.name, icon: app.id, entry, mimes });
        }
    }
    out.sort_by_key(|a| apps::normalize(&a.name));
    out
}

/// Las que sirven para `kind`; el código y las notas también se abren como texto.
pub fn for_kind<'a>(all: &'a [App], kind: &str) -> Vec<&'a App> {
    let textual = kind.starts_with("text/") || ["json", "xml", "toml", "yaml", "x-shellscript"].iter().any(|t| kind.ends_with(t));
    all.iter().filter(|a| a.mimes.iter().any(|m| mime::matches(m, kind) || m == "text/plain" && textual)).collect()
}

/// ¿Es un navegador? Sabe abrir casi todo, pero nadie lo quiere para una foto.
fn browser(a: &App) -> bool {
    a.mimes.iter().any(|m| m == "x-scheme-handler/https")
}

/// La app para `kind`: la elegida por la persona o la del sistema y, si no hay,
/// la primera que sirva y no sea un navegador.
pub fn choose<'a>(all: &'a [App], kind: &str, default: Option<&str>) -> Option<&'a App> {
    all.iter().find(|a| Some(a.desktop_id.as_str()) == default).or_else(|| {
        let fits = for_kind(all, kind);
        let web = kind == "text/html" || kind == "application/pdf";
        fits.iter().find(|a| !browser(a)).or_else(|| fits.iter().find(|_| web)).copied()
    })
}

pub fn run(app: &App, files: &[PathBuf]) -> Result<u32, String> {
    let args = launch::exec_with(&app.entry, files).ok_or_else(|| app.name.clone())?;
    let pid = launch::run_args(&app.desktop_id, &args)?;
    // Salen en «Recientes» de la isla.
    if let Some(home) = std::env::var_os("HOME") {
        for file in files.iter().take(crate::recent::LIMIT) {
            crate::recent::add(Path::new(&home), file, kind(file));
        }
    }
    Ok(pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, mimes: &[&str]) -> App {
        App { desktop_id: id.into(), name: id.into(), icon: id.into(), entry: String::new(), mimes: mimes.iter().map(|m| m.to_string()).collect() }
    }

    #[test]
    fn la_elegida_manda_y_el_navegador_no_se_cuela() {
        let all = [
            app("brave", &["text/html", "image/png", "application/pdf", "x-scheme-handler/https"]),
            app("code", &["text/plain"]),
            app("gimp", &["image/png"]),
        ];
        let pick = |kind: &str, default: Option<&str>| choose(&all, kind, default).map(|a| a.desktop_id.as_str());
        assert_eq!(pick("image/png", None), Some("gimp"));
        assert_eq!(pick("image/png", Some("brave")), Some("brave"));
        assert_eq!(pick("image/png", Some("ya-no-esta")), Some("gimp"));
        assert_eq!(choose(&all[..2], "image/png", None), None, "una foto no abre el navegador");
        assert_eq!(pick("application/pdf", None), Some("brave"));
        assert_eq!(pick("text/rust", None), Some("code"));
        assert_eq!(pick("video/mp4", None), None);
    }
}
