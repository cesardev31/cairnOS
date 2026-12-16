//! Distribuciones de teclado del sistema (xkeyboard-config) con su nombre
//! traducido por el propio proyecto (`xkeyboard-config.mo`).
//!
//! Un teclado se guarda como `distribución` o `distribución-variante`
//! (`us-intl`); varios, separados por comas, en orden de uso.
use std::collections::HashMap;
use std::path::Path;

pub const RULES: &str = "/usr/share/X11/xkb/rules/evdev.lst";
pub const LOCALES: &str = "/usr/share/locale";
/// XKB admite cuatro grupos a la vez.
pub const MAX: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyboard {
    pub id: String,
    pub name: String,
}

/// Nombre válido para `desktop.conf` y para XKB.
pub fn valid(list: &str) -> bool {
    let ids: Vec<&str> = list.split(',').collect();
    ids.len() <= MAX
        && ids.iter().all(|id| {
            !id.is_empty()
                && id.len() <= 48
                && id.starts_with(|c: char| c.is_ascii_alphabetic())
                && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        })
}

/// `layout` y `variant` de XKB para la lista: `("latam,us", ",intl")`.
pub fn xkb(list: &str) -> (String, String) {
    let pairs: Vec<(&str, &str)> = list.split(',').map(|id| id.split_once('-').unwrap_or((id, ""))).collect();
    let join = |f: fn(&(&str, &str)) -> String| pairs.iter().map(f).collect::<Vec<_>>().join(",");
    (join(|p| p.0.into()), join(|p| p.1.into()))
}

/// Archivo de la sesión con la posición del teclado activo.
pub fn active_path() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-keyboard"))
}

/// Nombre de un teclado en el idioma actual.
pub fn name(id: &str) -> String {
    load(Path::new(RULES), Path::new(LOCALES), crate::i18n::language().id)
        .into_iter()
        .find(|k| k.id == id)
        .map_or_else(|| id.to_string(), |k| k.name)
}

/// Todas las distribuciones y variantes, por nombre.
pub fn load(rules: &Path, locales: &Path, lang: &str) -> Vec<Keyboard> {
    let Ok(text) = std::fs::read_to_string(rules) else { return Vec::new() };
    let names = ["pt_BR", lang]
        .iter()
        .filter(|l| l.starts_with(lang))
        .find_map(|l| std::fs::read(locales.join(l).join("LC_MESSAGES/xkeyboard-config.mo")).ok())
        .map(|mo| catalog(&mo))
        .unwrap_or_default();
    let translate = |name: &str| names.get(name).cloned().unwrap_or_else(|| name.to_string());
    let mut section = "";
    let mut out: Vec<Keyboard> = text
        .lines()
        .filter_map(|line| {
            if let Some(name) = line.strip_prefix("! ") {
                section = match name.trim() {
                    "layout" => "layout",
                    "variant" => "variant",
                    _ => "",
                };
                return None;
            }
            let (id, rest) = line.trim().split_once(char::is_whitespace)?;
            let rest = rest.trim();
            match section {
                "layout" if id != "custom" => Some(Keyboard { id: id.into(), name: translate(rest) }),
                "variant" => {
                    let (layout, name) = rest.split_once(": ")?;
                    Some(Keyboard { id: format!("{layout}-{id}"), name: translate(name) })
                }
                _ => None,
            }
        })
        .collect();
    out.sort_by_cached_key(|k| crate::timezones::sort_key(&k.name));
    out
}

/// Mensajes de un archivo `.mo` de gettext (little endian, como los instala x86-64).
fn catalog(mo: &[u8]) -> HashMap<String, String> {
    let u32_at = |p: usize| Some(u32::from_le_bytes(mo.get(p..p + 4)?.try_into().ok()?) as usize);
    let read = || -> Option<HashMap<String, String>> {
        (u32_at(0)? == 0x9504_12de).then_some(())?;
        let (count, from, to) = (u32_at(8)?, u32_at(12)?, u32_at(16)?);
        let text = |table: usize, i: usize| -> Option<String> {
            let (len, at) = (u32_at(table + i * 8)?, u32_at(table + i * 8 + 4)?);
            Some(String::from_utf8_lossy(mo.get(at..at + len)?).into_owned())
        };
        (0..count).map(|i| Some((text(from, i)?, text(to, i)?))).collect()
    };
    read().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listas_y_variantes() {
        assert!(valid("latam") && valid("us-intl,latam,de-neo_qwerty"));
        for bad in ["", "a,", "a b", "$(x)", "a;b", "../x", "a,b,c,d,e"] {
            assert!(!valid(bad), "{bad}");
        }
        assert_eq!(xkb("latam,us-intl"), ("latam,us".into(), ",intl".into()));
        assert_eq!(xkb("us-dvorak-alt-intl"), ("us".into(), "dvorak-alt-intl".into()));
    }

    #[test]
    fn nombres_traducidos() {
        let dir = std::env::temp_dir().join(format!("cairn-teclados-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("fr/LC_MESSAGES")).unwrap();
        std::fs::write(dir.join("evdev.lst"), "! model\n  pc105 Generic\n\n! layout\n  us              English (US)\n  custom  A user-defined custom Layout\n\n! variant\n  intl            us: English (US, intl.)\n\n! option\n  grp x\n").unwrap();
        // .mo con un mensaje.
        let (key, value) = ("English (US)", "Anglais (É.-U.)");
        let mut mo = Vec::new();
        for n in [0x9504_12deu32, 0, 1, 28, 36, 0, 0, key.len() as u32, 44, value.len() as u32, 44 + key.len() as u32 + 1] {
            mo.extend(n.to_le_bytes());
        }
        mo.extend([key.as_bytes(), b"\0", value.as_bytes(), b"\0"].concat());
        std::fs::write(dir.join("fr/LC_MESSAGES/xkeyboard-config.mo"), mo).unwrap();
        let list = load(&dir.join("evdev.lst"), &dir, "fr");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(list, [
            Keyboard { id: "us".into(), name: "Anglais (É.-U.)".into() },
            Keyboard { id: "us-intl".into(), name: "English (US, intl.)".into() },
        ]);
        assert!(catalog(b"basura").is_empty());
    }
}
