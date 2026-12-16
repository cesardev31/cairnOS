//! Zonas horarias del sistema para Ajustes: lista de la base IANA
//! (`/usr/share/zoneinfo/zone.tab`) con ciudad y país en el idioma actual, desfase
//! y posición de cada una y cambio de `/etc/localtime` con `cairn-timezone`.
use crate::i18n::{self, LANGUAGES};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

pub const ZONEINFO: &str = "/usr/share/zoneinfo";

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    /// Nombre IANA: `America/Bogota`.
    pub id: String,
    pub city: String,
    pub country: String,
    /// Segundos respecto a UTC en el momento de leer la lista.
    pub offset: i32,
    /// Latitud y longitud en grados; UTC no tiene.
    pub at: Option<(f32, f32)>,
}

/// Todas las zonas, por país y ciudad, con UTC al final.
pub fn load(base: &Path, now: i64) -> Vec<Zone> {
    let table = std::fs::read_to_string(base.join("zone.tab")).unwrap_or_default();
    let mut zones: Vec<Zone> = table
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut f = l.split('\t');
            let code = f.next()?;
            let at = coordinates(f.next()?);
            let id = f.next()?;
            let offset = offset_at(&std::fs::read(base.join(id)).ok()?, now)?;
            Some(Zone { id: id.into(), city: city(id), country: place(code).into(), offset, at })
        })
        .collect();
    zones.sort_by_cached_key(|z| (sort_key(&z.country), sort_key(&z.city)));
    if base.join("UTC").is_file() {
        zones.push(Zone { id: "UTC".into(), city: "UTC".into(), country: i18n::tr("Tiempo universal coordinado").into(), offset: 0, at: None });
    }
    zones
}

/// Para ordenar y buscar sin distinguir tildes ni mayúsculas.
pub fn sort_key(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            '_' => ' ',
            c => c,
        })
        .collect()
}

/// Cada palabra buscada aparece en la ciudad, el país, el nombre IANA o el desfase.
pub fn matches(zone: &Zone, query: &str) -> bool {
    let text = sort_key(&format!("{} {} {} {}", zone.city, zone.country, zone.id, offset_label(zone.offset)));
    sort_key(query).replace('-', "−").split_whitespace().all(|w| text.contains(w) || text.contains(&w.replace('−', "-")))
}

/// «Bogotá», «Nueva York»… a partir del nombre IANA.
pub fn city(id: &str) -> String {
    let name = place(id);
    if name != id {
        return name.into();
    }
    id.rsplit('/').next().unwrap_or(id).replace('_', " ")
}

/// «UTC−5», «UTC+5:30».
pub fn offset_label(offset: i32) -> String {
    if offset == 0 {
        return "UTC".into();
    }
    let (sign, minutes) = (if offset < 0 { '−' } else { '+' }, offset.abs() / 60);
    match minutes % 60 {
        0 => format!("UTC{sign}{}", minutes / 60),
        m => format!("UTC{sign}{}:{m:02}", minutes / 60),
    }
}

/// Desfase vigente en `now` según un archivo TZif (RFC 9636) de versión 2 o posterior.
pub fn offset_at(data: &[u8], now: i64) -> Option<i32> {
    let counts = |at: usize| -> Option<[usize; 6]> {
        (data.get(at..at + 4)? == b"TZif").then_some(())?;
        let mut out = [0; 6];
        for (i, v) in out.iter_mut().enumerate() {
            let p = at + 20 + i * 4;
            *v = u32::from_be_bytes(data.get(p..p + 4)?.try_into().ok()?) as usize;
        }
        Some(out)
    };
    // Orden de la cabecera: isut, isstd, leap, time, type, char.
    let [isut, isstd, leap, time, kind, chars] = counts(0)?;
    if *data.get(4)? < b'2' {
        return None;
    }
    // El primer bloque (32 bits) solo se salta.
    let second = 44 + time * 5 + kind * 6 + chars + leap * 8 + isstd + isut;
    let [_, _, _, time, kind, _] = counts(second)?;
    let times = second + 44;
    let (indexes, kinds) = (times + time * 8, times + time * 9);
    let mut current = None;
    for i in 0..time {
        let p = times + i * 8;
        if i64::from_be_bytes(data.get(p..p + 8)?.try_into().ok()?) > now {
            break;
        }
        current = Some(*data.get(indexes + i)? as usize);
    }
    // Antes de la primera transición rige el tipo 0.
    let index = current.unwrap_or(0);
    (index < kind).then_some(())?;
    let p = kinds + index * 6;
    Some(i32::from_be_bytes(data.get(p..p + 4)?.try_into().ok()?))
}

/// Pide a `cairn-timezone` (con permisos para `/etc/localtime`) que la cambie.
pub fn set_system(id: &str) -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/cairn-timezone")
        .args(["set", id])
        .output()
        .map_err(|e| format!("no se pudo ejecutar cairn-timezone: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&out.stderr);
    Err(error.trim().trim_start_matches("cairn-timezone: ").to_string())
}

/// Nombre de un país (ISO 3166-1) o de la ciudad de una zona en el idioma
/// actual, según Unicode CLDR (`scripts/update_places.py`).
pub fn place(code: &str) -> &str {
    type Names = HashMap<&'static str, [&'static str; LANGUAGES.len()]>;
    static PLACES: OnceLock<Names> = OnceLock::new();
    let places = PLACES.get_or_init(|| {
        include_str!("../data/places.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let (code, names) = l.split_once('\t')?;
                Some((code, names.split('\t').collect::<Vec<_>>().try_into().ok()?))
            })
            .collect()
    });
    places.get(code).map_or(code, |names| names[i18n::current()])
}

/// Latitud y longitud en grados de una coordenada ISO 6709 (`+0436-07405`).
fn coordinates(text: &str) -> Option<(f32, f32)> {
    let split = text.get(1..)?.find(['+', '-'])? + 1;
    let part = |s: &str, degrees: usize| -> Option<f32> {
        let digits = s.get(1..)?;
        let field = |r: std::ops::Range<usize>| digits.get(r).and_then(|d| d.parse::<f32>().ok());
        let value = field(0..degrees)?
            + field(degrees..degrees + 2).unwrap_or(0.) / 60.
            + field(degrees + 2..degrees + 4).unwrap_or(0.) / 3600.;
        Some(if s.starts_with('-') { -value } else { value })
    };
    Some((part(&text[..split], 2)?, part(&text[split..], 3)?))
}

/// Punto de la Tierra con el Sol en el cenit (latitud y longitud en grados),
/// con las fórmulas aproximadas del «Astronomical Almanac» (error < 0,1°).
pub fn subsolar(unix: i64) -> (f32, f32) {
    let days = unix as f64 / 86_400. - 10_957.5;
    let mean_longitude = 280.460 + 0.985_647_4 * days;
    let anomaly = (357.528 + 0.985_600_3 * days).to_radians();
    let ecliptic = (mean_longitude + 1.915 * anomaly.sin() + 0.020 * (2. * anomaly).sin()).to_radians();
    let tilt = (23.439 - 0.000_000_4 * days).to_radians();
    let declination = (tilt.sin() * ecliptic.sin()).asin();
    let ascension = (tilt.cos() * ecliptic.sin()).atan2(ecliptic.cos());
    let sidereal = (280.460_618_37 + 360.985_647_366_29 * days).to_radians();
    let longitude = (ascension - sidereal).to_degrees().rem_euclid(360.);
    (declination.to_degrees() as f32, (if longitude > 180. { longitude - 360. } else { longitude }) as f32)
}

/// Seno de la altura del Sol en un lugar: positivo de día.
pub fn sun_height((lat, lon): (f32, f32), (sun_lat, sun_lon): (f32, f32)) -> f32 {
    let (a, b) = (lat.to_radians(), sun_lat.to_radians());
    a.sin() * b.sin() + a.cos() * b.cos() * (lon - sun_lon).to_radians().cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TZif v2 mínimo: primer bloque vacío y `transitions` (instante, desfase).
    fn tzif(first: i32, transitions: &[(i64, i32)]) -> Vec<u8> {
        let header = |time: u32, kind: u32| {
            let mut h = b"TZif2".to_vec();
            h.extend([0; 15]);
            for n in [0, 0, 0, time, kind, 1u32] {
                h.extend(n.to_be_bytes());
            }
            h
        };
        let kind = |offset: i32| {
            let mut k = offset.to_be_bytes().to_vec();
            k.extend([0, 0]);
            k
        };
        let mut out = header(0, 1);
        out.extend(kind(0));
        out.push(0);
        out.extend(header(transitions.len() as u32, transitions.len() as u32 + 1));
        for (at, _) in transitions {
            out.extend(at.to_be_bytes());
        }
        out.extend((1..=transitions.len() as u8).collect::<Vec<_>>());
        out.extend(kind(first));
        for (_, offset) in transitions {
            out.extend(kind(*offset));
        }
        out.push(0);
        out
    }

    #[test]
    fn desfase_vigente_en_cada_momento() {
        let data = tzif(-17776, &[(100, -18000), (200, -14400)]);
        assert_eq!(offset_at(&data, 50), Some(-17776));
        assert_eq!(offset_at(&data, 100), Some(-18000));
        assert_eq!(offset_at(&data, 1_000), Some(-14400));
        assert_eq!(offset_at(&data[..60], 0), None);
        assert_eq!(offset_at(b"otra cosa", 0), None);
    }

    #[test]
    fn lista_traducida_y_busqueda() {
        let _guard = i18n::test_lock();
        let base = std::env::temp_dir().join(format!("cairn-zonas-{}", std::process::id()));
        for (id, offset) in [("America/Bogota", -18000), ("America/New_York", -18000), ("Asia/Kolkata", 19800), ("UTC", 0)] {
            let path = base.join(id);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, tzif(offset, &[])).unwrap();
        }
        std::fs::write(
            base.join("zone.tab"),
            "# tabla\nUS\t+404251-0740023\tAmerica/New_York\tEastern\nIN\t+2232+08822\tAsia/Kolkata\nCO\t+0436-07405\tAmerica/Bogota\nXX\t+0\tFalta/Zona\n",
        )
        .unwrap();
        let zones = load(&base, 0);
        std::fs::remove_dir_all(&base).unwrap();
        let names: Vec<(&str, &str)> = zones.iter().map(|z| (z.city.as_str(), z.country.as_str())).collect();
        assert_eq!(names[..3], [("Bogotá", "Colombia"), ("Nueva York", "Estados Unidos"), ("Calcuta", "India")]);
        assert_eq!(zones[3].id, "UTC");
        let bogota = zones[0].at.unwrap();
        assert!((bogota.0 - 4.6).abs() < 0.01 && (bogota.1 + 74.083).abs() < 0.01);
        let find = |q: &str| zones.iter().filter(|z| matches(z, q)).map(|z| z.id.as_str()).collect::<Vec<_>>();
        assert_eq!(find("bogota"), ["America/Bogota"]);
        assert_eq!(find("new york"), ["America/New_York"]);
        assert_eq!(find("ESTADOS nueva"), ["America/New_York"]);
        assert_eq!(find("utc-5"), ["America/Bogota", "America/New_York"]);
        assert_eq!(find("+5:30"), ["Asia/Kolkata"]);
        assert!(find("xyz").is_empty());
    }

    #[test]
    fn posicion_del_sol() {
        // Equinoccio de marzo de 2026: 20 de marzo, 14:46 UTC.
        let (lat, lon) = subsolar(1_774_017_960);
        assert!(lat.abs() < 0.1 && (lon + 39.6).abs() < 0.6, "{lat} {lon}");
        // Solsticio de diciembre de 2026: 21 de diciembre, 20:50 UTC.
        assert!((subsolar(1_797_886_200).0 + 23.43).abs() < 0.05);
        assert!(sun_height((4.6, -74.), (0., -74.)) > 0.9);
        assert!(sun_height((4.6, 106.), (0., -74.)) < -0.9);
    }

    #[test]
    fn nombres_en_cada_idioma() {
        let _guard = i18n::test_lock();
        i18n::set("de");
        let names = (place("CO").to_string(), city("America/New_York"), city("America/Argentina/Buenos_Aires"));
        i18n::set("es");
        assert_eq!(names, ("Kolumbien".into(), "New York".into(), "Buenos Aires".into()));
        assert_eq!(city("America/New_York"), "Nueva York");
    }

    #[test]
    fn etiquetas_del_desfase() {
        assert_eq!(offset_label(-18000), "UTC−5");
        assert_eq!(offset_label(20700), "UTC+5:45");
        assert_eq!(offset_label(-12600), "UTC−3:30");
        assert_eq!(offset_label(0), "UTC");
    }
}
