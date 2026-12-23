//! Lo que la sesión toma de las preferencias guardadas por Ajustes
//! (`~/.config/cairn/desktop.conf`) y de `/etc/cairn/keyboard`.

pub const LANGUAGES: &[&str] = &["es", "en", "pt", "fr", "de", "it"];
/// Teclados que la pantalla de inicio acepta de `/etc/cairn/keyboard`.
pub const GREETER_KEYBOARDS: &[&str] = &["latam", "es", "us", "us-intl", "br", "fr", "de", "it"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefs {
    pub language: String,
    pub region: String,
    pub keyboard: String,
}

impl Default for Prefs {
    /// Sin preferencias: español de Colombia con teclado latinoamericano.
    fn default() -> Self {
        Self { language: "es".into(), region: "es_CO".into(), keyboard: "latam".into() }
    }
}

/// `xx_YY`: dos minúsculas, guion bajo y dos mayúsculas.
fn is_region(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 5 && b[..2].iter().all(u8::is_ascii_lowercase) && b[2] == b'_' && b[3..].iter().all(u8::is_ascii_uppercase)
}

/// Una o varias distribuciones de XKB separadas por comas.
fn is_keyboard(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b',' | b'-'))
}

impl Prefs {
    /// Lee `clave=valor`; lo desconocido o inválido se ignora y queda lo de siempre.
    pub fn parse(text: &str) -> Self {
        let mut prefs = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            match key {
                "language" if LANGUAGES.contains(&value) => prefs.language = value.into(),
                "region" if is_region(value) => prefs.region = value.into(),
                "keyboard" if is_keyboard(value) => prefs.keyboard = value.into(),
                _ => {}
            }
        }
        prefs
    }

    /// Locale de los textos: el de la región si es del mismo idioma; si no, el
    /// habitual del idioma. Mismo criterio que `i18n::environment` en el escritorio.
    pub fn locale(&self) -> String {
        if self.region.strip_prefix(&self.language).is_some_and(|rest| rest.starts_with('_')) {
            return self.region.clone();
        }
        match self.language.as_str() {
            "en" => "en_US",
            "pt" => "pt_BR",
            "fr" => "fr_FR",
            "de" => "de_DE",
            "it" => "it_IT",
            _ => "es_CO",
        }
        .into()
    }
}

/// Teclado de la pantalla de inicio: el que se eligió al instalar, si es conocido.
pub fn greeter_keyboard(text: Option<&str>) -> &'static str {
    let value = text.and_then(|t| t.lines().next()).map(str::trim).unwrap_or_default();
    GREETER_KEYBOARDS.iter().find(|k| **k == value).copied().unwrap_or("es")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_saved_preferences_and_ignores_the_rest() {
        let p = Prefs::parse("language=en\nregion=en_GB\nkeyboard=us,latam\nmode=dark\n");
        assert_eq!(p, Prefs { language: "en".into(), region: "en_GB".into(), keyboard: "us,latam".into() });
        let bad = Prefs::parse("language=xx\nregion=colombia\nkeyboard=us;rm\nkeyboard=\n");
        assert_eq!(bad, Prefs::default());
    }

    #[test]
    fn locale_follows_region_only_when_it_is_of_the_same_language() {
        let p = |l: &str, r: &str| Prefs { language: l.into(), region: r.into(), keyboard: "us".into() };
        assert_eq!(p("es", "es_MX").locale(), "es_MX");
        assert_eq!(p("en", "es_CO").locale(), "en_US");
        assert_eq!(p("pt", "pt_PT").locale(), "pt_PT");
        assert_eq!(p("de", "en_US").locale(), "de_DE");
        assert_eq!(Prefs::default().locale(), "es_CO");
    }

    #[test]
    fn greeter_keyboard_is_one_of_the_known_ones() {
        assert_eq!(greeter_keyboard(Some("latam\n")), "latam");
        assert_eq!(greeter_keyboard(Some("dvorak")), "es");
        assert_eq!(greeter_keyboard(None), "es");
    }
}
