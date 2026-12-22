//! Hora local mediante `localtime_r` de la libc (respeta `/etc/localtime` y `TZ`).

use crate::i18n::tr;

#[derive(Debug, Clone, Copy, Default)]
pub struct LocalTime {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// 0 = domingo.
    pub weekday: u32,
    pub day: u32,
    /// 1–12.
    pub month: u32,
    pub year: i32,
}

/// La zona horaria es la de `/etc/localtime`, que se cambia en Ajustes. Una `TZ`
/// heredada (sesiones abiertas con un `/etc/profile` anterior) la taparía, aquí y
/// en las apps que abre el escritorio. Se llama al empezar `main`, sin más hilos.
pub fn follow_system_zone() {
    // SAFETY: aún no hay otros hilos que lean el entorno.
    unsafe { std::env::remove_var("TZ") };
}

/// Milisegundos desde 1970.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn local_time() -> LocalTime {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    at(now.map_or(0, |d| d.as_secs() as i64))
}

/// Hora local de un instante Unix.
pub fn at(unix: i64) -> LocalTime {
    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
        gmtoff: i64,
        zone: *const u8,
    }
    unsafe extern "C" {
        fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
        fn tzset();
    }
    unsafe {
        // `localtime_r` solo lee la zona la primera vez: así se nota al momento
        // que Ajustes cambió `/etc/localtime`.
        tzset();
        let mut tm: Tm = std::mem::zeroed();
        localtime_r(&unix, &mut tm);
        LocalTime {
            hour: tm.hour as u32,
            minute: tm.min as u32,
            second: tm.sec as u32,
            weekday: tm.wday as u32,
            day: tm.mday as u32,
            month: tm.mon as u32 + 1,
            year: tm.year + 1900,
        }
    }
}

const DAYS: [&str; 7] = ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"];
const MONTHS: [&str; 12] = [
    "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre",
    "diciembre",
];
const SHORT_DAYS: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];
const SHORT_MONTHS: [&str; 12] =
    ["ene", "feb", "marzo:corto", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];

/// Día de la semana completo; 0 = domingo.
pub fn weekday(day: u32) -> &'static str {
    tr(DAYS[day as usize % 7])
}

/// Mes abreviado, 1–12.
pub fn short_month(month: u32) -> &'static str {
    match tr(SHORT_MONTHS[(month as usize).saturating_sub(1) % 12]) {
        // «mar» ya es la clave de martes: marzo lleva una propia.
        "marzo:corto" => "mar",
        name => name,
    }
}

/// Rellena el orden de fecha de cada idioma.
fn fill(template: &str, day: &str, t: LocalTime, month: &str) -> String {
    tr(template)
        .replace("{dia}", day)
        .replace("{n}", &t.day.to_string())
        .replace("{mes}", month)
        .replace("{año}", &t.year.to_string())
}

/// Hora («15:42» o «3:42 p. m.»).
pub fn time(t: LocalTime, clock_24h: bool) -> String {
    let (h, m, suffix) = time_parts(t, clock_24h);
    if clock_24h { format!("{h}:{m}") } else { format!("{h}:{m} {suffix}") }
}

/// Hora, minutos y «a. m./p. m.» (vacío en 24 horas).
pub fn time_parts(t: LocalTime, clock_24h: bool) -> (String, String, &'static str) {
    let minute = format!("{:02}", t.minute);
    if clock_24h {
        return (format!("{:02}", t.hour), minute, "");
    }
    let hour = if t.hour % 12 == 0 { 12 } else { t.hour % 12 };
    (hour.to_string(), minute, tr(if t.hour < 12 { "a. m." } else { "p. m." }))
}

/// Fecha corta: «mar, 15 de dic».
pub fn short_date(t: LocalTime) -> String {
    fill("{dia}, {n} de {mes}", tr(SHORT_DAYS[t.weekday as usize % 7]), t, short_month(t.month))
}

pub fn strings(t: LocalTime, clock_24h: bool) -> (String, String) {
    (time(t, clock_24h), short_date(t))
}

/// Fecha larga: «martes, 15 de diciembre de 2026».
pub fn long_date(t: LocalTime) -> String {
    let month = tr(MONTHS[(t.month as usize).saturating_sub(1) % 12]);
    fill("{dia}, {n} de {mes} de {año}", weekday(t.weekday), t, month)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn twelve_hour_format() {
        let _guard = crate::i18n::test_lock();
        let t = LocalTime { hour: 0, minute: 5, second: 0, weekday: 2, day: 15, month: 12, year: 2026 };
        assert_eq!(strings(t, false).0, "12:05 a. m.");
        assert_eq!(strings(LocalTime { hour: 15, ..t }, false).0, "3:05 p. m.");
        assert_eq!(strings(LocalTime { hour: 15, ..t }, true).0, "15:05");
        assert_eq!(long_date(t), "martes, 15 de diciembre de 2026");
        assert_eq!(short_date(t), "mar, 15 de dic");
        assert_eq!(short_date(LocalTime { month: 3, ..t }), "mar, 15 de mar");
        crate::i18n::set("en");
        let english = (long_date(t), short_date(t), time(t, false));
        crate::i18n::set("de");
        let german = (long_date(t), short_date(t));
        crate::i18n::set("es");
        assert_eq!(english, ("Tuesday, December 15, 2026".into(), "Tue, Dec 15".into(), "12:05 AM".into()));
        assert_eq!(german, ("Dienstag, 15. Dezember 2026".into(), "Di. 15. Dez.".into()));
    }
}

/// Nombre, año, columna inicial (lunes = 0) y número de días del mes.
pub fn calendar_month(today: LocalTime, offset: i32) -> (&'static str, i32, u32, u32) {
    let index = today.month as i32 - 1 + offset;
    let year = today.year + index.div_euclid(12);
    let month = index.rem_euclid(12) + 1;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    // Congruencia gregoriana con marzo como primer mes del año.
    let y = if month <= 2 { year - 1 } else { year };
    let m = (month + 9) % 12;
    let start = (365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + 2) % 7;
    (tr(MONTHS[month as usize - 1]), year, start as u32, days)
}

pub fn calendar_day(column: usize) -> &'static str {
    tr(SHORT_DAYS[(column + 1) % 7])
}

#[test]
fn calendar_rollover_and_leap_years() {
    let date = LocalTime { year: 2024, month: 1, ..LocalTime::default() };
    assert_eq!(calendar_month(date, -1).1, 2023);
    assert_eq!(calendar_month(date, 0).2, 0);
    assert_eq!(calendar_month(date, 1).2, 3);
    assert_eq!(calendar_month(date, 1).3, 29);
    assert_eq!(calendar_month(date, 76 * 12 + 1).3, 28);
}
