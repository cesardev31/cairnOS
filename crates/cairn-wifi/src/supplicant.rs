//! Conversación con `wpa_supplicant` por su socket de control.
use cairn_wifi::{Network, Security, hex};
use std::collections::HashMap;
use std::os::unix::net::UnixDatagram;
use std::path::Path;
use std::time::Duration;

pub struct Supplicant {
    socket: UnixDatagram,
    /// Solo recibe avisos, para no mezclarlos con respuestas.
    pub events: UnixDatagram,
}

fn open(directory: &Path, name: &str, server: &Path) -> std::io::Result<UnixDatagram> {
    let own = directory.join(name);
    let _ = std::fs::remove_file(&own);
    let socket = UnixDatagram::bind(&own)?;
    socket.connect(server)?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.set_write_timeout(Some(Duration::from_secs(3)))?;
    Ok(socket)
}

impl Supplicant {
    pub fn connect(directory: &Path, server: &Path) -> std::io::Result<Self> {
        let s = Self { socket: open(directory, "requests", server)?, events: open(directory, "events", server)? };
        s.events.send(b"ATTACH")?;
        let mut reply = [0u8; 16];
        s.events.recv(&mut reply)?;
        s.events.set_nonblocking(true)?;
        Ok(s)
    }

    pub fn ask(&self, request: &str) -> Result<String, String> {
        // Una respuesta que llegó tarde no puede pasar por la de esta petición.
        let mut buffer = [0u8; 8192];
        let _ = self.socket.set_nonblocking(true);
        while self.socket.recv(&mut buffer).is_ok() {}
        let _ = self.socket.set_nonblocking(false);
        self.socket.send(request.as_bytes()).map_err(|e| e.to_string())?;
        let n = self.socket.recv(&mut buffer).map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&buffer[..n]).trim_end().to_owned())
    }

    /// Para órdenes que responden `OK`. El error no repite la orden: puede llevar la contraseña.
    pub fn order(&self, request: &str) -> Result<(), String> {
        match self.ask(request)?.as_str() {
            "OK" => Ok(()),
            _ => Err(format!("{} rechazado", request.split(' ').next().unwrap_or(""))),
        }
    }

    pub fn event(&self) -> Option<String> {
        let mut buffer = [0u8; 4096];
        let n = self.events.recv(&mut buffer).ok()?;
        let text = String::from_utf8_lossy(&buffer[..n]).into_owned();
        // `<3>CTRL-EVENT-…`: se quita la prioridad.
        Some(text.strip_prefix('<').and_then(|t| t.split_once('>')).map_or(text.clone(), |t| t.1.to_owned()))
    }

    /// Redes guardadas: (número, nombre, en uso).
    pub fn saved(&self) -> Vec<(u32, Vec<u8>, bool)> {
        let mut found: Vec<(u32, Vec<u8>, bool)> = Vec::new();
        // Cada respuesta cabe en 4 KiB: se pide hasta que no haya más.
        loop {
            let from = found.last().map_or(String::new(), |n| format!(" LAST_ID={}", n.0));
            let Ok(reply) = self.ask(&format!("LIST_NETWORKS{from}")) else { return found };
            let page = saved_networks(&reply);
            if page.is_empty() {
                return found;
            }
            found.extend(page);
        }
    }

    /// Antenas a la vista: nombre, potencia en dBm y `flags` de seguridad.
    pub fn visible(&self) -> Vec<(Vec<u8>, i32, String)> {
        let mut found = Vec::new();
        let mut next = 0u32;
        loop {
            // Número, potencia, seguridad y nombre.
            let Ok(reply) = self.ask(&format!("BSS RANGE={next}- MASK=0x1881")) else { return found };
            let (page, last) = access_points(&reply);
            let Some(last) = last else { return found };
            found.extend(page);
            next = last + 1;
        }
    }
}

/// Deshace el formato con que `wpa_supplicant` escribe los nombres (`\xNN`, `\"`…).
pub fn unescape(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' || i + 1 == bytes.len() {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let code = bytes.get(i + 2..i + 4).and_then(|h| cairn_wifi::unhex(std::str::from_utf8(h).ok()?));
        match (bytes[i + 1], code) {
            (b'x', Some(code)) => {
                out.push(code[0]);
                i += 4;
                continue;
            }
            (b'n', _) => out.push(b'\n'),
            (b'r', _) => out.push(b'\r'),
            (b't', _) => out.push(b'\t'),
            (b'e', _) => out.push(0x1b),
            (other, _) => out.push(other),
        }
        i += 2;
    }
    out
}

fn saved_networks(reply: &str) -> Vec<(u32, Vec<u8>, bool)> {
    reply.lines().filter_map(|line| {
        let mut f = line.split('\t');
        let id = f.next()?.parse().ok()?;
        let ssid = unescape(f.next()?);
        Some((id, ssid, f.nth(1).is_some_and(|flags| flags.contains("[CURRENT]"))))
    }).collect()
}

fn access_points(reply: &str) -> (Vec<(Vec<u8>, i32, String)>, Option<u32>) {
    let (mut found, mut last) = (Vec::new(), None);
    let (mut level, mut flags) = (-100, String::new());
    for (key, value) in reply.lines().filter_map(|l| l.split_once('=')) {
        match key {
            "id" => {
                last = value.parse().ok();
                (level, flags) = (-100, String::new());
            }
            "level" => level = value.parse().unwrap_or(-100),
            "flags" => flags = value.to_owned(),
            "ssid" => found.push((unescape(value), level, flags.clone())),
            _ => {}
        }
    }
    (found, last)
}

/// De dBm a porcentaje: -50 o más es señal completa y -100, ninguna.
pub fn percent(dbm: i32) -> u8 {
    ((dbm + 100) * 2).clamp(0, 100) as u8
}

pub fn security(flags: &str) -> Security {
    if flags.contains("PSK") || flags.contains("SAE") {
        Security::Password
    } else if flags.contains("EAP") || flags.contains("WEP") {
        Security::Unsupported
    } else {
        Security::Open
    }
}

/// Una entrada por nombre, con su mejor antena; la actual primero.
pub fn networks(visible: &[(Vec<u8>, i32, String)], saved: &[(u32, Vec<u8>, bool)], active: &[u8]) -> Vec<Network> {
    let mut best: HashMap<&[u8], (i32, &str)> = HashMap::new();
    for (ssid, level, flags) in visible {
        // Las ocultas se anuncian sin nombre o con ceros.
        if ssid.iter().all(|b| *b == 0) {
            continue;
        }
        let entry = best.entry(ssid).or_insert((*level, flags));
        if *level > entry.0 {
            *entry = (*level, flags);
        }
    }
    let mut list: Vec<Network> = best.into_iter().map(|(ssid, (level, flags))| Network {
        ssid: ssid.to_vec(),
        signal: percent(level),
        security: security(flags),
        saved: saved.iter().any(|s| s.1 == ssid),
        active: !active.is_empty() && ssid == active,
    }).collect();
    list.sort_by(|a, b| b.active.cmp(&a.active).then(b.signal.cmp(&a.signal)).then(a.ssid.cmp(&b.ssid)));
    list
}

/// Valores de `SET_NETWORK` para una red nueva. `flags` vacío: no se ve (oculta).
pub fn settings(ssid: &[u8], password: Option<&str>, flags: &str) -> Result<Vec<String>, String> {
    let mut set = vec![format!("ssid {}", hex(ssid)), "bgscan \"simple:30:-70:3600\"".to_owned()];
    if flags.is_empty() {
        set.push("scan_ssid 1".into());
    }
    let Some(password) = password.filter(|_| security(flags) != Security::Open || flags.is_empty()) else {
        match security(flags) {
            Security::Password => return Err("hace falta la contraseña".into()),
            Security::Unsupported => return Err("esta red usa una seguridad que no se admite".into()),
            Security::Open if flags.contains("OWE") && !flags.contains("OWE-TRANS-OPEN") => {
                set.extend(["key_mgmt OWE".into(), "ieee80211w 2".into()]);
            }
            Security::Open => set.push("key_mgmt NONE".into()),
        }
        return Ok(set);
    };
    if security(flags) == Security::Unsupported {
        return Err("esta red usa una seguridad que no se admite".into());
    }
    if password.chars().any(char::is_control) {
        return Err("la contraseña no es válida".into());
    }
    let (sae, psk) = (flags.is_empty() || flags.contains("SAE"), flags.is_empty() || flags.contains("PSK"));
    let raw = password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit());
    let fits = raw || (8..=63).contains(&password.len());
    if password.is_empty() || (!fits && !sae) {
        return Err("la contraseña tiene entre 8 y 63 caracteres".into());
    }
    let psk = psk && fits;
    // Con WPA3 admitido desde el principio, la red puede pasarse a él sin volver a pedir la clave.
    let sae = sae || psk;
    if psk {
        set.push(if raw { format!("psk {password}") } else { format!("psk \"{password}\"") });
    }
    if sae {
        set.push(format!("sae_password \"{password}\""));
    }
    set.push(match psk {
        true => "key_mgmt WPA-PSK WPA-PSK-SHA256 SAE".into(),
        false => "key_mgmt SAE".into(),
    });
    // WPA3 exige proteger las tramas de gestión; con WPA2 se protegen si la red sabe.
    set.push(format!("ieee80211w {}", if psk { 1 } else { 2 }));
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WPA2: &str = "[WPA2-PSK-CCMP][ESS]";

    #[test]
    fn names_come_back_byte_by_byte() {
        assert_eq!(unescape(r#"Casa \"1\" \\ \xc3\xb1\t\xff"#), b"Casa \"1\" \\ \xc3\xb1\t\xff");
        assert_eq!(unescape(r"\xZZ\"), b"xZZ\\");
    }

    #[test]
    fn saved_and_visible_networks_are_read() {
        let reply = "network id / ssid / bssid / flags\n0\tCasa\tany\t[CURRENT]\n3\tBar \\xc3\\xb1\tany\t[DISABLED]";
        assert_eq!(saved_networks(reply), vec![(0, b"Casa".to_vec(), true), (3, "Bar ñ".into(), false)]);
        let (found, last) = access_points("id=4\nlevel=-48\nflags=[WPA2-PSK-CCMP][ESS]\nssid=Casa\nid=7\nlevel=-80\nflags=[ESS]\nssid=a=b");
        assert_eq!(last, Some(7));
        assert_eq!(found, vec![(b"Casa".to_vec(), -48, WPA2.into()), (b"a=b".to_vec(), -80, "[ESS]".into())]);
        assert_eq!(access_points("").1, None);
    }

    #[test]
    fn each_name_appears_once_with_its_best_antenna() {
        let visible = vec![
            (b"Casa".to_vec(), -80, WPA2.into()),
            (b"Casa".to_vec(), -55, WPA2.into()),
            (b"Vecino".to_vec(), -40, "[WPA2-EAP-CCMP][ESS]".into()),
            (Vec::new(), -30, WPA2.into()),
            (vec![0, 0], -30, WPA2.into()),
        ];
        let list = networks(&visible, &[(0, b"Casa".to_vec(), true)], b"Casa");
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].name().as_str(), list[0].signal, list[0].saved, list[0].active), ("Casa", 90, true, true));
        assert_eq!((list[1].security, list[1].saved), (Security::Unsupported, false));
    }

    #[test]
    fn each_kind_of_network_gets_its_settings() {
        let has = |set: &[String], what: &str| set.iter().any(|s| s == what);
        let wpa2 = settings(b"Casa", Some("clave segura"), WPA2).unwrap();
        assert!(has(&wpa2, "psk \"clave segura\"") && has(&wpa2, "ssid 43617361") && has(&wpa2, "ieee80211w 1"));
        let mixed = settings(b"Casa", Some("clave segura"), "[WPA2-PSK+SAE-CCMP][ESS]").unwrap();
        assert!(has(&mixed, "key_mgmt WPA-PSK WPA-PSK-SHA256 SAE"));
        let wpa3 = settings(b"Casa", Some("corta"), "[WPA2-SAE-CCMP][ESS]").unwrap();
        assert!(has(&wpa3, "key_mgmt SAE") && has(&wpa3, "ieee80211w 2") && !wpa3.iter().any(|s| s.starts_with("psk")));
        assert!(has(&settings(b"Bar", None, "[ESS]").unwrap(), "key_mgmt NONE"));
        assert!(has(&settings(b"Bar", None, "[WPA2-OWE-CCMP][ESS]").unwrap(), "key_mgmt OWE"));
        assert!(has(&settings(b"Oculta", Some("clave segura"), "").unwrap(), "scan_ssid 1"));
    }

    #[test]
    fn a_password_cannot_smuggle_other_settings() {
        for bad in ["", "corta", "clave\nupdate_config=0", &"x".repeat(80)] {
            assert!(settings(b"Casa", Some(bad), WPA2).is_err(), "{bad:?}");
        }
        assert!(settings(b"Casa", None, WPA2).is_err());
        assert!(settings(b"Uni", Some("clave segura"), "[WPA2-EAP-CCMP][ESS]").is_err());
    }
}
