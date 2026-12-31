//! Arranque de las aplicaciones del sistema. Cada aplicación es un programa
//! independiente descrito por una entrada de escritorio estándar
//! (`/usr/share/applications/org.cairnos.<App>.desktop`); el shell solo lee su
//! línea `Exec` y la lanza.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const APPLICATIONS: &str = "/usr/share/applications";

/// Identificador de escritorio de cada aplicación del dock.
pub fn desktop_id(app: &str) -> Option<&'static str> {
    Some(match app {
        "archivos" => "org.cairnos.Files",
        "instalar" => "org.cairnos.Installer",
        "navegador" => "org.cairnos.Browser",
        "fotos" => "org.cairnos.Photos",
        "codigo" => "org.cairnos.Code",
        "terminal" => "org.cairnos.Terminal",
        "notas" => "org.cairnos.Notes",
        "calculadora" => "org.cairnos.Calculator",
        "juegos" => "org.cairnos.Games",
        "monitor" => "org.cairnos.Monitor",
        "tienda" => "org.cairnos.Store",
        "ajustes" => "org.cairnos.Settings",
        _ => return None,
    })
}

/// ¿Está instalada? Las apps del sistema, si existe su entrada de escritorio;
/// las demás (ids de terceros, como `brave-browser`), siempre.
pub fn installed(app: &str) -> bool {
    desktop_file(app).is_none_or(|p| p.exists())
}

pub fn desktop_file(app: &str) -> Option<PathBuf> {
    desktop_id(app).map(|id| Path::new(APPLICATIONS).join(format!("{id}.desktop")))
}

/// Argumentos de la clave `Exec` de `[Desktop Entry]`, sin códigos de campo
/// (`%f`, `%U`…), que el dock no usa porque no abre archivos.
pub fn exec_args(entry: &str) -> Option<Vec<String>> {
    let mut in_entry = false;
    for line in entry.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry && let Some(value) = line.strip_prefix("Exec=") {
            let args: Vec<String> = split(value)
                .into_iter()
                .filter(|a| !(a.len() == 2 && a.starts_with('%')))
                .map(|a| a.replace("%%", "%"))
                .collect();
            return (!args.is_empty()).then_some(args);
        }
    }
    None
}

/// Argumentos de `Exec` para abrir `files`, con cada código en su sitio: `%f` y `%u`
/// reciben el primero; `%F` y `%U`, todos. Los `@@`/`@@u` de Flatpak se conservan.
pub fn exec_with(entry: &str, files: &[PathBuf]) -> Option<Vec<std::ffi::OsString>> {
    use std::ffi::OsString;
    let section = entry.split("\n[").next()?;
    let get = |key: &str| section.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=')).map(str::trim);
    let mut out: Vec<OsString> = Vec::new();
    if get("Terminal") == Some("true") {
        out.push("cairn-terminal".into());
    }
    let mut placed = false;
    for arg in split(get("Exec")?) {
        let take = match arg.as_str() {
            "%f" | "%u" => 1,
            "%F" | "%U" => files.len(),
            "%i" | "%c" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => continue,
            _ => {
                out.push(arg.replace("%%", "%").into());
                continue;
            }
        };
        placed = true;
        let as_uri = arg.eq_ignore_ascii_case("%u");
        out.extend(files.iter().take(take).map(|f| if as_uri { uri(f).into() } else { f.into() }));
    }
    // Sin código de campo también se le pasa el archivo: es lo que se pidió.
    if !placed {
        out.extend(files.iter().map(OsString::from));
    }
    (!out.is_empty()).then_some(out)
}

/// Argumentos de `Exec` para abrir una dirección (`steam://…`) donde va `%u` o `%U`.
pub fn exec_uri(entry: &str, uri: &str) -> Option<Vec<String>> {
    let section = entry.split("\n[").next()?;
    let exec = section.lines().find_map(|l| l.trim().strip_prefix("Exec")?.trim_start().strip_prefix('='))?;
    let mut placed = false;
    let mut out = Vec::new();
    for arg in split(exec) {
        if arg.eq_ignore_ascii_case("%u") {
            placed = true;
            out.push(uri.to_string());
        } else if !(arg.len() == 2 && arg.starts_with('%')) {
            out.push(arg.replace("%%", "%"));
        }
    }
    if !placed {
        out.push(uri.to_string());
    }
    Some(out)
}

/// Ruta con `%XX` en lo que no puede ir en una URI.
pub fn encode(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn uri(path: &Path) -> String {
    format!("file://{}", encode(path))
}

/// Lanza un programa ya resuelto, con el idioma de ahora.
pub fn run_args(app: &str, args: &[std::ffi::OsString]) -> Result<u32, String> {
    spawn(app, args)
}

/// Separa por espacios respetando comillas dobles y `\\` dentro de ellas.
fn split(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            ' ' | '\t' if !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Lanza la aplicación `app`; devuelve el PID o un error legible.
pub fn launch(app: &str) -> Result<u32, String> {
    let path = desktop_file(app).ok_or_else(|| format!("{app}: aplicación desconocida"))?;
    let entry = std::fs::read_to_string(&path)
        .map_err(|e| format!("{app}: {}: {e}", path.display()))?;
    let args = exec_args(&entry).ok_or_else(|| format!("{app}: sin Exec en {}", path.display()))?;
    spawn(app, &args)
}

/// Abre la Terminal en `directory`; si ya no existe, en la carpeta personal.
pub fn launch_terminal(directory: &Path) -> Result<u32, String> {
    let argument = crate::session_restore::directory_argument(directory);
    let args = std::iter::once("cairn-terminal".into()).chain(argument).collect::<Vec<std::ffi::OsString>>();
    spawn("terminal", &args)
}

/// Lanza una app del catálogo (del sistema o de otro paquete).
pub fn launch_entry(entry: &crate::apps::AppEntry) -> Result<u32, String> {
    if desktop_id(&entry.id).is_some() {
        return launch(&entry.id);
    }
    spawn(&entry.id, &entry.exec)
}

/// Lanza `id`: app del sistema por su entrada o, si no, la del catálogo.
pub fn launch_any(id: &str, catalog: &[crate::apps::AppEntry]) -> Result<u32, String> {
    if desktop_id(id).is_some() {
        return launch(id);
    }
    let entry = catalog
        .iter()
        .find(|a| a.id == id)
        .ok_or_else(|| format!("{id}: aplicación desconocida"))?;
    spawn(id, &entry.exec)
}

/// Programa con el idioma y los formatos elegidos ahora en Ajustes, que pueden
/// ser otros que los del inicio de la sesión.
pub fn localized(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    if let Some(p) = crate::preferences::cached().1 {
        command.env_remove("LC_ALL").envs(crate::i18n::environment(&p.language, &p.region));
    }
    command
}

fn spawn<S: AsRef<std::ffi::OsStr>>(app: &str, args: &[S]) -> Result<u32, String> {
    let mut child = localized(&args[0])
        .args(&args[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // Los errores de la aplicación quedan en el registro del shell.
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("{app}: {}: {e}", args[0].as_ref().display()))?;
    let pid = child.id();
    // Recoge el proceso al terminar para no dejar zombis.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_sin_codigos_de_campo() {
        let entry = "[Desktop Entry]\nName=Terminal\nExec=foot --working-directory \"/home/a b\" %U\n\n[Desktop Action new]\nExec=otra\n";
        assert_eq!(
            exec_args(entry).unwrap(),
            vec!["foot", "--working-directory", "/home/a b"]
        );
        assert_eq!(exec_args("[Desktop Action x]\nExec=foot\n"), None);
    }

    #[test]
    fn abrir_archivos_con_una_app() {
        let files = [PathBuf::from("/a b.png"), PathBuf::from("/ñ.png")];
        let args = |exec: &str| {
            exec_with(&format!("[Desktop Entry]\nExec={exec}\n[Desktop Action x]\nExec=no\n"), &files)
                .unwrap().into_iter().map(|a| a.into_string().unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(args("visor %f"), ["visor", "/a b.png"]);
        assert_eq!(args("visor --abrir %F --fin"), ["visor", "--abrir", "/a b.png", "/ñ.png", "--fin"]);
        assert_eq!(args("cairn run --file-forwarding app @@u %U @@"),
            ["cairn", "run", "--file-forwarding", "app", "@@u", "file:///a%20b.png", "file:///%C3%B1.png", "@@"]);
        assert_eq!(args("visor"), ["visor", "/a b.png", "/ñ.png"]);
    }

    #[test]
    fn todas_las_apps_tienen_identificador() {
        for app in ["archivos", "navegador", "fotos", "codigo", "terminal", "notas", "calculadora", "juegos", "monitor", "tienda", "ajustes"] {
            assert!(desktop_file(app).is_some(), "{app}");
        }
    }
}

/// Relaciona el app_id Wayland con el icono del sistema, sin depender del PID.
pub fn dock_app_id(app_id: &str) -> Option<&'static str> {
    match app_id.strip_suffix(".desktop").unwrap_or(app_id) {
        "foot" | "org.cairnos.Terminal" => Some("terminal"),
        "org.cairnos.Files" => Some("archivos"),
        // Solo en sistemas que aún traen el Brave de la imagen; si no, es una app más.
        "brave-browser" | "org.cairnos.Browser" if desktop_file("navegador").is_some_and(|p| p.exists()) => Some("navegador"),
        "org.cairnos.Photos" => Some("fotos"),
        "org.cairnos.Code" => Some("codigo"),
        "org.cairnos.Notes" => Some("notas"),
        "org.cairnos.Calculator" => Some("calculadora"),
        "org.cairnos.Games" => Some("juegos"),
        "org.cairnos.Monitor" => Some("monitor"),
        "org.cairnos.Store" => Some("tienda"),
        "org.cairnos.Settings" => Some("ajustes"),
        _ => None,
    }
}

/// Abre un archivo con la aplicación del sistema (`xdg-open`).
pub fn open_path(path: &Path) -> Result<u32, String> {
    let mut child = localized("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("xdg-open {}: {e}", path.display()))?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}
