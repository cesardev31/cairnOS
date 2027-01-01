//! Idioma del escritorio. El texto en español es la clave; las traducciones
//! están en `data/messages.tsv`. El idioma sale de `desktop.conf` y cambia en
//! caliente: cada programa lo toma al releer las preferencias.
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Language {
    pub id: &'static str,
    /// Nombre en su propio idioma: se reconoce aunque el sistema esté en otro.
    pub name: &'static str,
    /// Locale cuando la región elegida es de otro idioma.
    pub locale: &'static str,
}

pub const LANGUAGES: [Language; 6] = [
    Language { id: "es", name: "Español", locale: "es_CO" },
    Language { id: "en", name: "English", locale: "en_US" },
    Language { id: "pt", name: "Português (Brasil)", locale: "pt_BR" },
    Language { id: "fr", name: "Français", locale: "fr_FR" },
    Language { id: "de", name: "Deutsch", locale: "de_DE" },
    Language { id: "it", name: "Italiano", locale: "it_IT" },
];

#[cfg(not(test))]
static CURRENT: AtomicUsize = AtomicUsize::new(0);
// Las pruebas corren a la vez: el idioma que pone una no debe verlo otra.
#[cfg(test)]
thread_local!(static CURRENT: AtomicUsize = const { AtomicUsize::new(0) });

fn with_current<T>(f: impl FnOnce(&AtomicUsize) -> T) -> T {
    #[cfg(not(test))]
    return f(&CURRENT);
    #[cfg(test)]
    CURRENT.with(f)
}

/// Índice del idioma actual en [`LANGUAGES`].
pub fn current() -> usize {
    with_current(|c| c.load(Ordering::Relaxed))
}

pub fn language() -> &'static Language {
    &LANGUAGES[current()]
}

/// Cambia el idioma de este programa; los desconocidos se ignoran.
pub fn set(id: &str) {
    if let Some(i) = index(id) {
        with_current(|c| c.store(i, Ordering::Relaxed));
    }
}

pub fn index(id: &str) -> Option<usize> {
    LANGUAGES.iter().position(|l| l.id == id)
}

type Row = [&'static str; LANGUAGES.len()];

fn messages() -> &'static HashMap<&'static str, Row> {
    static MAP: OnceLock<HashMap<&'static str, Row>> = OnceLock::new();
    MAP.get_or_init(|| {
        include_str!("../data/messages.tsv")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .filter_map(|l| {
                let row: Row = l.split('\t').collect::<Vec<_>>().try_into().ok()?;
                Some((row[0], row))
            })
            .collect()
    })
}

#[cfg(test)]
pub fn keys() -> std::collections::HashSet<&'static str> {
    messages().keys().copied().collect()
}

/// Traduce `text`. Sin traducción se queda en español.
pub fn tr(text: &str) -> &str {
    match current() {
        0 => text,
        i => messages().get(text).map_or(text, |row| row[i]),
    }
}

/// Traduce una plantilla y rellena cada `{}` en orden.
pub fn trf(template: &str, values: &[&dyn Display]) -> String {
    let mut parts = tr(template).split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (i, part) in parts.enumerate() {
        if let Some(v) = values.get(i) {
            out.push_str(&v.to_string());
        }
        out.push_str(part);
    }
    out
}

/// Locale de glibc para el idioma `lang`, con el país de `region` si coincide.
pub fn locale(lang: &str, region: &str) -> String {
    let language = &LANGUAGES[index(lang).unwrap_or(0)];
    if region.split('_').next() == Some(language.id) { region.into() } else { language.locale.into() }
}

/// Entorno de idioma y formatos de las aplicaciones que se abren ahora.
pub fn environment(lang: &str, region: &str) -> Vec<(&'static str, String)> {
    let formats = format!("{region}.UTF-8");
    let mut env = vec![("LANG", format!("{}.UTF-8", locale(lang, region)))];
    for key in ["LC_TIME", "LC_NUMERIC", "LC_MONETARY", "LC_MEASUREMENT", "LC_PAPER", "LC_ADDRESS", "LC_TELEPHONE"] {
        env.push((key, formats.clone()));
    }
    env
}

/// Para las pruebas que cambian otros ajustes globales además del idioma.
#[cfg(test)]
pub fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Todo texto marcado con `tr`/`trf` en el código tiene sus traducciones.
    #[test]
    fn catalogo_completo() {
        let map = messages();
        assert!(map.len() > 250);
        for (key, row) in map {
            for text in row {
                assert!(!text.is_empty(), "{key}");
                assert_eq!(text.matches("{}").count(), key.matches("{}").count(), "{key}");
            }
        }
        let mut missing = Vec::new();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = [src.clone(), src.join("bin"), src.join("settings"), src.join("explorer"), src.join("games"), src.join("console")]
            .into_iter()
            .flat_map(|d| std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).collect::<Vec<_>>())
            .filter(|p| p.extension().is_some_and(|e| e == "rs") && !p.ends_with("i18n.rs"));
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for call in ["tr(\"", "trf(\"", "item(\"", "check(\""] {
                for (at, _) in text.match_indices(call) {
                    if text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let key = text[at + call.len()..].split('"').next().unwrap();
                    if !map.contains_key(key) {
                        missing.push(format!("{}: {key}", file.display()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    /// Las tablas constantes se traducen al usarlas: aquí se comprueban.
    #[test]
    fn tablas_traducidas() {
        use crate::preferences as p;
        let map = messages();
        let keys = p::Mode::ALL.iter().map(|m| m.2)
            .chain(p::WALLPAPERS.iter().map(|w| w.1))
            .chain(p::ACCENT_LABELS.iter().map(|w| w.1))
            .chain(p::DOCKS.iter().map(|d| d.1))
            .chain(p::LAUNCHERS.iter().flat_map(|l| [l.1, l.2]))
            .chain(p::LAUNCHER_ICONS.iter().map(|l| l.1))
            .chain(p::SPEEDS.iter().map(|s| s.1));
        for key in keys {
            assert!(map.contains_key(key), "{key}");
        }
        #[cfg(feature = "wayland-layer-shell")]
        for (group, sections) in crate::settings::GROUPS {
            assert!(map.contains_key(group));
            for s in sections {
                assert!(map.contains_key(s.label) && map.contains_key(s.desc), "{}", s.label);
            }
        }
    }

    #[test]
    fn plantillas_y_entorno() {
        let _guard = test_lock();
        set("en");
        assert_eq!(trf("{} de {} paquetes · {} en total", &[&3, &9, &"1 GB"]), "3 of 9 packages · 1 GB in total");
        assert_eq!(tr("texto sin traducir"), "texto sin traducir");
        set("xx");
        assert_eq!(language().id, "en");
        set("es");
        assert_eq!(tr("Ajustes"), "Ajustes");
        let env = environment("en", "es_CO");
        assert_eq!(env[0], ("LANG", "en_US.UTF-8".into()));
        assert!(env.contains(&("LC_TIME", "es_CO.UTF-8".into())));
        assert_eq!(environment("es", "es_MX")[0].1, "es_MX.UTF-8");
    }
}
