//! Formato del registro del sistema: lectura de mensajes syslog (RFC 3164 local)
//! y de registros de `/dev/kmsg`, y la línea que se escribe en
//! `/var/log/messages`.

const FACILITIES: [&str; 24] = [
    "kern", "user", "mail", "daemon", "auth", "syslog", "lpr", "news", "uucp", "cron", "authpriv",
    "ftp", "ntp", "audit", "alert", "clock", "local0", "local1", "local2", "local3", "local4",
    "local5", "local6", "local7",
];
const SEVERITIES: [&str; 8] = ["emerg", "alert", "crit", "err", "warning", "notice", "info", "debug"];

/// Mensaje recibido, ya sin prioridad ni marca de tiempo del remitente.
#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    pub priority: u8,
    pub text: String,
}

/// `<PRI>` inicial (0-191). Sin él, `user.notice` (13) como dice RFC 3164.
fn priority(raw: &str) -> (u8, &str) {
    if let Some(rest) = raw.strip_prefix('<') {
        if let Some((number, tail)) = rest.split_once('>') {
            if (1..=3).contains(&number.len()) {
                if let Ok(value) = number.parse::<u8>() {
                    if value <= 191 {
                        return (value, tail);
                    }
                }
            }
        }
    }
    (13, raw)
}

/// Quita la marca `Mmm dd hh:mm:ss ` del remitente: la hora la pone el servicio.
fn strip_timestamp(text: &str) -> &str {
    let b = text.as_bytes();
    let looks = b.len() > 16
        && b[..3].iter().all(u8::is_ascii_alphabetic)
        && b[3] == b' '
        && (b[4] == b' ' || b[4].is_ascii_digit())
        && b[5].is_ascii_digit()
        && b[6] == b' '
        && b[9] == b':'
        && b[12] == b':'
        && b[15] == b' ';
    if looks { &text[16..] } else { text }
}

/// Caracteres de control fuera: nadie puede inyectar líneas falsas en el registro.
fn sanitize(text: &str) -> String {
    text.trim_end_matches(['\n', '\0'])
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(2048)
        .collect()
}

pub fn parse_syslog(raw: &[u8]) -> Message {
    let raw = String::from_utf8_lossy(raw);
    let (priority, rest) = priority(&raw);
    Message { priority, text: sanitize(strip_timestamp(rest)) }
}

/// Registro de `/dev/kmsg`: `pri,seq,ts,flags;texto` (+ líneas de contexto).
pub fn parse_kmsg(raw: &[u8]) -> Option<Message> {
    let raw = String::from_utf8_lossy(raw);
    let (header, body) = raw.split_once(';')?;
    let value: u32 = header.split(',').next()?.parse().ok()?;
    let text = body.lines().next().unwrap_or("");
    // Los registros del kernel conservan su facilidad; los de espacio de
    // usuario escritos en /dev/kmsg llegan como `user`.
    Some(Message { priority: (value.min(191)) as u8, text: format!("kernel: {}", sanitize(text)) })
}

pub fn label(priority: u8) -> String {
    let facility = FACILITIES.get(usize::from(priority >> 3)).copied().unwrap_or("user");
    format!("{facility}.{}", SEVERITIES[usize::from(priority & 7)])
}

/// Fecha UTC `AAAA-MM-DDThh:mm:ssZ` a partir de segundos Unix.
pub fn utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Algoritmo de Howard Hinnant (civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

/// Línea final. `sender` identifica al remitente según el kernel
/// (credenciales del socket), no según lo que dice el mensaje.
pub fn line(seconds: i64, host: &str, message: &Message, sender: Option<(u32, u32)>) -> String {
    let who = match sender {
        Some((pid, uid)) => format!(" [pid={pid} uid={uid}]"),
        None => String::new(),
    };
    format!("{} {host} {}{who} {}\n", utc(seconds), label(message.priority), message.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_syslog() {
        let m = parse_syslog(b"<13>Dec 15 17:00:00 cairn-check: CAIRN_PRIVILEGED_LOG_OK\n");
        assert_eq!(m, Message { priority: 13, text: "cairn-check: CAIRN_PRIVILEGED_LOG_OK".into() });
        assert_eq!(label(m.priority), "user.notice");
        let m = parse_syslog(b"<38>Dec  5 07:01:02 sshd[1]: x");
        assert_eq!((label(m.priority).as_str(), m.text.as_str()), ("auth.info", "sshd[1]: x"));
        assert_eq!(parse_syslog(b"sin prioridad").priority, 13);
        assert_eq!(parse_syslog(b"<999>x").text, "<999>x");
    }

    #[test]
    fn cannot_forge_lines() {
        let m = parse_syslog(b"<13>hola\n2026-01-01T00:00:00Z cairn kern.emerg falso");
        assert!(!m.text.contains('\n'));
    }

    #[test]
    fn parses_kmsg_records() {
        let m = parse_kmsg(b"6,339,5140900,-;NET: Registered protocol family 10\n SUBSYSTEM=net").unwrap();
        assert_eq!(m.text, "kernel: NET: Registered protocol family 10");
        assert_eq!(label(m.priority), "kern.info");
        assert!(parse_kmsg(b"sin cabecera").is_none());
    }

    #[test]
    fn formats_utc_and_lines() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_797_354_000), "2026-12-15T17:00:00Z");
        assert_eq!(utc(951_782_400), "2000-02-29T00:00:00Z");
        let m = Message { priority: 13, text: "a: b".into() };
        assert_eq!(line(0, "cairn", &m, Some((7, 1000))), "1970-01-01T00:00:00Z cairn user.notice [pid=7 uid=1000] a: b\n");
    }
}
