//! Zonas horarias del sistema para Ajustes: lista de la base IANA
//! (`/usr/share/zoneinfo/zone.tab`) con ciudad y país en español, desfase
//! actual de cada una y cambio de `/etc/localtime` con `cairn-timezone`.
use std::path::Path;

pub const ZONEINFO: &str = "/usr/share/zoneinfo";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// Nombre IANA: `America/Bogota`.
    pub id: String,
    pub city: String,
    pub country: String,
    /// Segundos respecto a UTC en el momento de leer la lista.
    pub offset: i32,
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
            let id = f.nth(1)?;
            let offset = offset_at(&std::fs::read(base.join(id)).ok()?, now)?;
            Some(Zone { id: id.into(), city: city(id), country: country(code).into(), offset })
        })
        .collect();
    zones.sort_by_cached_key(|z| (sort_key(&z.country), sort_key(&z.city)));
    if base.join("UTC").is_file() {
        zones.push(Zone { id: "UTC".into(), city: "UTC".into(), country: "Tiempo universal coordinado".into(), offset: 0 });
    }
    zones
}

/// Para ordenar y buscar sin distinguir tildes ni mayúsculas.
pub fn sort_key(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'ã' | 'å' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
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
    if let Some((_, name)) = CITIES.iter().find(|(z, _)| *z == id) {
        return (*name).into();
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

/// Ciudades cuyo nombre en español difiere del de la base.
const CITIES: &[(&str, &str)] = &[
    ("Africa/Addis_Ababa", "Adís Abeba"), ("Africa/Algiers", "Argel"), ("Africa/Cairo", "El Cairo"),
    ("Africa/Dar_es_Salaam", "Dar es-Salam"), ("Africa/Djibouti", "Yibuti"), ("Africa/El_Aaiun", "El Aaiún"),
    ("Africa/Johannesburg", "Johannesburgo"), ("Africa/Khartoum", "Jartum"), ("Africa/Lome", "Lomé"),
    ("Africa/Mogadishu", "Mogadiscio"), ("Africa/Ndjamena", "Yamena"), ("Africa/Sao_Tome", "Santo Tomé"),
    ("Africa/Tripoli", "Trípoli"), ("Africa/Tunis", "Túnez"), ("America/Araguaina", "Araguaína"),
    ("America/Argentina/Cordoba", "Córdoba"), ("America/Argentina/Rio_Gallegos", "Río Gallegos"),
    ("America/Argentina/Tucuman", "Tucumán"), ("America/Asuncion", "Asunción"), ("America/Bahia", "Bahía"),
    ("America/Bahia_Banderas", "Bahía de Banderas"), ("America/Belem", "Belém"), ("America/Belize", "Belice"),
    ("America/Bogota", "Bogotá"), ("America/Cancun", "Cancún"), ("America/Cayenne", "Cayena"),
    ("America/Cayman", "Islas Caimán"), ("America/Ciudad_Juarez", "Ciudad Juárez"), ("America/Cuiaba", "Cuiabá"),
    ("America/Curacao", "Curazao"), ("America/Eirunepe", "Eirunepé"), ("America/Grenada", "Granada"),
    ("America/Guadeloupe", "Guadalupe"), ("America/Havana", "La Habana"), ("America/Indiana/Indianapolis", "Indianápolis"),
    ("America/Los_Angeles", "Los Ángeles"), ("America/Maceio", "Maceió"), ("America/Martinique", "Martinica"),
    ("America/Mazatlan", "Mazatlán"), ("America/Merida", "Mérida"), ("America/Mexico_City", "Ciudad de México"),
    ("America/New_York", "Nueva York"), ("America/Panama", "Panamá"), ("America/Port-au-Prince", "Puerto Príncipe"),
    ("America/Port_of_Spain", "Puerto España"), ("America/Puerto_Rico", "San Juan"), ("America/Santarem", "Santarém"),
    ("America/Sao_Paulo", "São Paulo"), ("America/St_Johns", "San Juan de Terranova"), ("America/St_Lucia", "Santa Lucía"),
    ("America/St_Thomas", "Santo Tomás"), ("America/St_Vincent", "San Vicente"), ("Asia/Aden", "Adén"),
    ("Asia/Amman", "Amán"), ("Asia/Ashgabat", "Asjabad"), ("Asia/Baghdad", "Bagdad"), ("Asia/Bahrain", "Baréin"),
    ("Asia/Baku", "Bakú"), ("Asia/Beirut", "Beirut"), ("Asia/Brunei", "Brunéi"), ("Asia/Damascus", "Damasco"),
    ("Asia/Dhaka", "Daca"), ("Asia/Dubai", "Dubái"), ("Asia/Dushanbe", "Dusambé"), ("Asia/Ho_Chi_Minh", "Ciudad Ho Chi Minh"),
    ("Asia/Jakarta", "Yakarta"), ("Asia/Jerusalem", "Jerusalén"), ("Asia/Kathmandu", "Katmandú"), ("Asia/Kolkata", "Calcuta"),
    ("Asia/Krasnoyarsk", "Krasnoyarsk"), ("Asia/Macau", "Macao"), ("Asia/Muscat", "Mascate"), ("Asia/Phnom_Penh", "Nom Pen"),
    ("Asia/Pyongyang", "Pionyang"), ("Asia/Qatar", "Catar"), ("Asia/Riyadh", "Riad"), ("Asia/Samarkand", "Samarcanda"),
    ("Asia/Seoul", "Seúl"), ("Asia/Shanghai", "Shanghái"), ("Asia/Singapore", "Singapur"), ("Asia/Taipei", "Taipéi"),
    ("Asia/Tashkent", "Taskent"), ("Asia/Tbilisi", "Tiflis"), ("Asia/Tehran", "Teherán"), ("Asia/Thimphu", "Timbu"),
    ("Asia/Tokyo", "Tokio"), ("Asia/Ulaanbaatar", "Ulán Bator"), ("Asia/Yangon", "Rangún"), ("Asia/Yekaterinburg", "Ekaterimburgo"),
    ("Asia/Yerevan", "Ereván"), ("Atlantic/Azores", "Azores"), ("Atlantic/Bermuda", "Bermudas"), ("Atlantic/Canary", "Canarias"),
    ("Atlantic/Cape_Verde", "Cabo Verde"), ("Atlantic/Faroe", "Islas Feroe"), ("Atlantic/Reykjavik", "Reikiavik"),
    ("Atlantic/St_Helena", "Santa Elena"), ("Atlantic/South_Georgia", "Georgia del Sur"), ("Europe/Amsterdam", "Ámsterdam"),
    ("Europe/Athens", "Atenas"), ("Europe/Belgrade", "Belgrado"), ("Europe/Berlin", "Berlín"), ("Europe/Brussels", "Bruselas"),
    ("Europe/Bucharest", "Bucarest"), ("Europe/Chisinau", "Chisináu"), ("Europe/Copenhagen", "Copenhague"), ("Europe/Dublin", "Dublín"),
    ("Europe/Isle_of_Man", "Isla de Man"), ("Europe/Istanbul", "Estambul"), ("Europe/Kaliningrad", "Kaliningrado"),
    ("Europe/Kyiv", "Kiev"), ("Europe/Lisbon", "Lisboa"), ("Europe/Ljubljana", "Liubliana"), ("Europe/London", "Londres"),
    ("Europe/Luxembourg", "Luxemburgo"), ("Europe/Monaco", "Mónaco"), ("Europe/Moscow", "Moscú"), ("Europe/Paris", "París"),
    ("Europe/Prague", "Praga"), ("Europe/Rome", "Roma"), ("Europe/Sofia", "Sofía"), ("Europe/Stockholm", "Estocolmo"),
    ("Europe/Tallinn", "Tallin"), ("Europe/Tirane", "Tirana"), ("Europe/Vatican", "Ciudad del Vaticano"), ("Europe/Vienna", "Viena"),
    ("Europe/Vilnius", "Vilna"), ("Europe/Volgograd", "Volgogrado"), ("Europe/Warsaw", "Varsovia"), ("Europe/Zurich", "Zúrich"),
    ("Indian/Christmas", "Isla de Navidad"), ("Indian/Comoro", "Comoras"), ("Indian/Maldives", "Maldivas"),
    ("Indian/Mauritius", "Mauricio"), ("Indian/Reunion", "Reunión"), ("Pacific/Easter", "Isla de Pascua"),
    ("Pacific/Fiji", "Fiyi"), ("Pacific/Galapagos", "Galápagos"), ("Pacific/Honolulu", "Honolulú"),
    ("Pacific/Marquesas", "Islas Marquesas"), ("Pacific/Noumea", "Numea"), ("Pacific/Palau", "Palaos"), ("Pacific/Tahiti", "Tahití"),
];

/// Nombre en español de un país o territorio (ISO 3166-1).
fn country(code: &str) -> &str {
    COUNTRIES.iter().find(|(c, _)| *c == code).map_or(code, |(_, name)| name)
}

const COUNTRIES: &[(&str, &str)] = &[
    ("AD", "Andorra"), ("AE", "Emiratos Árabes Unidos"), ("AF", "Afganistán"), ("AG", "Antigua y Barbuda"), ("AI", "Anguila"),
    ("AL", "Albania"), ("AM", "Armenia"), ("AO", "Angola"), ("AQ", "Antártida"), ("AR", "Argentina"), ("AS", "Samoa Americana"),
    ("AT", "Austria"), ("AU", "Australia"), ("AW", "Aruba"), ("AX", "Islas Åland"), ("AZ", "Azerbaiyán"), ("BA", "Bosnia y Herzegovina"),
    ("BB", "Barbados"), ("BD", "Bangladés"), ("BE", "Bélgica"), ("BF", "Burkina Faso"), ("BG", "Bulgaria"), ("BH", "Baréin"),
    ("BI", "Burundi"), ("BJ", "Benín"), ("BL", "San Bartolomé"), ("BM", "Bermudas"), ("BN", "Brunéi"), ("BO", "Bolivia"),
    ("BQ", "Caribe neerlandés"), ("BR", "Brasil"), ("BS", "Bahamas"), ("BT", "Bután"), ("BW", "Botsuana"), ("BY", "Bielorrusia"),
    ("BZ", "Belice"), ("CA", "Canadá"), ("CC", "Islas Cocos"), ("CD", "República Democrática del Congo"), ("CF", "República Centroafricana"),
    ("CG", "Congo"), ("CH", "Suiza"), ("CI", "Costa de Marfil"), ("CK", "Islas Cook"), ("CL", "Chile"), ("CM", "Camerún"), ("CN", "China"),
    ("CO", "Colombia"), ("CR", "Costa Rica"), ("CU", "Cuba"), ("CV", "Cabo Verde"), ("CW", "Curazao"), ("CX", "Isla de Navidad"),
    ("CY", "Chipre"), ("CZ", "Chequia"), ("DE", "Alemania"), ("DJ", "Yibuti"), ("DK", "Dinamarca"), ("DM", "Dominica"),
    ("DO", "República Dominicana"), ("DZ", "Argelia"), ("EC", "Ecuador"), ("EE", "Estonia"), ("EG", "Egipto"), ("EH", "Sáhara Occidental"),
    ("ER", "Eritrea"), ("ES", "España"), ("ET", "Etiopía"), ("FI", "Finlandia"), ("FJ", "Fiyi"), ("FK", "Islas Malvinas"),
    ("FM", "Micronesia"), ("FO", "Islas Feroe"), ("FR", "Francia"), ("GA", "Gabón"), ("GB", "Reino Unido"), ("GD", "Granada"),
    ("GE", "Georgia"), ("GF", "Guayana Francesa"), ("GG", "Guernsey"), ("GH", "Ghana"), ("GI", "Gibraltar"), ("GL", "Groenlandia"),
    ("GM", "Gambia"), ("GN", "Guinea"), ("GP", "Guadalupe"), ("GQ", "Guinea Ecuatorial"), ("GR", "Grecia"),
    ("GS", "Georgia del Sur y Sandwich del Sur"), ("GT", "Guatemala"), ("GU", "Guam"), ("GW", "Guinea-Bisáu"), ("GY", "Guyana"),
    ("HK", "Hong Kong"), ("HN", "Honduras"), ("HR", "Croacia"), ("HT", "Haití"), ("HU", "Hungría"), ("ID", "Indonesia"), ("IE", "Irlanda"),
    ("IL", "Israel"), ("IM", "Isla de Man"), ("IN", "India"), ("IO", "Territorio Británico del Océano Índico"), ("IQ", "Irak"),
    ("IR", "Irán"), ("IS", "Islandia"), ("IT", "Italia"), ("JE", "Jersey"), ("JM", "Jamaica"), ("JO", "Jordania"), ("JP", "Japón"),
    ("KE", "Kenia"), ("KG", "Kirguistán"), ("KH", "Camboya"), ("KI", "Kiribati"), ("KM", "Comoras"), ("KN", "San Cristóbal y Nieves"),
    ("KP", "Corea del Norte"), ("KR", "Corea del Sur"), ("KW", "Kuwait"), ("KY", "Islas Caimán"), ("KZ", "Kazajistán"), ("LA", "Laos"),
    ("LB", "Líbano"), ("LC", "Santa Lucía"), ("LI", "Liechtenstein"), ("LK", "Sri Lanka"), ("LR", "Liberia"), ("LS", "Lesoto"),
    ("LT", "Lituania"), ("LU", "Luxemburgo"), ("LV", "Letonia"), ("LY", "Libia"), ("MA", "Marruecos"), ("MC", "Mónaco"), ("MD", "Moldavia"),
    ("ME", "Montenegro"), ("MF", "San Martín"), ("MG", "Madagascar"), ("MH", "Islas Marshall"), ("MK", "Macedonia del Norte"), ("ML", "Mali"),
    ("MM", "Birmania"), ("MN", "Mongolia"), ("MO", "Macao"), ("MP", "Islas Marianas del Norte"), ("MQ", "Martinica"), ("MR", "Mauritania"),
    ("MS", "Montserrat"), ("MT", "Malta"), ("MU", "Mauricio"), ("MV", "Maldivas"), ("MW", "Malaui"), ("MX", "México"), ("MY", "Malasia"),
    ("MZ", "Mozambique"), ("NA", "Namibia"), ("NC", "Nueva Caledonia"), ("NE", "Níger"), ("NF", "Isla Norfolk"), ("NG", "Nigeria"),
    ("NI", "Nicaragua"), ("NL", "Países Bajos"), ("NO", "Noruega"), ("NP", "Nepal"), ("NR", "Nauru"), ("NU", "Niue"), ("NZ", "Nueva Zelanda"),
    ("OM", "Omán"), ("PA", "Panamá"), ("PE", "Perú"), ("PF", "Polinesia Francesa"), ("PG", "Papúa Nueva Guinea"), ("PH", "Filipinas"),
    ("PK", "Pakistán"), ("PL", "Polonia"), ("PM", "San Pedro y Miquelón"), ("PN", "Islas Pitcairn"), ("PR", "Puerto Rico"), ("PS", "Palestina"),
    ("PT", "Portugal"), ("PW", "Palaos"), ("PY", "Paraguay"), ("QA", "Catar"), ("RE", "Reunión"), ("RO", "Rumanía"), ("RS", "Serbia"),
    ("RU", "Rusia"), ("RW", "Ruanda"), ("SA", "Arabia Saudí"), ("SB", "Islas Salomón"), ("SC", "Seychelles"), ("SD", "Sudán"),
    ("SE", "Suecia"), ("SG", "Singapur"), ("SH", "Santa Elena"), ("SI", "Eslovenia"), ("SJ", "Svalbard y Jan Mayen"), ("SK", "Eslovaquia"),
    ("SL", "Sierra Leona"), ("SM", "San Marino"), ("SN", "Senegal"), ("SO", "Somalia"), ("SR", "Surinam"), ("SS", "Sudán del Sur"),
    ("ST", "Santo Tomé y Príncipe"), ("SV", "El Salvador"), ("SX", "Sint Maarten"), ("SY", "Siria"), ("SZ", "Esuatini"),
    ("TC", "Islas Turcas y Caicos"), ("TD", "Chad"), ("TF", "Tierras Australes Francesas"), ("TG", "Togo"), ("TH", "Tailandia"),
    ("TJ", "Tayikistán"), ("TK", "Tokelau"), ("TL", "Timor Oriental"), ("TM", "Turkmenistán"), ("TN", "Túnez"), ("TO", "Tonga"),
    ("TR", "Turquía"), ("TT", "Trinidad y Tobago"), ("TV", "Tuvalu"), ("TW", "Taiwán"), ("TZ", "Tanzania"), ("UA", "Ucrania"),
    ("UG", "Uganda"), ("UM", "Islas menores de EE. UU."), ("US", "Estados Unidos"), ("UY", "Uruguay"), ("UZ", "Uzbekistán"),
    ("VA", "Ciudad del Vaticano"), ("VC", "San Vicente y las Granadinas"), ("VE", "Venezuela"), ("VG", "Islas Vírgenes Británicas"),
    ("VI", "Islas Vírgenes de EE. UU."), ("VN", "Vietnam"), ("VU", "Vanuatu"), ("WF", "Wallis y Futuna"), ("WS", "Samoa"), ("YE", "Yemen"),
    ("YT", "Mayotte"), ("ZA", "Sudáfrica"), ("ZM", "Zambia"), ("ZW", "Zimbabue"),
];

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
    fn lista_en_espanol_y_busqueda() {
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
        let find = |q: &str| zones.iter().filter(|z| matches(z, q)).map(|z| z.id.as_str()).collect::<Vec<_>>();
        assert_eq!(find("bogota"), ["America/Bogota"]);
        assert_eq!(find("new york"), ["America/New_York"]);
        assert_eq!(find("ESTADOS nueva"), ["America/New_York"]);
        assert_eq!(find("utc-5"), ["America/Bogota", "America/New_York"]);
        assert_eq!(find("+5:30"), ["Asia/Kolkata"]);
        assert!(find("xyz").is_empty());
    }

    #[test]
    fn etiquetas_del_desfase() {
        assert_eq!(offset_label(-18000), "UTC−5");
        assert_eq!(offset_label(20700), "UTC+5:45");
        assert_eq!(offset_label(-12600), "UTC−3:30");
        assert_eq!(offset_label(0), "UTC");
    }
}
