//! Interfaz `org.freedesktop.impl.portal.Settings` respaldada por `cairn-theme`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cairn_theme::colors::{Accent, DEFAULT_TRANSPARENCY_PCT, ThemeMode};
use cairn_theme::surfaces::RADII;
use cairn_theme::typography::TYPOGRAPHY;
use zbus::{OwnedVariant, Variant, interface};

#[derive(Debug, Clone)]
pub struct AppearanceState {
    pub mode: ThemeMode,
    pub accent: Accent,
    pub transparency_pct: u8,
    pub high_contrast: bool,
    pub reduced_motion: bool,
}

impl Default for AppearanceState {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            accent: Accent::Indigo,
            transparency_pct: DEFAULT_TRANSPARENCY_PCT,
            high_contrast: false,
            reduced_motion: false,
        }
    }
}

impl AppearanceState {
    /// Código estándar `org.freedesktop.appearance.color-scheme`:
    /// `0` = sin preferencia, `1` = preferir oscuro, `2` = preferir claro.
    pub fn color_scheme_code(&self) -> u32 {
        match self.mode {
            ThemeMode::Auto => 0,
            ThemeMode::Dark => 1,
            ThemeMode::Light => 2,
        }
    }

    /// Color de acento normalizado `(r, g, b)` en `[0.0, 1.0]` según la especificación del portal.
    pub fn accent_color_tuple(&self) -> (f64, f64, f64) {
        let rgb = self.accent.rgb();
        (
            rgb.r as f64 / 255.0,
            rgb.g as f64 / 255.0,
            rgb.b as f64 / 255.0,
        )
    }
}

pub struct SettingsPortal {
    pub state: Arc<Mutex<AppearanceState>>,
}

impl SettingsPortal {
    pub fn new(state: Arc<Mutex<AppearanceState>>) -> Self {
        Self { state }
    }

    fn build_appearance_map(st: &AppearanceState) -> HashMap<String, OwnedVariant> {
        let mut map = HashMap::new();
        map.insert(
            String::from("color-scheme"),
            OwnedVariant::from(st.color_scheme_code()),
        );
        let (r, g, b) = st.accent_color_tuple();
        map.insert(
            String::from("accent-color"),
            OwnedVariant::try_from(Variant::from((r, g, b))).unwrap(),
        );
        map.insert(
            String::from("contrast"),
            OwnedVariant::from(if st.high_contrast { 1u32 } else { 0u32 }),
        );
        map.insert(
            String::from("reduced-motion"),
            OwnedVariant::from(if st.reduced_motion { 1u32 } else { 0u32 }),
        );
        map
    }

    fn build_cairn_map(st: &AppearanceState) -> HashMap<String, OwnedVariant> {
        let mut map = HashMap::new();
        map.insert(
            String::from("accent-id"),
            OwnedVariant::try_from(Variant::from(st.accent.id())).unwrap(),
        );
        map.insert(
            String::from("transparency-pct"),
            OwnedVariant::from(st.transparency_pct),
        );
        map.insert(
            String::from("window-radius-px"),
            OwnedVariant::from(RADII.window_px as f64),
        );
        map.insert(
            String::from("font-display"),
            OwnedVariant::try_from(Variant::from(TYPOGRAPHY.display_family)).unwrap(),
        );
        map.insert(
            String::from("font-body"),
            OwnedVariant::try_from(Variant::from(TYPOGRAPHY.body_family)).unwrap(),
        );
        map
    }
}

fn namespace_matches(patterns: &[String], namespace: &str) -> bool {
    if patterns.is_empty() {
        return true;
    }
    patterns.iter().any(|p| {
        p.is_empty()
            || p == "*"
            || p == namespace
            || p.strip_suffix('*')
                .is_some_and(|prefix| namespace.starts_with(prefix))
    })
}

#[interface(name = "org.freedesktop.impl.portal.Settings")]
impl SettingsPortal {
    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }

    fn read_all(
        &self,
        namespaces: Vec<String>,
    ) -> HashMap<String, HashMap<String, OwnedVariant>> {
        let st = self.state.lock().unwrap();
        let mut out = HashMap::new();
        if namespace_matches(&namespaces, "org.freedesktop.appearance") {
            out.insert(
                String::from("org.freedesktop.appearance"),
                Self::build_appearance_map(&st),
            );
        }
        if namespace_matches(&namespaces, "org.cairn.theme") {
            out.insert(String::from("org.cairn.theme"), Self::build_cairn_map(&st));
        }
        out
    }

    fn read_one(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedVariant> {
        let st = self.state.lock().unwrap();
        let map = match namespace {
            "org.freedesktop.appearance" => Self::build_appearance_map(&st),
            "org.cairn.theme" => Self::build_cairn_map(&st),
            _ => {
                return Err(zbus::fdo::Error::Failed(format!(
                    "espacio de nombres desconocido: {namespace}"
                )));
            }
        };
        map.get(key)
            .and_then(|v| v.try_clone().ok())
            .ok_or_else(|| zbus::fdo::Error::Failed(format!("clave desconocida: {namespace}.{key}")))
    }

    fn read(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedVariant> {
        self.read_one(namespace, key)
    }
}
