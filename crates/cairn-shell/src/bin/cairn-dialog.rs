//! Diálogos del sistema que pide el portal en nombre de una app.
//!
//! ```text
//! cairn-dialog open --title T --accept A [--multiple] [--directory] [--filter F]... [--current-filter N] [--folder DIR]
//! cairn-dialog save --title T --accept A [--name N] [--filter F]... [--current-filter N] [--folder DIR]
//! cairn-dialog ask  --title T --heading H --body B --icon I --accept A --deny D [--remember R] [--enter]
//!                   [--multiple] [--app ID]... [--choice id<TAB>título<TAB>detalle<TAB>glifo|app:ID]... [--selected ID]
//! ```
//!
//! Sale con 0 y escribe los valores elegidos separados por NUL; con 1 si se
//! canceló y con 2 si hubo un error. El primer valor es el filtro activo
//! (`open`, `save`) o si se pidió recordar la respuesta (`ask`).
//! `--render-ppm RUTA [--size AxB] [--light] [--list] [--keys TEXTO]` dibuja sin ventana.

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn value_of(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn fail(e: String) -> ! {
    eprintln!("cairn-dialog: {e}");
    std::process::exit(2)
}

/// Muestra el diálogo y espera la respuesta, o lo dibuja en un archivo.
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn show<U: cairn_shell::app_window::AppUi + 'static>(mut ui: U, args: &[String]) -> U {
    use cairn_shell::app_window::{Key, run};
    for c in value_of(args, "--keys").unwrap_or_default().chars() {
        ui.key(Key::Text(c.to_string()));
    }
    let Some(path) = value_of(args, "--render-ppm") else {
        return run(ui).unwrap_or_else(|e| fail(e));
    };
    let (w, h) = value_of(args, "--size")
        .and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
        .unwrap_or(ui.size());
    let mut text = cairn_shell::text::FontText::new().unwrap_or_else(|e| fail(e));
    if let Err(e) = std::fs::write(&path, ui.paint(w, h, &mut text).to_ppm()) {
        fail(e.to_string())
    }
    std::process::exit(0)
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn main() {
    cairn_shell::clock::follow_system_zone();
    use cairn_shell::i18n::tr;
    use cairn_shell::file_dialog::{FileDialog, Filter, Mode, Request};
    use cairn_shell::preferences;
    use cairn_shell::prompt::{self, Art, Choice, Prompt};
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;

    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    let value = |flag: &str| value_of(&args, flag);
    let all = |flag: &str| -> Vec<String> {
        args.iter().enumerate().filter(|(_, a)| *a == flag).filter_map(|(i, _)| args.get(i + 1)).cloned().collect()
    };
    let has = |flag: &str| args.iter().any(|a| a == flag);

    let mut prefs = preferences::load().unwrap_or_default();
    if has("--light") {
        prefs.mode = preferences::Mode::Light;
    }
    let mut out: Vec<Vec<u8>> = Vec::new();
    match args.get(1).map(String::as_str) {
        Some(kind @ ("open" | "save")) => {
            let mode = if kind == "save" {
                Mode::Save
            } else {
                Mode::Open { multiple: has("--multiple"), directory: has("--directory") }
            };
            let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()));
            let mut ui = FileDialog::new(
                Request {
                    mode,
                    title: value("--title").unwrap_or_else(|| tr("Elegir archivo").into()),
                    accept: value("--accept").unwrap_or_else(|| if kind == "save" { tr("Guardar").into() } else { tr("Abrir").into() }),
                    filters: all("--filter").iter().map(|f| Filter::parse(f)).collect(),
                    filter: value("--current-filter").and_then(|v| v.parse().ok()).unwrap_or(0),
                    folder: value("--folder").map(Into::into),
                    name: value("--name").unwrap_or_default(),
                },
                prefs,
                home,
            );
            if has("--list") {
                ui.show_list();
            }
            let ui = show(ui, &args);
            let (paths, filter) = ui.result();
            let Some(paths) = paths else { std::process::exit(1) };
            out.push(filter.to_string().into_bytes());
            out.extend(paths.iter().map(|p| p.as_os_str().as_bytes().to_vec()));
        }
        Some("ask") => {
            let mut choices = Vec::new();
            let apps = all("--app");
            if !apps.is_empty() {
                let catalog = cairn_shell::apps::catalog();
                cairn_shell::app_icons::register_catalog(&catalog);
                choices = prompt::app_choices(&catalog, &apps);
            }
            let given = all("--choice");
            // Un glifo `app:ID` pide el icono de esa app (por su `app_id`).
            let catalog = if given.iter().any(|c| c.contains("\tapp:")) {
                let catalog = cairn_shell::apps::catalog();
                cairn_shell::app_icons::register_catalog(&catalog);
                catalog
            } else {
                Vec::new()
            };
            let art = |name: String| match name.strip_prefix("app:") {
                Some(id) => Art::App(cairn_shell::apps::dock_id_for(id, &catalog)),
                None => Art::Glyph(name),
            };
            for c in given {
                let mut p = c.split('\t').map(str::to_string);
                let mut next = || p.next().unwrap_or_default();
                choices.push(Choice { id: next(), title: next(), detail: next(), art: art(next()) });
            }
            let selected = value("--selected")
                .and_then(|id| choices.iter().position(|c| c.id == id))
                .into_iter()
                .collect();
            let ui = Prompt::new(
                prompt::Request {
                    title: value("--title").unwrap_or_default(),
                    heading: value("--heading").unwrap_or_default(),
                    body: value("--body").unwrap_or_default(),
                    icon: value("--icon").unwrap_or_else(|| "ShieldCheck".into()),
                    accept: value("--accept").unwrap_or_else(|| tr("Permitir").into()),
                    deny: value("--deny").unwrap_or_else(|| "No permitir".into()),
                    choices,
                    multiple: has("--multiple"),
                    selected,
                    remember: value("--remember"),
                    enter: has("--enter"),
                },
                prefs,
            );
            let ui = show(ui, &args);
            let Some((ids, remember)) = ui.result() else { std::process::exit(1) };
            out.push(u8::from(remember).to_string().into_bytes());
            out.extend(ids.iter().map(|s| s.as_bytes().to_vec()));
        }
        _ => fail("uso: cairn-dialog open|save|ask …".into()),
    }
    if let Err(e) = std::io::stdout().write_all(&out.join(&0)) {
        fail(e.to_string())
    }
}

#[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
fn main() {
    eprintln!("cairn-dialog: compilado sin cliente Wayland");
    std::process::exit(2)
}
