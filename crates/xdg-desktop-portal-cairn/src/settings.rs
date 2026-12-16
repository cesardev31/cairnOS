//! `org.freedesktop.impl.portal.Settings`: lo elegido en Ajustes, en vivo.

use std::collections::HashMap;
use std::path::PathBuf;

use cairn_shell::preferences::{self, Desktop};
use zbus::{Connection, OwnedVariant, Variant, interface};

use crate::OBJECT_PATH;

const APPEARANCE: &str = "org.freedesktop.appearance";
/// GTK3 y Chromium consultan aquí el tema, el cursor y las fuentes.
const GNOME: &str = "org.gnome.desktop.interface";

#[derive(Debug, Clone, Default)]
pub struct SettingsPortal {
    /// Archivo de preferencias; por omisión, el del usuario.
    pub file: Option<PathBuf>,
}

fn text(s: &str) -> Variant<'_> {
    Variant::from(s)
}

/// Todas las claves publicadas.
fn values(d: &Desktop) -> Vec<(&'static str, &'static str, Variant<'static>)> {
    let t = preferences::theme(d);
    let dark = d.dark();
    let accent: cairn_shell::paint::Color = t.accent.into();
    vec![
        (APPEARANCE, "color-scheme", Variant::from(if dark { 1u32 } else { 2 })),
        (APPEARANCE, "accent-color", Variant::from((f64::from(accent.r), f64::from(accent.g), f64::from(accent.b)))),
        (APPEARANCE, "contrast", Variant::from(0u32)),
        (APPEARANCE, "reduced-motion", Variant::from(u32::from(d.reduced_motion))),
        (GNOME, "color-scheme", text(if dark { "prefer-dark" } else { "prefer-light" })),
        (GNOME, "enable-animations", Variant::from(!d.reduced_motion)),
        (GNOME, "clock-format", text(if d.clock_24h { "24h" } else { "12h" })),
        (GNOME, "icon-theme", text("Cairn")),
        (GNOME, "cursor-theme", text("Cairn")),
        (GNOME, "cursor-size", Variant::from(24i32)),
        (GNOME, "font-name", text("Onest 11")),
    ]
}

fn matches(patterns: &[String], namespace: &str) -> bool {
    patterns.is_empty()
        || patterns
            .iter()
            .any(|p| p.is_empty() || p == namespace || p.strip_suffix('*').is_some_and(|prefix| namespace.starts_with(prefix)))
}

impl SettingsPortal {
    fn path(&self) -> Option<PathBuf> {
        self.file.clone().or_else(preferences::path)
    }

    fn current(&self) -> Desktop {
        self.path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map_or_else(Desktop::default, |t| preferences::parse(&t))
    }

    /// Emite `SettingChanged` cuando Ajustes guarda algo distinto.
    #[cfg(target_os = "linux")]
    pub fn watch(&self, connection: &Connection) -> std::io::Result<()> {
        use rustix::fs::inotify;
        let dir = self.path().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        let dir = dir.ok_or_else(|| std::io::Error::other("sin carpeta de preferencias"))?;
        std::fs::create_dir_all(&dir)?;
        let fd = inotify::init(inotify::CreateFlags::CLOEXEC)?;
        // Ajustes guarda en un temporal y lo renombra.
        inotify::add_watch(&fd, &dir, inotify::WatchFlags::MOVED_TO | inotify::WatchFlags::CLOSE_WRITE)?;
        let portal = self.clone();
        let connection = connection.clone();
        let mut before = values(&portal.current());
        std::thread::spawn(move || {
            let mut events = std::fs::File::from(fd);
            let mut buffer = [0u8; 4096];
            while std::io::Read::read(&mut events, &mut buffer).is_ok_and(|n| n > 0) {
                let now = values(&portal.current());
                for (old, new) in before.iter().zip(&now).filter(|(a, b)| a.2 != b.2) {
                    let sent = zbus::block_on(connection.emit_signal(
                        None::<()>,
                        OBJECT_PATH,
                        "org.freedesktop.impl.portal.Settings",
                        "SettingChanged",
                        &(old.0, old.1, &new.2),
                    ));
                    if let Err(e) = sent {
                        eprintln!("xdg-desktop-portal-cairn: SettingChanged: {e}");
                    }
                }
                before = now;
            }
        });
        Ok(())
    }
}

#[interface(name = "org.freedesktop.impl.portal.Settings")]
impl SettingsPortal {
    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }

    fn read_all(&self, namespaces: Vec<String>) -> HashMap<String, HashMap<String, OwnedVariant>> {
        let mut out: HashMap<String, HashMap<String, OwnedVariant>> = HashMap::new();
        for (namespace, key, value) in values(&self.current()) {
            if matches(&namespaces, namespace)
                && let Ok(v) = OwnedVariant::try_from(value)
            {
                out.entry(namespace.into()).or_default().insert(key.into(), v);
            }
        }
        out
    }

    fn read(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedVariant> {
        values(&self.current())
            .into_iter()
            .find(|(n, k, _)| *n == namespace && *k == key)
            .and_then(|(_, _, v)| OwnedVariant::try_from(v).ok())
            .ok_or_else(|| zbus::fdo::Error::Failed(format!("clave desconocida: {namespace}.{key}")))
    }
}
