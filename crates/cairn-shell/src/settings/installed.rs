//! Las entradas visibles del lanzador, enriquecidas con el registro de la tienda.
use super::*;
use crate::apps::AppEntry;
use serde_json::Value;
use std::{collections::BTreeMap, fs, os::fd::AsRawFd, process::Command, thread::JoinHandle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Select(usize),
    Back,
    Filter(usize),
    Sort,
    Refresh,
    Open,
    Clear,
    Remove,
    Confirm,
    Cancel,
}

#[derive(Clone)]
struct App {
    entry: AppEntry,
    source: &'static str,
    version: String,
    program: Option<String>,
    size: Option<u64>,
    cache: Option<PathBuf>,
    cached: u64,
    permissions: Vec<String>,
    defaults: Vec<String>,
}
#[derive(Default)]
pub struct Panel {
    pub(super) query: String,
    rows: Vec<App>,
    pub(super) selected: Option<usize>,
    filter: usize,
    sort: usize,
    active: bool,
    confirm: Option<Press>,
    worker: Option<JoinHandle<Report>>,
    started: Option<std::time::Instant>,
    operation: Option<Press>,
    subject: String,
    message: Option<&'static str>,
    previous: f32,
}
struct Report {
    rows: Vec<App>,
    message: Option<&'static str>,
    keep: Option<String>,
}

fn valid(id: &str) -> bool {
    id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

// Mantén abierto cada directorio para no seguir enlaces dentro de la cuenta.
fn cache_dir(home: &Path, relative: &Path) -> std::io::Result<std::os::fd::OwnedFd> {
    use rustix::fs::{Mode, OFlags, openat};
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
    let mut dir = rustix::fs::open(home, flags, Mode::empty())?;
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        dir = openat(&dir, name, flags, Mode::empty())?;
    }
    Ok(dir)
}
fn cache(home: &Path, relative: &Path, clear: bool) -> std::io::Result<u64> {
    let dir = cache_dir(home, relative)?;
    let mut bytes = 0;
    for item in fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))? {
        let item = item?;
        if !clear {
            bytes += tree_size(&item.path(), 32).0
        } else if item.file_type()?.is_dir() {
            fs::remove_dir_all(item.path())?
        } else {
            fs::remove_file(item.path())?
        }
    }
    Ok(bytes)
}
fn associations(home: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for file in [
        home.join(".config/mimeapps.list"),
        PathBuf::from("/etc/xdg/mimeapps.list"),
        home.join(".local/share/applications/mimeapps.list"),
        PathBuf::from("/usr/local/share/applications/mimeapps.list"),
        PathBuf::from("/usr/share/applications/mimeapps.list"),
    ] {
        let mut active = false;
        for line in fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .map(str::trim)
        {
            if line.starts_with('[') {
                active = line == "[Default Applications]"
            } else if active
                && !line.starts_with('#')
                && let Some((mime, apps)) = line.split_once('=')
                && let Some(id) = apps
                    .split(';')
                    .find_map(|s| s.trim().strip_suffix(".desktop"))
            {
                map.entry(mime.trim().to_owned())
                    .or_insert_with(|| id.to_owned());
            }
        }
    }
    map
}
fn permissions(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut context = false;
    for line in text.lines() {
        if line.starts_with('[') {
            context = line == "[Context]";
            continue;
        }
        if !context {
            continue;
        }
        let Some((key, values)) = line.split_once('=') else {
            continue;
        };
        for v in values
            .split(';')
            .filter(|v| !v.is_empty() && !v.starts_with('!'))
        {
            let access = match (key, v) {
                ("shared", "network") => tr("Internet").into(),
                ("sockets", "pulseaudio") => tr("Sonido").into(),
                ("sockets", "wayland" | "x11" | "fallback-x11") => tr("Pantalla").into(),
                ("filesystems", _) => format!("{} · {v}", tr("Archivos")),
                ("devices", _) => format!("{} · {v}", tr("Dispositivos")),
                ("sockets" | "shared" | "features", _) => v.to_string(),
                _ => continue,
            };
            if !out.contains(&access) {
                out.push(access)
            }
        }
    }
    out
}
fn record(
    entry: AppEntry,
    data: &Value,
    home: &Path,
    defaults: &BTreeMap<String, String>,
    system_version: &str,
) -> App {
    let id = &entry.desktop_id;
    let system = crate::apps::system_id(id).is_some()
        || Path::new("/usr/share/applications")
            .join(format!("{id}.desktop"))
            .is_file();
    let mut app = App {
        source: if system { "Sistema" } else { "Otros" },
        version: String::new(),
        program: None,
        size: None,
        cache: None,
        cached: 0,
        permissions: vec![],
        defaults: defaults
            .iter()
            .filter(|(_, owner)| *owner == id)
            .map(|(mime, _)| mime.clone())
            .collect(),
        entry: entry.clone(),
    };
    if system {
        if crate::apps::system_id(id).is_some() {
            app.version = system_version.to_owned();
        }
        app.cache = match entry.id.as_str() {
            "tienda" => Some(".cache/cairn/tienda".into()),
            "navegador" => Some(".cache/BraveSoftware/Brave-Browser".into()),
            _ => None,
        };
    } else {
        for group in ["flatpaks", "apps", "programs"] {
            let Some(row) = data[group].as_array().into_iter().flatten().find(|r| {
                r["entry"] == *id
                    || r["entries"]
                        .as_array()
                        .is_some_and(|es| es.iter().any(|e| e == id))
                    || group == "flatpaks" && r["id"] == *id
            }) else {
                continue;
            };
            let Some(name) = row[if group == "flatpaks" { "id" } else { "name" }]
                .as_str()
                .filter(|s| valid(s))
            else {
                continue;
            };
            app.version = row["version"].as_str().unwrap_or_default().into();
            app.program = Some(name.into());
            match group {
                "flatpaks" => {
                    app.source = "Flathub";
                    app.cache = Some(format!(".var/app/{name}/cache").into());
                    let files = home
                        .join(".local/share/flatpak/app")
                        .join(name)
                        .join("current/active/files");
                    if files.is_dir() {
                        app.size = Some(tree_size(&files, 32).0)
                    }
                    if let Ok(result) = Command::new("/usr/bin/flatpak")
                        .args(["--user", "info", "--show-permissions", name])
                        .output()
                        && result.status.success()
                    {
                        app.permissions = permissions(&String::from_utf8_lossy(&result.stdout));
                    }
                }
                "apps" => {
                    app.source = "Cairn";
                    app.size = row["size"].as_u64();
                    app.cache = Some(format!(".local/share/cairn/data/{name}/.cache").into());
                    for (key, label) in [
                        ("files", tr("Archivos")),
                        ("network", tr("Internet")),
                        ("x11", "X11"),
                    ] {
                        if row[key] == true {
                            app.permissions.push(label.into())
                        }
                    }
                }
                _ => app.source = "Nix",
            }
            break;
        }
    }
    if let Some(path) = &app.cache {
        app.cached = cache(home, path, false).unwrap_or_default();
    }
    app
}
fn uninstall(name: &str) -> Command {
    let mut cmd = Command::new("/usr/bin/cairn");
    cmd.args(["remove", name, "--datos"]);
    cmd
}

fn verify(home: &Path, op: Press, app: &App, data: &Value, rows: &[App]) -> &'static str {
    if op == Press::Clear {
        return match app.cache.as_ref().map(|p| cache(home, p, false)) {
            Some(Ok(0)) => "Caché borrada",
            Some(Ok(_)) => "Aún hay archivos en la caché",
            _ => "No se pudo verificar el resultado",
        };
    }
    let (group, key) = match app.source {
        "Flathub" => ("flatpaks", "id"),
        "Cairn" => ("apps", "name"),
        "Nix" => ("programs", "name"),
        _ => return "No se pudo verificar el resultado",
    };
    let (Some(list), Some(name)) = (data[group].as_array(), app.program.as_deref()) else {
        return "No se pudo verificar el resultado";
    };
    if list.iter().any(|r| r[key] == name)
        || rows
            .iter()
            .any(|r| r.entry.desktop_id == app.entry.desktop_id)
    {
        return "La aplicación sigue en la lista";
    }
    if let Some(parent) = app.cache.as_deref().and_then(Path::parent) {
        match fs::read_dir(home.join(parent)) {
            Ok(mut dir) => {
                if dir.next().is_some() {
                    return "Aplicación desinstalada con datos pendientes";
                }
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return "No se pudo verificar el resultado";
            }
            _ => {}
        }
    }
    "Aplicación desinstalada"
}

fn scan(home: PathBuf, version: String, task: Option<(Press, App)>) -> Report {
    let mut keep = None;
    let mut message = None;
    if let Some((op, app)) = task.as_ref() {
        let op = *op;
        let ok = match op {
            Press::Clear => app
                .cache
                .as_ref()
                .is_some_and(|p| cache(&home, p, true).is_ok()),
            Press::Remove => app.program.as_ref().is_some_and(|name| {
                uninstall(name)
                    .stdin(std::process::Stdio::null())
                    .output()
                    .is_ok_and(|r| r.status.success())
            }),
            _ => false,
        };
        if !ok || op == Press::Clear {
            keep = Some(app.entry.desktop_id.clone())
        }
        if !ok {
            message = Some("No se pudo completar la acción");
        }
    }
    let data = Command::new("/usr/bin/cairn")
        .arg("__describe")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice(&o.stdout).ok())
        .unwrap_or(Value::Null);
    if data.is_null() && task.is_none() {
        message = Some("Información de instalación incompleta")
    }
    let defaults = associations(&home);
    let rows: Vec<App> = crate::apps::catalog()
        .into_iter()
        .map(|a| record(a, &data, &home, &defaults, &version))
        .collect();
    if let Some((op, app)) = task
        && message.is_none()
    {
        message = Some(verify(&home, op, &app, &data, &rows));
    }
    Report {
        rows,
        message,
        keep,
    }
}

impl Settings {
    fn refresh_apps(&mut self, task: Option<(Press, App)>) {
        let home = self.home.clone();
        let version = self
            .sys
            .packages
            .iter()
            .find(|p| p.name == "cairn-desktop")
            .map(|p| p.version.clone())
            .unwrap_or_default();
        self.scroll = 0.;
        self.installed.started = Some(std::time::Instant::now());
        self.installed.operation = task.as_ref().map(|(op, _)| *op);
        self.installed.subject = task
            .as_ref()
            .map(|(_, a)| a.entry.name.clone())
            .unwrap_or_default();
        self.installed.message = None;
        self.installed.worker = Some(std::thread::spawn(move || scan(home, version, task)));
    }
    pub(crate) fn poll_apps(&mut self) -> bool {
        let active = self.section == Section::Apps;
        let panel = &mut self.installed;
        let entered = active && !panel.active;
        panel.active = active;
        if panel.worker.as_ref().is_some_and(|w| w.is_finished()) {
            if let Ok(report) = panel.worker.take().unwrap().join() {
                panel.rows = report.rows;
                for a in &panel.rows {
                    crate::app_icons::register_catalog(std::slice::from_ref(&a.entry))
                }
                panel.message = report.message;
                panel.selected = report
                    .keep
                    .and_then(|id| panel.rows.iter().position(|r| r.entry.desktop_id == id));
            } else {
                panel.message = Some("No se pudo completar la acción")
            }
            panel.confirm = None;
            return true;
        }
        if entered && panel.worker.is_none() {
            panel.selected = None;
            panel.confirm = None;
            self.refresh_apps(None);
            return true;
        }
        self.apps_animating()
    }
    pub(crate) fn apps_animating(&self) -> bool {
        self.section == Section::Apps
            && self.installed.worker.is_some()
            && !self.prefs.reduced_motion
    }
    pub(super) fn app_press(&mut self, press: Press) {
        let a = &mut self.installed;
        if a.worker.is_some() {
            return;
        }
        a.message = None;
        match press {
            Press::Filter(n) => {
                a.filter = n;
                self.scroll = 0.
            }
            Press::Sort => {
                a.sort = (a.sort + 1) % 4;
                self.scroll = 0.
            }
            Press::Select(i) => {
                a.previous = self.scroll;
                a.selected = Some(i);
                a.confirm = None;
                self.scroll = 0.
            }
            Press::Back => {
                if a.confirm.take().is_none() {
                    a.selected = None;
                    self.scroll = a.previous;
                }
            }
            Press::Cancel => a.confirm = None,
            Press::Remove | Press::Clear => a.confirm = Some(press),
            Press::Refresh => self.refresh_apps(None),
            Press::Open => {
                if let Some(app) = a.selected.and_then(|i| a.rows.get(i))
                    && crate::launch::launch_entry(&app.entry).is_err()
                {
                    a.message = Some("No se pudo completar la acción")
                }
            }
            Press::Confirm => {
                if let Some(op) = a.confirm.take()
                    && let Some(app) = a.selected.and_then(|i| a.rows.get(i)).cloned()
                {
                    self.scroll = 0.;
                    self.refresh_apps(Some((op, app)))
                }
            }
        }
    }
}

fn choice(
    p: &mut P,
    widgets: &mut Vec<(Rect, Action)>,
    r: Rect,
    label: &str,
    press: Press,
    on: bool,
) {
    let k = p.k;
    p.c.fill_rounded(r, 9., if on { k.accent_soft } else { k.card });
    let text = ellipsis(p.t, label, r.w - 10., 12.5, 600.);
    p.text_c(
        r.x + r.w / 2.,
        r.y + r.h / 2. + 4.,
        &text,
        12.5,
        600.,
        if on { k.accent_text } else { k.fg },
    );
    widgets.push((r, Action::App(press)));
}
fn source(a: &App) -> &str {
    if a.source == "Sistema" {
        tr("Sistema")
    } else if a.source == "Otros" {
        tr("Otros")
    } else {
        a.source
    }
}
fn size(a: &App) -> String {
    a.size.map(fmt_bytes).unwrap_or_else(|| "—".into())
}

impl Settings {
    pub(super) fn paint_apps(&mut self, p: &mut P, x: f32, mut y: f32, w: f32) -> f32 {
        let k = p.k;
        let panel = &self.installed;
        let widgets = &mut self.widgets;
        if panel.worker.is_some() {
            let label = match panel.operation {
                Some(Press::Clear) => tr("Borrando caché…"),
                Some(Press::Remove) => tr("Desinstalando…"),
                _ => tr("Cargando aplicaciones…"),
            };
            let t = if self.prefs.reduced_motion {
                0.
            } else {
                panel.started.map_or(0., |at| at.elapsed().as_secs_f32())
            };
            p.c.fill_rounded(Rect::new(x, y, w, 96.), 16., k.card);
            p.ring(x + 43., y + 48., 19., None, t);
            let named = !panel.subject.is_empty();
            p.text(
                x + 84.,
                y + if named { 42. } else { 53. },
                label,
                15.,
                600.,
                k.fg,
            );
            if named {
                let title = ellipsis(p.t, &panel.subject, w - 104., 13., 500.);
                p.text(x + 84., y + 65., &title, 13., 500., k.muted);
            }
            return y + 110.;
        }
        if let Some(msg) = panel.message {
            let ok = matches!(msg, "Caché borrada" | "Aplicación desinstalada");
            let color = if ok { k.accent_text } else { k.fg };
            let text = if panel.subject.is_empty() {
                tr(msg).to_owned()
            } else {
                format!("{} · {}", tr(msg), panel.subject)
            };
            let label = ellipsis(p.t, &text, w - 60., 13., 600.);
            p.c.fill_rounded(
                Rect::new(x, y, w, 44.),
                12.,
                if ok { k.accent_soft } else { k.card },
            );
            p.text(
                x + 16.,
                y + 28.,
                if ok { "✓" } else { "!" },
                16.,
                700.,
                color,
            );
            p.text(x + 40., y + 27., &label, 13., 600., color);
            y += 58.;
        }
        if let Some(a) = panel.selected.and_then(|i| panel.rows.get(i)) {
            choice(
                p,
                widgets,
                Rect::new(x, y, 100., 32.),
                &format!("‹  {}", tr("Volver")),
                Press::Back,
                false,
            );
            y += 48.;
            let card = Rect::new(x, y, w, 92.);
            p.c.fill_rounded(card, 16., k.card);
            crate::desktop_render::draw_app_icon(
                p.c,
                Rect::new(x + 18., y + 18., 56., 56.),
                &a.entry.id,
                &a.entry.name,
                p.t,
            );
            let title = ellipsis(p.t, &a.entry.name, w - 218., 19., 700.);
            p.text(x + 90., y + 40., &title, 19., 700., k.fg);
            p.text(x + 90., y + 64., source(a), 13., 500., k.muted);
            if a.entry.id != "ajustes" && panel.confirm.is_none() {
                choice(
                    p,
                    widgets,
                    Rect::new(x + w - 110., y + 28., 94., 36.),
                    tr("Abrir"),
                    Press::Open,
                    true,
                );
            }
            y += 106.;
            let half = (w - 10.) / 2.;
            if let Some(op) = panel.confirm {
                let question = if op == Press::Clear {
                    tr("Se borrarán solo los archivos temporales.")
                } else if a.source == "Nix" {
                    tr("Se desinstalará la aplicación. Nix no identifica sus datos personales.")
                } else {
                    tr(
                        "Se eliminarán la aplicación, sus datos privados, ajustes y caché. Esta acción es irreversible.",
                    )
                };
                y = p.wrap(x, y + 14., w, question, 13., k.fg, 19.) + 6.;
                choice(
                    p,
                    widgets,
                    Rect::new(x, y, half, 36.),
                    tr("Cancelar"),
                    Press::Cancel,
                    false,
                );
                choice(
                    p,
                    widgets,
                    Rect::new(x + half + 10., y, half, 36.),
                    if op == Press::Clear {
                        tr("Borrar caché")
                    } else {
                        tr("Desinstalar")
                    },
                    Press::Confirm,
                    true,
                );
            } else {
                let clear = Rect::new(x, y, half, 36.);
                if a.cached > 0 {
                    choice(p, widgets, clear, tr("Borrar caché"), Press::Clear, false)
                } else {
                    button(p, clear, tr("Borrar caché"), false)
                }
                let remove = Rect::new(x + half + 10., y, half, 36.);
                if a.program.is_some() {
                    choice(p, widgets, remove, tr("Desinstalar"), Press::Remove, false)
                } else {
                    button(p, remove, tr("Desinstalar"), false)
                }
            }
            y += 52.;
            let version = if a.version.is_empty() {
                "—".into()
            } else {
                a.version.clone()
            };
            let cache = if a.cache.is_some() {
                fmt_bytes(a.cached)
            } else {
                "—".into()
            };
            y = kv_card(
                p,
                x,
                y,
                w,
                None,
                &[
                    (
                        if a.source == "Sistema" {
                            "CairnOS"
                        } else {
                            tr("Versión")
                        },
                        version,
                    ),
                    (tr("Tamaño"), size(a)),
                    (tr("Caché"), cache),
                ],
            ) + 20.;
            for (title, values, empty) in [
                (
                    tr("Permisos"),
                    &a.permissions,
                    tr("Sin información de permisos individuales"),
                ),
                (
                    tr("Predeterminada para"),
                    &a.defaults,
                    tr("Sin asociaciones predeterminadas"),
                ),
            ] {
                p.label(x, y + 12., title);
                y += 24.;
                let mut labels = Vec::new();
                for raw in values {
                    let label = match raw.as_str() {
                        "inode/directory" => tr("Carpetas"),
                        "x-scheme-handler/http" | "x-scheme-handler/https" | "text/html" => {
                            tr("Enlaces web")
                        }
                        "application/pdf" => "PDF",
                        "application/x-deb"
                        | "application/vnd.debian.binary-package"
                        | "application/x-rpm"
                        | "application/x-redhat-package-manager"
                        | "application/vnd.appimage" => tr("Instaladores"),
                        "application/x-tar"
                        | "application/x-compressed-tar"
                        | "application/x-xz-compressed-tar"
                        | "application/x-bzip-compressed-tar"
                        | "application/x-bzip2-compressed-tar"
                        | "application/x-zstd-compressed-tar" => tr("Archivos comprimidos"),
                        _ => raw.as_str(),
                    };
                    if !labels.contains(&label) {
                        labels.push(label)
                    }
                }
                if labels.is_empty() {
                    labels.push(empty)
                }
                p.c.fill_rounded(
                    Rect::new(x, y, w, labels.len() as f32 * 36. + 8.),
                    RADIUS,
                    k.card,
                );
                for label in labels {
                    let value = ellipsis(p.t, label, w - 32., 13., 500.);
                    p.text(x + 16., y + 26., &value, 13., 500., k.fg);
                    y += 36.;
                }
                y += 26.;
            }
            return y;
        }
        let r = Rect::new(x, y, w - 116., 40.);
        field(
            p,
            r,
            "Search",
            &panel.query,
            tr("Buscar aplicaciones"),
            self.focus == Some(Field::Apps),
        );
        widgets.push((r, Action::Focus(Field::Apps)));
        choice(
            p,
            widgets,
            Rect::new(x + w - 106., y, 106., 40.),
            tr("Actualizar"),
            Press::Refresh,
            false,
        );
        y += 52.;
        let filters = [
            tr("Todas"),
            tr("Usuario"),
            tr("Sistema"),
            tr("Predeterminadas"),
        ];
        let unit = (w - 18.) / 4.;
        for (i, label) in filters.iter().enumerate() {
            choice(
                p,
                widgets,
                Rect::new(x + i as f32 * (unit + 6.), y, unit, 34.),
                label,
                Press::Filter(i),
                i == panel.filter,
            );
        }
        y += 46.;
        let mut list: Vec<_> = panel
            .rows
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                a.entry.matches(panel.query.trim())
                    && match panel.filter {
                        1 => a.source != "Sistema",
                        2 => a.source == "Sistema",
                        3 => !a.defaults.is_empty(),
                        _ => true,
                    }
            })
            .collect();
        match panel.sort {
            1 => list.reverse(),
            2 => list.sort_by_key(|(_, a)| std::cmp::Reverse(a.size)),
            3 => list.sort_by_key(|(_, a)| std::cmp::Reverse(a.cached)),
            _ => {}
        }
        p.text(
            x,
            y + 21.,
            &trf("Instaladas ({})", &[&list.len()]),
            13.,
            600.,
            k.muted,
        );
        let sort = [
            format!("{} ↑", tr("Nombre")),
            format!("{} ↓", tr("Nombre")),
            format!("{} ↓", tr("Tamaño")),
            format!("{} ↓", tr("Caché")),
        ];
        choice(
            p,
            widgets,
            Rect::new(x + w - 140., y, 140., 30.),
            &sort[panel.sort],
            Press::Sort,
            false,
        );
        y += 42.;
        if list.is_empty() {
            p.text_c(
                x + w / 2.,
                y + 36.,
                tr("Sin aplicaciones"),
                14.,
                500.,
                k.muted,
            );
            return y + 72.;
        }
        p.c.fill_rounded(Rect::new(x, y, w, list.len() as f32 * 68.), 14., k.card);
        for (pos, (i, a)) in list.into_iter().enumerate() {
            let r = Rect::new(x, y, w, 68.);
            y += 68.;
            if y < 0. || r.y > self.view_h + HEAD_H {
                continue;
            }
            if pos > 0 {
                p.c.fill_rect(Rect::new(x + 68., r.y, w - 82., 1.), k.line)
            }
            crate::desktop_render::draw_app_icon(
                p.c,
                Rect::new(x + 14., r.y + 14., 40., 40.),
                &a.entry.id,
                &a.entry.name,
                p.t,
            );
            let name = ellipsis(p.t, &a.entry.name, w - 203., 15., 600.);
            p.text(x + 68., r.y + 29., &name, 15., 600., k.fg);
            let mut sub = source(a).to_owned();
            if !a.defaults.is_empty() {
                sub.push_str("  ·  ");
                sub.push_str(tr("Predeterminada"))
            }
            let sub = ellipsis(p.t, &sub, w - 203., 12., 400.);
            p.text(x + 68., r.y + 48., &sub, 12., 400., k.muted);
            let bytes = if panel.sort == 3 && a.cache.is_some() {
                fmt_bytes(a.cached)
            } else if panel.sort == 3 {
                String::new()
            } else {
                a.size.map(fmt_bytes).unwrap_or_default()
            };
            p.text_r(x + w - 40., r.y + 39., &bytes, 12.5, 500., k.muted);
            p.text_r(x + w - 16., r.y + 40., "›", 21., 500., k.muted);
            widgets.push((r, Action::App(Press::Select(i))));
        }
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;
    use serde_json::json;

    fn sample(id: &str) -> App {
        let entry = crate::apps::parse(
            id,
            "[Desktop Entry]\nType=Application\nName=Prueba\nExec=demo\n",
            "es",
        )
        .unwrap();
        let data = json!({"apps":[{"name":"demo","entry":id,"version":"2.5","size":4200,"network":true}],"programs":[{"name":"bash","entries":[]}]});
        record(
            entry,
            &data,
            Path::new("/nonexistent"),
            &BTreeMap::from([("text/plain".into(), id.into())]),
            "1.0",
        )
    }
    #[test]
    fn matches_launchers_and_protects_system_apps() {
        let user = sample("demo.cairn.test");
        assert_eq!(user.program.as_deref(), Some("demo"));
        assert_eq!(user.version, "2.5");
        assert_eq!(user.defaults, ["text/plain"]);
        assert_eq!(user.permissions, [tr("Internet")]);
        assert!(sample("org.cairnos.Files").program.is_none());
        assert!(!valid("../documents"));
    }
    #[test]
    fn permissions_ignore_revocations_and_unrelated_keys() {
        assert_eq!(
            permissions(
                "[Context]\nshared=network;\nsockets=wayland;x11;\nfilesystems=!home;\n[Environment]\ndevices=all;"
            ),
            [tr("Internet"), tr("Pantalla")]
        );
    }
    #[test]
    fn verifies_removal_against_registry_launcher_and_files() {
        let app = sample("demo.cairn.test");
        let home = std::env::temp_dir().join(format!("cairn-verify-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let check = |data: &Value, rows: &[App]| verify(&home, Press::Remove, &app, data, rows);
        let empty = json!({"apps":[]});
        assert_eq!(
            check(&Value::Null, &[]),
            "No se pudo verificar el resultado"
        );
        assert_eq!(
            check(&json!({"apps":[{"name":"demo"}]}), &[]),
            "La aplicación sigue en la lista"
        );
        assert_eq!(
            check(&empty, std::slice::from_ref(&app)),
            "La aplicación sigue en la lista"
        );
        assert_eq!(check(&empty, &[]), "Aplicación desinstalada");
        let cache = home.join(app.cache.as_ref().unwrap());
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("data"), b"test").unwrap();
        assert_eq!(
            check(&empty, &[]),
            "Aplicación desinstalada con datos pendientes"
        );
        assert_eq!(
            verify(&home, Press::Clear, &app, &empty, &[]),
            "Aún hay archivos en la caché"
        );
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn ring_follows_real_progress_and_rotates_only_when_unknown() {
        let k = Kit::new(&prefs::theme(&Desktop::default()));
        let render = |fraction, t| {
            let mut c = Canvas::new(48, 48);
            P {
                c: &mut c,
                t: &mut NoText,
                k: &k,
            }
            .ring(24., 24., 18., fraction, t);
            c.data
        };
        let ink = |f| render(Some(f), 0.).iter().map(|p| p[3]).sum::<f32>();
        assert!(ink(0.) < ink(0.5) && ink(0.5) < ink(1.));
        assert_eq!(render(Some(0.42), 0.), render(Some(0.42), 0.5));
        assert_ne!(render(None, 0.), render(None, 0.5));
    }

    #[test]
    fn clear_only_the_selected_cache() {
        let home = std::env::temp_dir().join(format!("cairn-app-cache-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let path = Path::new(".var/app/org.demo.App/cache");
        let dir = home.join(path);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/file"), b"test").unwrap();
        fs::write(home.join("document"), b"keep").unwrap();
        std::os::unix::fs::symlink(&home, dir.join("link")).unwrap();
        assert!(cache(&home, path, false).unwrap() > 0);
        cache(&home, path, true).unwrap();
        assert_eq!(cache(&home, path, false).unwrap(), 0);
        std::os::unix::fs::symlink(&home, home.join("alias")).unwrap();
        assert!(cache(&home, Path::new("alias"), true).is_err());
        assert_eq!(fs::read(home.join("document")).unwrap(), b"keep");
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn uninstall_requests_private_data_removal() {
        let cmd = uninstall("org.demo.App");
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            ["remove", "org.demo.App", "--datos"]
        );
    }

    #[test]
    fn browse_filter_and_cancel_uninstall() {
        let mut ui = Settings::new(Desktop::default(), System::default(), "/nonexistent".into());
        ui.section = Section::Apps;
        ui.installed.rows = vec![sample("org.cairnos.Files"), sample("demo.cairn.test")];
        let has = |ui: &Settings, press| ui.widgets.iter().any(|(_, a)| a == &Action::App(press));
        ui.app_press(Press::Filter(1));
        ui.paint(720, 480, &mut NoText);
        assert!(!has(&ui, Press::Select(0)));
        assert!(has(&ui, Press::Select(1)));
        ui.app_press(Press::Select(1));
        ui.paint(720, 480, &mut NoText);
        assert!(has(&ui, Press::Remove));
        ui.app_press(Press::Remove);
        ui.paint(720, 480, &mut NoText);
        assert!(has(&ui, Press::Confirm));
        assert!(!ui.escape());
        assert!(ui.installed.worker.is_none());
        assert!(ui.installed.confirm.is_none());
        assert!(!ui.escape());
        ui.app_press(Press::Select(0));
        ui.paint(720, 480, &mut NoText);
        assert!(!has(&ui, Press::Remove));
    }
}
