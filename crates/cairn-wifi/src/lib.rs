//! Protocolo de `cairn-wifi`, para el servicio y para quien le pide cosas.
//!
//! Una petición por conexión, de una línea; la respuesta acaba en `ok` o en
//! `error MOTIVO`. Los nombres de red y las contraseñas viajan en hexadecimal:
//! un nombre puede llevar espacios, saltos de línea o bytes que no son texto.
//!
//! - `state`: adaptador, conexión y último fallo. `list`: lo mismo y las redes.
//! - `on`, `off`, `scan`, `disconnect`.
//! - `connect NOMBRE [CONTRASEÑA]`, `forget NOMBRE`.
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub const SOCKET: &str = "/run/cairn-wifi.sock";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Link {
    /// Sin adaptador, apagado o sin red elegida.
    #[default]
    Idle,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// La red rechazó la contraseña.
    Password,
    /// No respondió o dejó de verse.
    Unreachable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    Password,
    /// De empresa (802.1X) o WEP: se ven, pero no se admiten.
    Unsupported,
}

impl Security {
    pub fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Password => "password",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub ssid: Vec<u8>,
    /// De 0 a 100.
    pub signal: u8,
    pub security: Security,
    pub saved: bool,
    pub active: bool,
}

impl Network {
    pub fn name(&self) -> String {
        name(&self.ssid)
    }
}

/// Nombre de una red para enseñarlo.
pub fn name(ssid: &[u8]) -> String {
    String::from_utf8_lossy(ssid).chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub adapter: bool,
    pub enabled: bool,
    /// Apagado por el interruptor o la tecla del propio equipo.
    pub blocked: bool,
    pub scanning: bool,
    pub link: Link,
    /// Red conectada o a la que se está conectando.
    pub ssid: Vec<u8>,
    pub signal: u8,
    /// Último intento fallido y su red.
    pub failure: Option<(Failure, Vec<u8>)>,
    /// Solo en `list`, de la mejor señal a la peor, con la actual primero.
    pub networks: Vec<Network>,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

impl Report {
    pub fn render(&self) -> String {
        let link = match self.link {
            Link::Idle => "idle",
            Link::Connecting => "connecting",
            Link::Connected => "connected",
        };
        let mut out = format!(
            "adapter={}\nenabled={}\nblocked={}\nscanning={}\nlink={link}\nssid={}\nsignal={}\n",
            u8::from(self.adapter), u8::from(self.enabled), u8::from(self.blocked), u8::from(self.scanning),
            hex(&self.ssid), self.signal,
        );
        if let Some((failure, ssid)) = &self.failure {
            let reason = match failure {
                Failure::Password => "password",
                Failure::Unreachable => "unreachable",
            };
            out += &format!("failure={reason} {}\n", hex(ssid));
        }
        for n in &self.networks {
            out += &format!("network={} {} {} {} {}\n", hex(&n.ssid), n.signal, n.security.id(), u8::from(n.saved), u8::from(n.active));
        }
        out
    }

    pub fn parse(text: &str) -> Self {
        let mut r = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match key {
                "adapter" => r.adapter = value == "1",
                "enabled" => r.enabled = value == "1",
                "blocked" => r.blocked = value == "1",
                "scanning" => r.scanning = value == "1",
                "link" => {
                    r.link = match value {
                        "connected" => Link::Connected,
                        "connecting" => Link::Connecting,
                        _ => Link::Idle,
                    }
                }
                "ssid" => r.ssid = unhex(value).unwrap_or_default(),
                "signal" => r.signal = value.parse().unwrap_or(0),
                "failure" => {
                    r.failure = value.split_once(' ').and_then(|(reason, ssid)| {
                        let reason = if reason == "password" { Failure::Password } else { Failure::Unreachable };
                        Some((reason, unhex(ssid)?))
                    })
                }
                "network" => {
                    let f: Vec<&str> = value.split(' ').collect();
                    if let [ssid, signal, security, saved, active] = f[..]
                        && let Some(ssid) = unhex(ssid)
                    {
                        r.networks.push(Network {
                            ssid,
                            signal: signal.parse().unwrap_or(0),
                            security: match security {
                                "open" => Security::Open,
                                "password" => Security::Password,
                                _ => Security::Unsupported,
                            },
                            saved: saved == "1",
                            active: active == "1",
                        });
                    }
                }
                _ => {}
            }
        }
        r
    }
}

/// Envía una petición al servicio y devuelve su respuesta sin la línea final.
pub fn ask(request: &str) -> Result<String, String> {
    let mut stream = UnixStream::connect(SOCKET).map_err(|e| e.to_string())?;
    let limit = Some(Duration::from_secs(5));
    stream.set_read_timeout(limit).map_err(|e| e.to_string())?;
    stream.set_write_timeout(limit).map_err(|e| e.to_string())?;
    stream.write_all(format!("{request}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    let (body, last) = reply.trim_end().rsplit_once('\n').unwrap_or(("", reply.trim_end()));
    match last {
        "ok" => Ok(body.to_owned()),
        "" => Err("sin respuesta".into()),
        line => Err(line.trim_start_matches("error ").to_owned()),
    }
}

pub fn state() -> Result<Report, String> {
    ask("state").map(|r| Report::parse(&r))
}

pub fn list() -> Result<Report, String> {
    ask("list").map(|r| Report::parse(&r))
}

/// Con contraseña solo si hace falta una nueva; la guardada la pone el servicio.
pub fn connect(ssid: &[u8], password: Option<&str>) -> Result<(), String> {
    let password = password.map(|p| format!(" {}", hex(p.as_bytes()))).unwrap_or_default();
    ask(&format!("connect {}{password}", hex(ssid))).map(drop)
}

pub fn forget(ssid: &[u8]) -> Result<(), String> {
    ask(&format!("forget {}", hex(ssid))).map(drop)
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    ask(if on { "on" } else { "off" }).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_survives_the_trip_with_any_name() {
        let report = Report {
            adapter: true,
            enabled: true,
            scanning: true,
            link: Link::Connected,
            ssid: "Casa de Ñoño 🏠\n=x".into(),
            signal: 71,
            failure: Some((Failure::Password, vec![0xff, 0])),
            networks: vec![
                Network { ssid: b"a b".to_vec(), signal: 71, security: Security::Password, saved: true, active: true },
                Network { ssid: vec![0xff, 0x0a], signal: 9, security: Security::Unsupported, saved: false, active: false },
            ],
            ..Report::default()
        };
        assert_eq!(Report::parse(&report.render()), report);
        assert_eq!(name(&[0x41, 0x0a, 0xff]), "A\u{fffd}\u{fffd}");
    }

    #[test]
    fn hex_rejects_what_it_did_not_write() {
        assert_eq!(unhex("0aFF"), Some(vec![10, 255]));
        assert!(unhex("0").is_none() && unhex("zz").is_none() && unhex("+1").is_none() && unhex("ñ").is_none());
    }
}
