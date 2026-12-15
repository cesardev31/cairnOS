//! Paquetes SNTP (RFC 4330) y una consulta DNS de tipo A mínima.
//!
//! El cliente es estático y no usa NSS, así que resuelve el servidor por su
//! cuenta con los `nameserver` de `/etc/resolv.conf`.
use std::net::Ipv4Addr;

/// Segundos entre 1900 (época NTP) y 1970 (época Unix).
pub const NTP_UNIX_OFFSET: u64 = 2_208_988_800;

/// Marca de tiempo NTP de 64 bits (32.32) a partir de segundos Unix con fracción.
pub fn to_ntp(unix: f64) -> u64 {
    let seconds = unix.floor();
    let fraction = ((unix - seconds) * 4_294_967_296.0) as u64;
    ((seconds as u64 + NTP_UNIX_OFFSET) << 32) | (fraction & 0xffff_ffff)
}

pub fn from_ntp(stamp: u64) -> f64 {
    (stamp >> 32) as f64 - NTP_UNIX_OFFSET as f64 + (stamp & 0xffff_ffff) as f64 / 4_294_967_296.0
}

/// Petición de cliente: LI=0, VN=4, modo 3. `transmit` sirve de nonce: el
/// servidor debe devolverlo como «origin».
pub fn request(transmit: u64) -> [u8; 48] {
    let mut packet = [0u8; 48];
    packet[0] = 0x23;
    packet[40..48].copy_from_slice(&transmit.to_be_bytes());
    packet
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub stratum: u8,
    pub receive: u64,
    pub transmit: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rejected {
    Short,
    NotServer,
    Unsynchronized,
    KissOfDeath,
    WrongOrigin,
    ZeroTransmit,
}

/// Valida la respuesta según RFC 4330 §5 antes de fiarse de ella.
pub fn parse_reply(packet: &[u8], sent: u64) -> Result<Reply, Rejected> {
    if packet.len() < 48 {
        return Err(Rejected::Short);
    }
    let word = |at: usize| u64::from_be_bytes(packet[at..at + 8].try_into().unwrap());
    let (leap, version, mode) = (packet[0] >> 6, (packet[0] >> 3) & 7, packet[0] & 7);
    if mode != 4 || !(3..=4).contains(&version) {
        return Err(Rejected::NotServer);
    }
    let stratum = packet[1];
    if stratum == 0 {
        return Err(Rejected::KissOfDeath);
    }
    if leap == 3 || stratum > 15 {
        return Err(Rejected::Unsynchronized);
    }
    if word(24) != sent {
        return Err(Rejected::WrongOrigin);
    }
    let transmit = word(40);
    if transmit == 0 {
        return Err(Rejected::ZeroTransmit);
    }
    Ok(Reply { stratum, receive: word(32), transmit })
}

/// Desfase del reloj local (segundos): ((T2 - T1) + (T3 - T4)) / 2.
pub fn offset(t1: f64, reply: &Reply, t4: f64) -> f64 {
    ((from_ntp(reply.receive) - t1) + (from_ntp(reply.transmit) - t4)) / 2.0
}

/// Servidores DNS IPv4 de un `resolv.conf`.
pub fn nameservers(resolv: &str) -> Vec<Ipv4Addr> {
    resolv
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next()? == "nameserver").then(|| fields.next()?.parse().ok())?
        })
        .collect()
}

/// Consulta DNS recursiva de tipo A para `name`.
pub fn dns_query(id: u16, name: &str) -> Option<Vec<u8>> {
    let mut q = Vec::with_capacity(64);
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]);
    Some(q)
}

/// Salta un nombre (etiquetas o puntero de compresión) y devuelve la posición siguiente.
fn skip_name(packet: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let length = *packet.get(at)?;
        match length {
            0 => return Some(at + 1),
            l if l & 0xc0 == 0xc0 => return Some(at + 2),
            l if l & 0xc0 == 0 => at += 1 + l as usize,
            _ => return None,
        }
    }
}

/// Direcciones A de la respuesta a la consulta `id`.
pub fn dns_answers(packet: &[u8], id: u16) -> Vec<Ipv4Addr> {
    let parse = || -> Option<Vec<Ipv4Addr>> {
        if packet.len() < 12 || u16::from_be_bytes([packet[0], packet[1]]) != id {
            return None;
        }
        // Debe ser respuesta (QR) y sin error (RCODE 0).
        if packet[2] & 0x80 == 0 || packet[3] & 0x0f != 0 {
            return None;
        }
        let questions = u16::from_be_bytes([packet[4], packet[5]]);
        let answers = u16::from_be_bytes([packet[6], packet[7]]);
        let mut at = 12;
        for _ in 0..questions {
            at = skip_name(packet, at)? + 4;
        }
        let mut found = Vec::new();
        for _ in 0..answers {
            at = skip_name(packet, at)?;
            let header = packet.get(at..at + 10)?;
            let (kind, class) = (u16::from_be_bytes([header[0], header[1]]), u16::from_be_bytes([header[2], header[3]]));
            let length = u16::from_be_bytes([header[8], header[9]]) as usize;
            let data = packet.get(at + 10..at + 10 + length)?;
            if kind == 1 && class == 1 && length == 4 {
                found.push(Ipv4Addr::new(data[0], data[1], data[2], data[3]));
            }
            at += 10 + length;
        }
        Some(found)
    };
    parse().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(origin: u64, receive: f64, transmit: f64) -> [u8; 48] {
        let mut p = [0u8; 48];
        p[0] = 0x24; // LI=0, VN=4, modo 4
        p[1] = 2;
        p[24..32].copy_from_slice(&origin.to_be_bytes());
        p[32..40].copy_from_slice(&to_ntp(receive).to_be_bytes());
        p[40..48].copy_from_slice(&to_ntp(transmit).to_be_bytes());
        p
    }

    #[test]
    fn timestamps_round_trip() {
        let t = 1_797_354_000.25;
        assert!((from_ntp(to_ntp(t)) - t).abs() < 1e-6);
        assert_eq!(to_ntp(0.0) >> 32, NTP_UNIX_OFFSET);
    }

    #[test]
    fn computes_offset_from_a_valid_reply() {
        let sent = 0x1122_3344_5566_7788;
        // Reloj local 100 s atrasado; 20 ms de ida y vuelta.
        let r = parse_reply(&reply(sent, 1100.01, 1100.01), sent).unwrap();
        let off = offset(1000.0, &r, 1000.02);
        assert!((off - 100.0).abs() < 1e-3, "{off}");
        assert_eq!(request(sent)[0], 0x23);
        assert_eq!(&request(sent)[40..], &sent.to_be_bytes());
    }

    #[test]
    fn rejects_untrustworthy_replies() {
        let sent = 42;
        assert_eq!(parse_reply(&reply(41, 1.0, 1.0), sent), Err(Rejected::WrongOrigin));
        let mut p = reply(sent, 1.0, 1.0);
        p[1] = 0;
        assert_eq!(parse_reply(&p, sent), Err(Rejected::KissOfDeath));
        let mut p = reply(sent, 1.0, 1.0);
        p[0] = 0xe4;
        assert_eq!(parse_reply(&p, sent), Err(Rejected::Unsynchronized));
        let mut p = reply(sent, 1.0, 1.0);
        p[0] = 0x23;
        assert_eq!(parse_reply(&p, sent), Err(Rejected::NotServer));
        assert_eq!(parse_reply(&[0; 10], sent), Err(Rejected::Short));
    }

    #[test]
    fn builds_and_reads_dns() {
        assert_eq!(nameservers("# x\nnameserver 10.0.2.3\nnameserver ::1\noptions a\n"), vec![Ipv4Addr::new(10, 0, 2, 3)]);
        let q = dns_query(0xbeef, "time.cloudflare.com").unwrap();
        assert_eq!(&q[12..17], b"\x04time");
        assert!(dns_query(1, "mal nombre").is_none());
        // Respuesta: misma pregunta + CNAME comprimido + dos A.
        let mut r = q.clone();
        r[2] = 0x81;
        r[3] = 0x80;
        r[7] = 3;
        r.extend_from_slice(&[0xc0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xc0, 12]);
        for ip in [[162, 159, 200, 1], [162, 159, 200, 123]] {
            r.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
            r.extend_from_slice(&ip);
        }
        assert_eq!(dns_answers(&r, 0xbeef), vec![Ipv4Addr::new(162, 159, 200, 1), Ipv4Addr::new(162, 159, 200, 123)]);
        assert!(dns_answers(&r, 0xdead).is_empty());
    }
}
