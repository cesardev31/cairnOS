//! Hora local mediante `localtime_r` de la libc (respeta `/etc/localtime` y `TZ`).

#[derive(Debug, Clone, Copy, Default)]
pub struct LocalTime {
    pub hour: u32,
    pub minute: u32,
    /// 0 = domingo.
    pub weekday: u32,
    pub day: u32,
    /// 1–12.
    pub month: u32,
    pub year: i32,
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
            weekday: tm.wday as u32,
            day: tm.mday as u32,
            month: tm.mon as u32 + 1,
            year: tm.year + 1900,
        }
    }
}

/// Hora («15:42» o «3:42 p. m.») y fecha corta («mar, 15 de dic»).
pub fn strings(t: LocalTime, clock_24h: bool) -> (String, String) {
    let (time, date) = crate::desktop_render::clock_strings(t.hour, t.minute, t.weekday, t.day, t.month);
    if clock_24h {
        return (time, date);
    }
    let h = match t.hour % 12 {
        0 => 12,
        h => h,
    };
    let suffix = if t.hour < 12 { "a. m." } else { "p. m." };
    (format!("{h}:{:02} {suffix}", t.minute), date)
}

/// Fecha larga para la muestra de Ajustes: «martes, 15 de diciembre de 2026».
pub fn long_date(t: LocalTime) -> String {
    const DAYS: [&str; 7] = ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"];
    const MONTHS: [&str; 12] = [
        "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre",
        "noviembre", "diciembre",
    ];
    format!(
        "{}, {} de {} de {}",
        DAYS[t.weekday as usize % 7],
        t.day,
        MONTHS[(t.month as usize).saturating_sub(1) % 12],
        t.year
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn twelve_hour_format() {
        let t = LocalTime { hour: 0, minute: 5, weekday: 2, day: 15, month: 12, year: 2026 };
        assert_eq!(strings(t, false).0, "12:05 a. m.");
        assert_eq!(strings(LocalTime { hour: 15, ..t }, false).0, "3:05 p. m.");
        assert_eq!(strings(LocalTime { hour: 15, ..t }, true).0, "15:05");
        assert_eq!(long_date(t), "martes, 15 de diciembre de 2026");
    }
}
