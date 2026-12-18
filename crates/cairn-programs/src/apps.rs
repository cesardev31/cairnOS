//! Programas instalados desde un archivo. Cada uno vive en su carpeta
//! (`~/.local/share/cairn/apps/NOMBRE`) y fuera de ella solo deja su entrada en
//! Aplicaciones, su icono y sus órdenes. Quitarlo es borrar eso.
use crate::package::{self, Info, Kind};
use crate::sandbox::{self, Base};
use crate::elf;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    pub title: String,
    pub version: String,
    pub summary: String,
    pub kind: String,
    /// Orden que lo abre, dentro de su entorno.
    pub command: Vec<String>,
    pub window: bool,
    pub chromium: bool,
    pub x11: bool,
    pub appdir: Option<String>,
    pub files: bool,
    pub network: bool,
    /// Herramienta de desarrollo: trabaja con la carpeta personal real y las
    /// órdenes de la cuenta (git, node, agentes…). Solo si la persona lo permite.
    pub development: bool,
    /// Entrada del escritorio principal (sin `.desktop`).
    pub entry: String,
    pub icon: String,
    /// Lo que dejó fuera de su carpeta, para quitarlo.
    pub outside: Vec<PathBuf>,
    pub missing: Vec<String>,
    /// De dónde salió: nombre en la tienda, o vacío si fue un archivo.
    pub origin: String,
    pub size: u64,
    /// Lleva programas de 32 bits.
    pub lib32: bool,
}

impl App {
    pub fn json(&self) -> Value {
        json!({"name": self.name, "title": self.title, "version": self.version, "summary": self.summary, "kind": self.kind,
               "command": self.command, "window": self.window, "chromium": self.chromium, "x11": self.x11, "appdir": self.appdir,
               "files": self.files, "network": self.network, "development": self.development, "entry": self.entry, "icon": self.icon,
               "outside": self.outside.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
               "missing": self.missing, "origin": self.origin, "size": self.size, "lib32": self.lib32})
    }

    fn parse(v: &Value) -> Option<Self> {
        let text = |k: &str| Some(v[k].as_str()?.to_owned());
        let flag = |k: &str| v[k].as_bool().unwrap_or(false);
        let list = |k: &str| v[k].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect::<Vec<_>>();
        Some(Self {
            name: text("name")?,
            title: text("title")?,
            version: text("version")?,
            summary: text("summary")?,
            kind: text("kind")?,
            command: list("command"),
            window: flag("window"),
            chromium: flag("chromium"),
            x11: flag("x11"),
            appdir: text("appdir"),
            files: flag("files"),
            network: flag("network"),
            development: flag("development"),
            entry: text("entry")?,
            icon: text("icon")?,
            outside: list("outside").into_iter().map(Into::into).collect(),
            missing: list("missing"),
            origin: text("origin").unwrap_or_default(),
            size: v["size"].as_u64().unwrap_or(0),
            lib32: flag("lib32"),
        })
    }
}

pub struct Apps {
    home: PathBuf,
}

fn failed(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Apps {
    pub fn open() -> Result<Self, String> {
        let home = std::env::var_os("HOME").filter(|h| Path::new(h).is_absolute()).ok_or("falta HOME")?;
        Ok(Self { home: home.into() })
    }

    fn share(&self) -> PathBuf {
        self.home.join(".local/share")
    }

    fn root(&self) -> PathBuf {
        self.share().join("cairn/apps")
    }

    pub fn bin(&self) -> PathBuf {
        self.share().join("cairn/bin")
    }

    pub fn directory(&self, name: &str) -> PathBuf {
        self.root().join(name)
    }

    /// Ajustes y datos del programa. Sobreviven a quitarlo y volver a ponerlo.
    pub fn data(&self, name: &str) -> PathBuf {
        self.share().join("cairn/data").join(name)
    }

    pub fn get(&self, name: &str) -> Option<App> {
        if package::clean_name(name) != name {
            return None;
        }
        App::parse(&serde_json::from_slice(&fs::read(self.directory(name).join("app.json")).ok()?).ok()?)
    }

    pub fn list(&self) -> Vec<App> {
        let mut list: Vec<App> = fs::read_dir(self.root())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| self.get(e.file_name().to_str()?))
            .collect();
        list.sort_by_key(|a| a.title.to_lowercase());
        list
    }

    fn save(&self, app: &App, directory: &Path) -> Result<(), String> {
        let temporary = directory.join(".app.json");
        fs::write(&temporary, app.json().to_string()).and_then(|_| fs::rename(&temporary, directory.join("app.json"))).map_err(failed)
    }

    /// Carpeta de trabajo en el mismo disco, para activar con un `rename`.
    pub fn work(&self) -> Result<PathBuf, String> {
        let work = self.root().join(format!(".nueva-{}", std::process::id()));
        // Restos de instalaciones que se cancelaron.
        for entry in fs::read_dir(self.root()).into_iter().flatten().flatten() {
            let pid = entry.file_name().to_str().and_then(|n| n.strip_prefix(".nueva-")?.parse::<u32>().ok());
            if pid.is_some_and(|p| p == std::process::id() || !Path::new(&format!("/proc/{p}")).exists()) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        fs::create_dir_all(&work).map_err(failed)?;
        Ok(work)
    }

    pub fn permit(&self, name: &str, what: &str, on: bool) -> Result<(), String> {
        let mut app = self.get(name).ok_or_else(|| format!("«{name}» no se instaló desde un archivo"))?;
        match what {
            "files" | "archivos" => app.files = on,
            "network" | "internet" => app.network = on,
            "development" | "desarrollo" => app.development = on,
            _ => return Err("los permisos son: archivos, internet, desarrollo".into()),
        }
        self.save(&app, &self.directory(name))
    }

    /// Instala el paquete ya reconocido. Si algo falla no queda nada a medias y
    /// la versión anterior, si la había, sigue en su sitio.
    pub fn install(&self, file: &Path, info: &Info, base: &mut Base, work: &Path, origin: &str, lib32: impl Fn() -> Result<PathBuf, String>) -> Result<App, String> {
        let next = work.join("programa");
        let tree = next.join("tree");
        fs::create_dir_all(&next).map_err(failed)?;
        let mut appdir = None;
        if info.kind == Kind::AppImage {
            let inner = sandbox::open_appimage(base, file, work)?;
            fs::create_dir_all(tree.join("opt")).map_err(failed)?;
            fs::rename(inner, tree.join("opt").join(&info.name)).map_err(failed)?;
            appdir = Some(format!("/opt/{}", info.name));
        } else {
            package::extract(file, info, work, &tree)?;
        }
        let size = weigh(&tree);
        let old = self.get(&info.name);
        let needs32 = wants_32(&tree, info);
        if needs32 && base.lib32.is_none() {
            base.lib32 = Some(lib32()?);
        }
        sandbox::merge(&tree, base, needs32)?;
        sandbox::index(base, &tree, &next)?;

        let survey = Survey::of(&tree);
        let chromium = survey.chromium;
        let missing = survey.missing(&tree, &base.rootfs);
        let entries = desktop_entries(&tree);
        let visible: Vec<&(PathBuf, String)> = entries.iter().filter(|(_, t)| key(t, "Type").is_none_or(|v| v == "Application")).collect();
        let main = visible.iter().find(|(_, t)| key(t, "NoDisplay").is_none_or(|v| v != "true")).or(visible.first()).copied();
        let command = match main {
            Some((_, text)) => {
                let mut words = split(&key(text, "Exec").unwrap_or_default());
                words.retain(|w| !is_field(w));
                if appdir.is_some() {
                    words = vec![format!("/opt/{}/AppRun", info.name)];
                } else {
                    let program = words.first().and_then(|w| locate(&tree, info, w)).or_else(|| survey.main(&tree, info));
                    let program = program.ok_or("no encuentro el programa dentro del paquete")?;
                    match words.first_mut() {
                        Some(w) => *w = program,
                        None => words.push(program),
                    }
                }
                words
            }
            None if appdir.is_some() => vec![format!("/opt/{}/AppRun", info.name)],
            None => vec![survey.main(&tree, info).ok_or_else(|| survey.why(info))?],
        };
        let own = |p: &PathBuf| !fs::read_link(p).is_ok_and(|t| t.starts_with("/nix/store"));
        let mut commands: Vec<PathBuf> = fs::read_dir(tree.join("usr/bin")).into_iter().flatten().flatten().map(|e| e.path()).filter(own).collect();
        commands.sort();
        // Sin entrada de escritorio: un paquete con órdenes en /usr/bin es de
        // terminal; un programa suelto que dibuja es una aplicación.
        let item = crate::sources::items().into_iter().find(|i| i.id == origin);
        let window = main.is_some() || (commands.is_empty() && (survey.draws || item.is_some() || inside(&tree, &command[0]).is_some_and(|p| draws_inside(&p))));
        let title = main.and_then(|(_, t)| key(t, "Name")).unwrap_or_else(|| info.title.clone());
        let version = match main.and_then(|(_, t)| key(t, "X-AppImage-Version")) {
            Some(v) if info.version.is_empty() => v,
            _ => info.version.clone(),
        };
        let mut app = App {
            name: info.name.clone(),
            title,
            version,
            summary: if info.summary.is_empty() { main.and_then(|(_, t)| key(t, "Comment")).unwrap_or_default() } else { info.summary.clone() },
            kind: info.kind.id().into(),
            command,
            window,
            chromium,
            x11: !chromium && survey.x11,
            appdir,
            files: old.as_ref().is_none_or(|a| a.files),
            network: old.as_ref().is_none_or(|a| a.network),
            development: old.as_ref().is_some_and(|a| a.development),
            entry: String::new(),
            icon: String::new(),
            outside: Vec::new(),
            missing,
            origin: origin.into(),
            size,
            lib32: needs32,
        };

        // Lo de fuera se prepara entero antes de tocar lo que ya había.
        let mut outside: Vec<(PathBuf, Vec<u8>, u32)> = Vec::new();
        if window {
            app.icon = format!("cairn-{}", info.name);
            let wanted = main.and_then(|(_, t)| key(t, "Icon")).unwrap_or_else(|| info.name.clone());
            let published = || item.as_ref().and_then(|i| i.icon()).map(|b| (b, 128));
            if let Some(png) = icon(&tree, info, &wanted, base, work).or_else(published) {
                let size = SIZES.into_iter().min_by_key(|s| s.abs_diff(png.1)).unwrap_or(256);
                outside.push((self.share().join(format!("icons/hicolor/{size}x{size}/apps/{}.png", app.icon)), png.0, 0o644));
            } else {
                app.icon = "application-x-executable".into();
            }
            let mut taken = BTreeSet::new();
            for (path, text) in &visible {
                let is_main = main.is_some_and(|m| m.0 == *path);
                let id = package::clean_name_keeping_case(&path.file_stem().unwrap_or_default().to_string_lossy());
                // Una app descargada no puede ponerse en el lugar de una del sistema.
                let id = if id.is_empty() || id.starts_with("org.cairnos.") || Path::new("/usr/share/applications").join(format!("{id}.desktop")).exists() {
                    format!("cairn-{}", info.name)
                } else {
                    id
                };
                if !taken.insert(id.clone()) {
                    continue;
                }
                let text = rewrite(text, &app, is_main, |w| locate(&tree, info, w));
                outside.push((self.entries().join(format!("{id}.desktop")), text.into_bytes(), 0o644));
                if is_main {
                    app.entry = id;
                }
            }
            if main.is_none() {
                // El id público de la app es el que suelen anunciar sus ventanas.
                app.entry = item.as_ref().map(|i| i.flathub).filter(|f| !f.is_empty()).map_or_else(|| format!("cairn-{}", info.name), str::to_owned);
                let text = format!(
                    "[Desktop Entry]\nType=Application\nName={}\nExec=/usr/bin/cairn run {} -- {}\nIcon={}\nTerminal=false\nX-Cairn-App={}\n",
                    app.title, app.name, quote(&app.command[0]), app.icon, app.name
                );
                outside.push((self.entries().join(format!("{}.desktop", app.entry)), text.into_bytes(), 0o644));
            }
        }
        for path in &commands {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if package::clean_name_keeping_case(&name) == name {
                let text = format!("#!/bin/sh\nexec /usr/bin/cairn run {} -- /usr/bin/{name} \"$@\"\n", app.name);
                outside.push((self.bin().join(name), text.into_bytes(), 0o755));
            }
        }
        // Lo que ya es de otro programa no se pisa.
        let others: BTreeSet<PathBuf> = self.list().into_iter().filter(|a| a.name != app.name).flat_map(|a| a.outside).collect();
        let mine: BTreeSet<PathBuf> = old.iter().flat_map(|a| a.outside.clone()).collect();
        outside.retain(|(p, ..)| !others.contains(p) && (mine.contains(p) || p.symlink_metadata().is_err()));
        app.outside = outside.iter().map(|(p, ..)| p.clone()).collect();
        self.save(&app, &next)?;

        let place = self.directory(&app.name);
        let previous = work.join("anterior");
        if place.symlink_metadata().is_ok() {
            fs::rename(&place, &previous).map_err(failed)?;
        }
        if let Err(e) = fs::rename(&next, &place) {
            let _ = fs::rename(&previous, &place);
            return Err(failed(e));
        }
        for path in mine.difference(&app.outside.iter().cloned().collect()) {
            let _ = fs::remove_file(path);
        }
        for (path, bytes, mode) in outside {
            let temporary = path.with_extension("cairn-nuevo");
            path.parent().map_or(Ok(()), fs::create_dir_all)
                .and_then(|_| fs::write(&temporary, bytes))
                .and_then(|_| fs::set_permissions(&temporary, fs::Permissions::from_mode(mode)))
                .and_then(|_| fs::rename(&temporary, &path))
                .map_err(failed)?;
        }
        Ok(app)
    }

    fn entries(&self) -> PathBuf {
        self.share().join("applications")
    }

    pub fn remove(&self, name: &str, data: bool) -> Result<App, String> {
        let app = self.get(name).ok_or_else(|| format!("«{name}» no está instalado"))?;
        for path in &app.outside {
            // La lista la escribió esta cuenta; aun así solo se borra lo que está en su sitio.
            let safe = !path.components().any(|c| c == Component::ParentDir)
                && (path.starts_with(self.entries()) || path.starts_with(self.share().join("icons")) || path.starts_with(self.bin()));
            if safe {
                let _ = fs::remove_file(path);
            }
        }
        let trash = self.work()?;
        fs::rename(self.directory(name), trash.join("programa")).map_err(failed)?;
        fs::remove_dir_all(trash).map_err(failed)?;
        if data {
            let _ = fs::remove_dir_all(self.data(name));
        }
        Ok(app)
    }

    /// Enlaza de nuevo con otra versión de las bibliotecas de apoyo.
    pub fn relink(&self, base: &Base) -> Result<(), String> {
        for app in self.list() {
            let directory = self.directory(&app.name);
            sandbox::merge(&directory.join("tree"), base, app.lib32 && base.lib32.is_some())?;
            sandbox::index(base, &directory.join("tree"), &directory)?;
        }
        Ok(())
    }
}

/// Programas de 32 bits, o Steam, que trae dentro su cliente de 32 bits comprimido.
fn wants_32(tree: &Path, info: &Info) -> bool {
    info.name == "steam"
        || files(tree).iter().any(|(path, meta)| {
            meta.is_file() && (path.contains("ubuntu12_32") || (meta.len() > 64 && elf::is_32(&tree.join(&path[1..]))))
        })
}

/// Tamaños de icono que busca el escritorio.
const SIZES: [u32; 10] = [512, 256, 192, 128, 96, 64, 48, 32, 24, 16];

fn weigh(path: &Path) -> u64 {
    let Ok(meta) = path.symlink_metadata() else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path).into_iter().flatten().flatten().map(|e| weigh(&e.path())).sum()
}

/// Sigue los enlaces de `path` como si `tree` fuera la raíz; `None` si no existe.
/// Lo que está en `/nix/store` es del sistema y se devuelve tal cual.
fn inside(tree: &Path, path: &str) -> Option<PathBuf> {
    let mut pending: Vec<String> = path.split('/').rev().filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let mut at = PathBuf::new();
    let mut hops = 0;
    while let Some(part) = pending.pop() {
        match part.as_str() {
            "." => continue,
            ".." => {
                at.pop();
                continue;
            }
            _ => at.push(&part),
        }
        let real = tree.join(&at);
        let meta = real.symlink_metadata().ok()?;
        if meta.is_symlink() {
            hops += 1;
            let target = fs::read_link(&real).ok().filter(|_| hops < 40)?;
            if target.starts_with("/nix/store") {
                return Some(pending.iter().rev().fold(target, |p, s| p.join(s))).filter(|p| p.exists());
            }
            at.pop();
            if target.is_absolute() {
                at = PathBuf::new();
            }
            pending.extend(target.to_str()?.split('/').rev().filter(|s| !s.is_empty()).map(str::to_owned));
        }
    }
    Some(tree.join(at))
}

fn read_inside(tree: &Path, path: &str) -> Option<Vec<u8>> {
    let file = inside(tree, path)?;
    let meta = fs::metadata(&file).ok()?;
    (meta.is_file() && meta.len() < 8 << 20).then(|| fs::read(file).ok())?
}

/// Archivos propios del programa (no los enlaces de apoyo), como rutas absolutas.
fn files(tree: &Path) -> Vec<(String, fs::Metadata)> {
    fn walk(tree: &Path, path: &Path, out: &mut Vec<(String, fs::Metadata)>) {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            let (path, Ok(meta)) = (entry.path(), entry.metadata()) else { continue };
            if meta.is_dir() {
                walk(tree, &path, out);
            } else if let Some(name) = path.strip_prefix(tree).ok().and_then(Path::to_str)
                && !(meta.is_symlink() && fs::read_link(&path).is_ok_and(|t| t.starts_with("/nix/store")))
            {
                out.push((format!("/{name}"), meta));
            }
        }
    }
    let mut out = Vec::new();
    walk(tree, tree, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Qué hay dentro del paquete.
struct Survey {
    programs: Vec<(String, elf::Elf, u64)>,
    scripts: Vec<String>,
    libraries: BTreeSet<String>,
    chromium: bool,
    x11: bool,
    draws: bool,
}

impl Survey {
    fn of(tree: &Path) -> Self {
        let mut s = Self { programs: Vec::new(), scripts: Vec::new(), libraries: BTreeSet::new(), chromium: false, x11: false, draws: false };
        let mut needed = BTreeSet::new();
        for (path, meta) in files(tree) {
            let name = path.rsplit('/').next().unwrap_or("").to_owned();
            s.chromium |= matches!(name.as_str(), "chrome_100_percent.pak" | "cef_100_percent.pak");
            if name.contains(".so") {
                s.libraries.insert(name);
            }
            if !meta.is_file() {
                continue;
            }
            if let Some(elf) = elf::read(&tree.join(&path[1..])) {
                needed.extend(elf.needed.iter().cloned());
                if elf.program && meta.permissions().mode() & 0o111 != 0 {
                    s.programs.push((path, elf, meta.len()));
                }
            } else if meta.permissions().mode() & 0o111 != 0
                && fs::File::open(tree.join(&path[1..])).is_ok_and(|mut f| {
                    let mut b = [0; 2];
                    std::io::Read::read_exact(&mut f, &mut b).is_ok() && &b == b"#!"
                })
            {
                s.scripts.push(path);
            }
        }
        let any = |names: &[&str]| needed.iter().any(|n| names.iter().any(|p| n.starts_with(p)));
        let wayland = any(&["libwayland-client", "libwayland-egl", "libgtk-3", "libgtk-4", "libQt5WaylandClient", "libQt6WaylandClient"]);
        let x = any(&["libX11.", "libxcb.", "libGLX", "libgtk-x11-2"]);
        s.x11 = x && !wayland;
        s.draws = x || wayland || s.chromium || any(&["libGL.", "libEGL.", "libvulkan"]);
        s
    }

    /// Bibliotecas que no están ni en el paquete ni en las de apoyo.
    fn missing(&self, tree: &Path, rootfs: &Path) -> Vec<String> {
        let found = |n: &String| self.libraries.contains(n) || [tree.join("usr/lib64"), rootfs.join("usr/lib64")].iter().any(|d| d.join(n).exists());
        let all: BTreeSet<String> = self.programs.iter().flat_map(|(_, e, _)| &e.needed).filter(|n| !found(n)).cloned().collect();
        all.into_iter().collect()
    }

    /// El programa principal cuando el paquete no lo dice.
    fn main(&self, tree: &Path, info: &Info) -> Option<String> {
        let plain = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
        let wanted = plain(&info.name);
        let name = |p: &str| plain(p.rsplit('/').next().unwrap_or("").trim_end_matches(".sh"));
        let depth = |p: &str| p.matches('/').count();
        let mut all: Vec<(&str, u64)> = self.programs.iter().map(|p| (p.0.as_str(), p.2)).chain(self.scripts.iter().map(|s| (s.as_str(), 0))).collect();
        all.retain(|(p, _)| !["chromesandbox", "chromecrashpadhandler", "crashpadhandler", "updater", "install", "uninstall"].contains(&name(p).as_str()));
        // Nombre igual; luego uno contenido en el otro; luego el único que hay arriba.
        let best = |keep: &dyn Fn(&str) -> bool| all.iter().filter(|(p, _)| keep(&name(p))).min_by_key(|(p, _)| depth(p)).map(|(p, _)| p.to_string());
        best(&|n| n == wanted)
            .or_else(|| best(&|n| n.len() > 2 && (wanted.starts_with(n) || n.starts_with(&wanted))))
            .or_else(|| {
                let top = all.iter().map(|(p, _)| depth(p)).min()?;
                let first: Vec<_> = all.iter().filter(|(p, _)| depth(p) == top).collect();
                match first.as_slice() {
                    [only] => Some(only.0.to_owned()),
                    // Varios: el más grande es el programa; los demás, ayudantes.
                    many => many.iter().filter(|(_, n)| *n > 0).max_by_key(|(_, n)| *n).map(|(p, _)| p.to_string()),
                }
            })
            .filter(|p| inside(tree, p).is_some())
    }

    fn why(&self, info: &Info) -> String {
        match info.kind {
            Kind::Tar => "no encontré ningún programa dentro; puede ser un archivo comprimido normal o código fuente".into(),
            _ => "este paquete no trae ningún programa que se pueda abrir (puede ser solo una biblioteca o un complemento)".into(),
        }
    }
}

/// Los programas que cargan la ventana sobre la marcha no la piden en su cabecera,
/// pero llevan escrito el nombre de la biblioteca.
fn draws_inside(program: &Path) -> bool {
    let Ok(mut file) = fs::File::open(program) else { return false };
    let names: [&[u8]; 3] = [b"libwayland-client.so", b"libX11.so", b"libxcb.so"];
    let (mut block, mut kept) = (vec![0; 1 << 20], 0);
    while let Ok(read @ 1..) = std::io::Read::read(&mut file, &mut block[kept..]) {
        let full = kept + read;
        if names.iter().any(|n| block[..full].windows(n.len()).any(|w| w == *n)) {
            return true;
        }
        kept = full.min(32);
        block.copy_within(full - kept..full, 0);
    }
    false
}

/// Ruta absoluta, dentro de su entorno, de la orden de una entrada `Exec`.
fn locate(tree: &Path, info: &Info, word: &str) -> Option<String> {
    let file = |p: &str| inside(tree, p).is_some_and(|f| f.is_file());
    if word.starts_with('/') {
        if file(word) {
            return Some(word.to_owned());
        }
    } else if !word.contains('/') {
        for d in ["/usr/bin", "/usr/sbin", "/usr/games", "/usr/local/bin"] {
            if file(&format!("{d}/{word}")) {
                return Some(format!("{d}/{word}"));
            }
        }
    }
    // Entradas pensadas para otra ruta (las de los .tar): por el nombre del archivo.
    let name = word.rsplit('/').next().filter(|n| !n.is_empty())?;
    let home = format!("/opt/{}/", info.name);
    files(tree)
        .into_iter()
        .filter(|(p, m)| p.starts_with(&home) && p.ends_with(&format!("/{name}")) && m.permissions().mode() & 0o111 != 0)
        .min_by_key(|(p, _)| p.matches('/').count())
        .map(|(p, _)| p)
}

// ---- Entradas de escritorio ----------------------------------------------------

fn desktop_entries(tree: &Path) -> Vec<(PathBuf, String)> {
    let mut list: Vec<(String, usize)> = files(tree)
        .into_iter()
        .filter(|(p, _)| p.ends_with(".desktop") && !p.contains("/autostart/") && !p.contains("/locale/"))
        .map(|(p, _)| {
            let rank = if p.starts_with("/usr/share/applications/") { 0 } else { p.matches('/').count() };
            (p, rank)
        })
        .collect();
    list.sort_by_key(|(p, r)| (*r, p.clone()));
    // Con entradas en su sitio oficial, las sueltas son copias o plantillas.
    if list.first().is_some_and(|(_, r)| *r == 0) {
        list.retain(|(_, r)| *r == 0);
    } else {
        list.truncate(1);
    }
    list.into_iter()
        .filter_map(|(p, _)| Some((PathBuf::from(&p), String::from_utf8_lossy(&read_inside(tree, &p)?).into_owned())))
        .filter(|(_, t)| key(t, "Exec").is_some())
        .collect()
}

/// Valor de una clave de `[Desktop Entry]`.
fn key(text: &str, name: &str) -> Option<String> {
    let mut on = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            on = line == "[Desktop Entry]";
        } else if on && let Some((k, v)) = line.split_once('=') && k.trim() == name {
            return Some(v.trim().chars().filter(|c| !c.is_control()).collect::<String>()).filter(|v| !v.is_empty());
        }
    }
    None
}

fn is_field(word: &str) -> bool {
    word.len() == 2 && word.starts_with('%')
}

fn split(value: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => word.extend(chars.next()),
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
            }
            _ => word.push(c),
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || "/._-+:=,@%".contains(c)) {
        return word.to_owned();
    }
    let mut out = String::from("\"");
    for c in word.chars() {
        if matches!(c, '"' | '\\' | '`' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out + "\""
}

/// Entrada para Aplicaciones: abre el programa en su entorno y con su icono.
fn rewrite(text: &str, app: &App, main: bool, locate: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut group = String::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            group = line.to_owned();
            out += &format!("{line}\n");
            if line == "[Desktop Entry]" {
                out += &format!("X-Cairn-App={}\n", app.name);
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "Exec" => {
                let mut words = split(v);
                if app.appdir.is_some() {
                    if !words.is_empty() {
                        words[0] = app.command[0].clone();
                    }
                } else if let Some(first) = words.first_mut() {
                    *first = locate(first).unwrap_or_else(|| app.command[0].clone());
                }
                let words: Vec<String> = words.iter().map(|w| quote(w)).collect();
                out += &format!("Exec=/usr/bin/cairn run {} -- {}\n", app.name, words.join(" "));
            }
            "Icon" if group == "[Desktop Entry]" => out += &format!("Icon={}\n", app.icon),
            // Dependen de archivos y servicios que fuera de su entorno no existen.
            "TryExec" | "DBusActivatable" | "Path" | "Icon" => {}
            "NoDisplay" if main => {}
            _ => out += &format!("{line}\n"),
        }
    }
    if key(&out, "Icon").is_none() {
        out = out.replacen("[Desktop Entry]\n", &format!("[Desktop Entry]\nIcon={}\n", app.icon), 1);
    }
    out
}

/// PNG del icono y su tamaño.
fn icon(tree: &Path, info: &Info, wanted: &str, base: &Base, work: &Path) -> Option<(Vec<u8>, u32)> {
    let width = |b: &[u8]| (b.starts_with(b"\x89PNG\r\n\x1a\n")).then(|| u32::from_be_bytes(b[16..20].try_into().unwrap()));
    let stem = wanted.rsplit('/').next().unwrap_or(wanted).trim_end_matches(".png").trim_end_matches(".svg").to_lowercase();
    let all = files(tree);
    let ends = |p: &str, e: &str| p.to_lowercase().ends_with(e);
    let named = |p: &str| {
        let file = p.rsplit('/').next().unwrap_or("").to_lowercase();
        file.rsplit_once('.').is_some_and(|(s, _)| s == stem || s == info.name)
    };
    let mut found: Vec<(Vec<u8>, u32)> = Vec::new();
    if wanted.starts_with('/') {
        found.extend(read_inside(tree, wanted).and_then(|b| Some((width(&b)?, b))).map(|(w, b)| (b, w)));
    }
    // Primero los que llevan su nombre; si no, los que parecen un logotipo.
    let tests: [&dyn Fn(&str) -> bool; 2] = [&named, &|p| {
        let file = p.rsplit('/').next().unwrap_or("").to_lowercase();
        p.matches('/').count() < 8 && ["icon", "logo", "default128", "default256"].iter().any(|w| file.contains(w))
    }];
    for keep in tests {
        if found.is_empty() {
            for (p, _) in all.iter().filter(|(p, _)| ends(p, ".png") && keep(p)).take(40) {
                if let Some(b) = read_inside(tree, p)
                    && b.len() > 24
                    && let Some(w) = width(&b)
                {
                    found.push((b, w));
                }
            }
        }
        if found.iter().all(|f| f.1 < 64)
            && let Some((svg, _)) = all.iter().find(|(p, _)| ends(p, ".svg") && !p.contains("symbolic") && keep(p))
            && let Some(real) = inside(tree, svg)
            && sandbox::rasterize(base, tree, &real, work).is_ok()
            && let Ok(b) = fs::read(work.join("icono.png"))
            && let Some(w) = width(&b)
        {
            return Some((b, w));
        }
    }
    // El mayor hasta 512: más grande solo ocupa.
    found.into_iter().filter(|f| f.1 <= 1024).max_by_key(|f| if f.1 <= 512 { f.1 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("cairn-apps-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        root
    }

    fn info(name: &str) -> Info {
        Info { kind: Kind::Deb, name: name.into(), title: name.into(), version: "1".into(), summary: String::new(), size: 0 }
    }

    #[test]
    fn links_never_leave_the_package() {
        let t = tree("links");
        fs::create_dir_all(t.join("opt/app")).unwrap();
        fs::write(t.join("opt/app/app"), "x").unwrap();
        symlink("/opt/app/app", t.join("usr/bin/app")).unwrap();
        symlink("../../../../../../etc/passwd", t.join("usr/bin/fuera")).unwrap();
        symlink("bucle", t.join("usr/bin/bucle")).unwrap();
        assert_eq!(inside(&t, "/usr/bin/app"), Some(t.join("opt/app/app")));
        assert_eq!(inside(&t, "/usr/bin/fuera"), None, "apunta a la raíz del paquete, donde no existe");
        assert_eq!(inside(&t, "/usr/bin/bucle"), None);
        assert_eq!(locate(&t, &info("app"), "app").as_deref(), Some("/usr/bin/app"));
        assert_eq!(locate(&t, &info("app"), "/otro/fuera"), None);
        let _ = fs::remove_dir_all(t);
    }

    #[test]
    fn entries_open_inside_their_sandbox() {
        let app = App {
            name: "discord".into(), title: "Discord".into(), version: "1".into(), summary: String::new(), kind: "deb".into(),
            command: vec!["/usr/share/discord/Discord".into()], window: true, chromium: true, x11: false, appdir: None, files: true, lib32: false,
            network: true, development: true, entry: "discord".into(), icon: "cairn-discord".into(), outside: vec!["/a b".into()], missing: vec![], origin: String::new(), size: 1,
        };
        assert_eq!(App::parse(&app.json()), Some(app.clone()));
        let text = "[Desktop Entry]\nName=Discord\nExec=/usr/share/discord/Discord --url=\"a b\" %U\nTryExec=discord\nIcon=discord\nPath=/usr/bin\n[Desktop Action x]\nName=X\nExec=discord --x\n";
        let new = rewrite(text, &app, true, |w| (w == "discord").then(|| "/usr/bin/discord".into()));
        assert_eq!(
            new,
            "[Desktop Entry]\nX-Cairn-App=discord\nName=Discord\nExec=/usr/bin/cairn run discord -- /usr/share/discord/Discord \"--url=a b\" %U\n\
             Icon=cairn-discord\n[Desktop Action x]\nName=X\nExec=/usr/bin/cairn run discord -- /usr/bin/discord --x\n"
        );
    }

    #[test]
    fn quoting_survives_a_round_trip() {
        for w in ["simple", "con espacio", "a\"b", "$HOME", "c\\d"] {
            assert_eq!(split(&quote(w)), [w]);
        }
    }
}
