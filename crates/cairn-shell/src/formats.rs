//! Formatos regionales: los que de verdad aplica glibc a las aplicaciones
//! (`LC_TIME`, `LC_NUMERIC`, `LC_MONETARY`), leídos del locale instalado.
use std::ffi::{CStr, CString, c_char, c_int, c_void};

/// Regiones que incluye el sistema (`scripts/build_base.py` las compila).
pub const REGIONS: [&str; 56] = [
    "es_AR", "es_BO", "es_CL", "es_CO", "es_CR", "es_CU", "es_DO", "es_EC", "es_ES", "es_GT", "es_HN", "es_MX", "es_NI",
    "es_PA", "es_PE", "es_PR", "es_PY", "es_SV", "es_US", "es_UY", "es_VE", "en_AG", "en_AU", "en_BW", "en_CA", "en_DK",
    "en_GB", "en_HK", "en_IE", "en_IL", "en_IN", "en_NG", "en_NZ", "en_PH", "en_SC", "en_SG", "en_US", "en_ZA", "en_ZM",
    "en_ZW", "pt_BR", "pt_PT", "fr_BE", "fr_CA", "fr_CH", "fr_FR", "fr_LU", "de_AT", "de_BE", "de_CH", "de_DE", "de_IT",
    "de_LI", "de_LU", "it_CH", "it_IT",
];

/// País de la región y, si hay varias del mismo país, también el idioma.
pub fn name(region: &str) -> String {
    let (lang, code) = region.split_once('_').unwrap_or((region, ""));
    let country = crate::timezones::place(code);
    if REGIONS.iter().filter(|r| r.ends_with(code)).count() < 2 {
        return country.into();
    }
    let language = crate::i18n::LANGUAGES.iter().find(|l| l.id == lang).map_or(lang, |l| l.name);
    format!("{country} · {}", language.split(" (").next().unwrap_or(language))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    pub date: String,
    pub number: String,
    pub money: String,
    /// 0 = domingo.
    pub week_start: u32,
}

unsafe extern "C" {
    fn newlocale(mask: c_int, name: *const c_char, base: *mut c_void) -> *mut c_void;
    fn freelocale(locale: *mut c_void);
    fn nl_langinfo_l(item: c_int, locale: *mut c_void) -> *const c_char;
}

// `<langinfo.h>` de glibc.
const LC_ALL_MASK: c_int = 8127;
const RADIXCHAR: c_int = 0x10000;
const THOUSEP: c_int = 0x10001;
const D_FMT: c_int = 131113;
const CRNCYSTR: c_int = 262159;
const FIRST_WEEKDAY: c_int = 131176;
const WEEK_1STDAY: c_int = 131174;

/// Ejemplos de la región para `date` (año, mes, día), o `None` si el locale no está instalado.
pub fn sample(region: &str, (year, month, day): (i32, u32, u32)) -> Option<Sample> {
    let name = CString::new(format!("{region}.UTF-8")).ok()?;
    let locale = unsafe { newlocale(LC_ALL_MASK, name.as_ptr(), std::ptr::null_mut()) };
    if locale.is_null() {
        return None;
    }
    let pointer = |item| unsafe { nl_langinfo_l(item, locale) };
    let get = |item| unsafe { CStr::from_ptr(pointer(item)) }.to_string_lossy().into_owned();
    let (radix, thousands, currency) = (get(RADIXCHAR), get(THOUSEP), get(CRNCYSTR));
    let format = get(D_FMT);
    // Día de referencia (19971130 es domingo, 19971201 es lunes) más el primer día, desde 1.
    let first = unsafe { *pointer(FIRST_WEEKDAY) } as u32;
    let monday = pointer(WEEK_1STDAY) as usize as u32 == 19_971_201;
    unsafe { freelocale(locale) };

    let group = |whole: &str| match whole.len() {
        n if n > 3 => format!("{}{thousands}{}", &whole[..n - 3], &whole[n - 3..]),
        _ => whole.to_string(),
    };
    let amount = group("1250");
    // El primer carácter dice si el símbolo va delante (`-`) o detrás (`+`).
    let symbol = currency.get(1..).unwrap_or("").trim().to_string();
    let money = if currency.starts_with('+') { format!("{amount} {symbol}") } else { format!("{symbol} {amount}") };
    Some(Sample {
        date: date(&format, year, month, day),
        number: format!("{}{radix}56", group("1234")),
        money,
        week_start: (first.max(1) - 1 + monday as u32) % 7,
    })
}

/// Los campos de `strftime` que usan los formatos de fecha corta.
fn date(format: &str, year: i32, month: u32, day: u32) -> String {
    let mut out = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut field = chars.next();
        let plain = field == Some('-');
        while matches!(field, Some('-' | 'E' | 'O')) {
            field = chars.next();
        }
        let two = |n: u32| if plain { n.to_string() } else { format!("{n:02}") };
        match field {
            Some('d') => out.push_str(&two(day)),
            Some('e') => out.push_str(&day.to_string()),
            Some('m') => out.push_str(&two(month)),
            Some('Y') => out.push_str(&year.to_string()),
            Some('y') => out.push_str(&format!("{:02}", year.rem_euclid(100))),
            Some('F') => out.push_str(&format!("{year}-{month:02}-{day:02}")),
            Some('T') | None => {}
            Some('D') => out.push_str(&format!("{month:02}/{day:02}/{:02}", year.rem_euclid(100))),
            Some('b') => out.push_str(crate::clock::short_month(month)),
            Some(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fecha_corta_segun_el_formato() {
        let d = |f| date(f, 2026, 2, 5);
        assert_eq!(d("%d/%m/%y"), "05/02/26");
        assert_eq!(d("%m/%d/%Y"), "02/05/2026");
        assert_eq!(d("%-d.%-m.%Y"), "5.2.2026");
        assert_eq!(d("%Y-%m-%d"), "2026-02-05");
    }

    #[test]
    fn regiones_con_nombre() {
        let _guard = crate::i18n::test_lock();
        assert_eq!(name("es_CO"), "Colombia");
        assert_eq!(name("fr_CA"), "Canadá · Français");
        assert_eq!(name("en_CA"), "Canadá · English");
        for r in REGIONS {
            assert_ne!(name(r), r[3..], "{r}");
        }
        assert!(sample("xx_XX", (2026, 1, 1)).is_none());
    }
}
