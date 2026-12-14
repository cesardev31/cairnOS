//! Servidor sobre socket Unix con despacho autorizado hacia los backends.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use crate::auth::{AuthPolicy, Capability, PeerIdentity};
use crate::backends::{BackendSet, PowerProfile};
use crate::protocol::{Request, Response};

pub struct SettingsService {
    pub policy: AuthPolicy,
    pub backends: BackendSet,
}

impl SettingsService {
    pub fn new(policy: AuthPolicy, backends: BackendSet) -> Self {
        Self { policy, backends }
    }

    pub fn handle_request(&mut self, peer: &PeerIdentity, req: Request) -> Response {
        let id = req.id;
        let result = self.dispatch(peer, &req.verb, req.arg.as_deref());
        match result {
            Ok(payload) => Response::Ok { id, payload },
            Err((code, message)) => Response::Err {
                id,
                code: code.to_owned(),
                message,
            },
        }
    }

    fn require(&self, peer: &PeerIdentity, cap: Capability) -> Result<(), (&'static str, String)> {
        self.policy
            .authorize(peer, cap)
            .map_err(|msg| ("forbidden", msg))
    }

    fn dispatch(
        &mut self,
        peer: &PeerIdentity,
        verb: &str,
        arg: Option<&str>,
    ) -> Result<String, (&'static str, String)> {
        match verb {
            "ping" => {
                self.require(peer, Capability::ReadStatus)?;
                Ok(String::from("pong"))
            }
            "network.status" => {
                self.require(peer, Capability::ReadStatus)?;
                let st = self.backends.network.status().map_err(|e| ("backend", e))?;
                let first = st
                    .interfaces
                    .first()
                    .map(|i| {
                        format!(
                            "{}:{}:{}",
                            i.name,
                            if i.connected { "up" } else { "down" },
                            i.ssid.as_deref().unwrap_or("-")
                        )
                    })
                    .unwrap_or_else(|| String::from("none"));
                Ok(format!("wifi={} iface={first}", st.wifi_enabled))
            }
            "network.set_wifi" => {
                self.require(peer, Capability::NetworkManage)?;
                let enabled = parse_bool(arg)?;
                let st = self
                    .backends
                    .network
                    .set_wifi_enabled(enabled)
                    .map_err(|e| ("backend", e))?;
                Ok(format!("wifi={}", st.wifi_enabled))
            }
            "network.connect_wifi" => {
                self.require(peer, Capability::NetworkManage)?;
                let ssid = arg.filter(|s| !s.is_empty()).ok_or(("bad_arg", String::from("falta SSID")))?;
                let st = self
                    .backends
                    .network
                    .connect_wifi(ssid)
                    .map_err(|e| ("backend", e))?;
                Ok(format!("wifi={} ssid={ssid}", st.wifi_enabled))
            }
            "audio.status" => {
                self.require(peer, Capability::ReadStatus)?;
                let st = self.backends.audio.status().map_err(|e| ("backend", e))?;
                Ok(format!("volume={} muted={} sink={}", st.volume_pct, st.muted, st.sink_name))
            }
            "audio.set_volume" => {
                self.require(peer, Capability::AudioControl)?;
                let vol: u8 = arg
                    .ok_or(("bad_arg", String::from("falta volumen")))?
                    .parse()
                    .map_err(|_| ("bad_arg", String::from("volumen debe ser 0..=100")))?;
                let st = self.backends.audio.set_volume(vol).map_err(|e| ("backend", e))?;
                Ok(format!("volume={} muted={}", st.volume_pct, st.muted))
            }
            "audio.set_muted" => {
                self.require(peer, Capability::AudioControl)?;
                let muted = parse_bool(arg)?;
                let st = self.backends.audio.set_muted(muted).map_err(|e| ("backend", e))?;
                Ok(format!("volume={} muted={}", st.volume_pct, st.muted))
            }
            "bluetooth.status" => {
                self.require(peer, Capability::ReadStatus)?;
                let st = self.backends.bluetooth.status().map_err(|e| ("backend", e))?;
                Ok(format!("powered={} devices={}", st.powered, st.devices.len()))
            }
            "bluetooth.set_powered" => {
                self.require(peer, Capability::BluetoothManage)?;
                let powered = parse_bool(arg)?;
                let st = self
                    .backends
                    .bluetooth
                    .set_powered(powered)
                    .map_err(|e| ("backend", e))?;
                Ok(format!("powered={}", st.powered))
            }
            "power.status" => {
                self.require(peer, Capability::ReadStatus)?;
                let st = self.backends.power.status().map_err(|e| ("backend", e))?;
                Ok(format!(
                    "battery={} on_battery={} profile={}",
                    st.battery_pct.map(|v| v.to_string()).unwrap_or_else(|| String::from("none")),
                    st.on_battery,
                    st.profile.as_str()
                ))
            }
            "power.set_profile" => {
                self.require(peer, Capability::PowerSuspend)?;
                let raw = arg.ok_or(("bad_arg", String::from("falta perfil")))?;
                let profile = PowerProfile::parse(raw).map_err(|e| ("bad_arg", e))?;
                let st = self.backends.power.set_profile(profile).map_err(|e| ("backend", e))?;
                Ok(format!("profile={}", st.profile.as_str()))
            }
            "power.suspend" => {
                self.require(peer, Capability::PowerSuspend)?;
                let st = self.backends.power.suspend().map_err(|e| ("backend", e))?;
                Ok(format!("suspended_count={}", st.suspended_count))
            }
            "storage.list" => {
                self.require(peer, Capability::ReadStatus)?;
                let devs = self.backends.storage.list_devices().map_err(|e| ("backend", e))?;
                let summary: Vec<String> = devs
                    .iter()
                    .map(|d| format!("{}={}", d.id, d.mount_point.as_deref().unwrap_or("unmounted")))
                    .collect();
                Ok(summary.join(","))
            }
            "storage.mount" => {
                self.require(peer, Capability::StorageMount)?;
                let dev_id = arg.ok_or(("bad_arg", String::from("falta id de volumen")))?;
                let dev = self.backends.storage.mount(dev_id).map_err(|e| ("backend", e))?;
                Ok(format!("mounted={}", dev.mount_point.unwrap_or_default()))
            }
            "storage.unmount" => {
                self.require(peer, Capability::StorageMount)?;
                let dev_id = arg.ok_or(("bad_arg", String::from("falta id de volumen")))?;
                let dev = self.backends.storage.unmount(dev_id).map_err(|e| ("backend", e))?;
                Ok(format!("unmounted={}", dev.id))
            }
            other => Err(("unknown_verb", format!("comando desconocido: '{other}'"))),
        }
    }

    /// Atiende una conexión `UnixStream` línea a línea aplicando las credenciales `peer`.
    pub fn serve_stream(&mut self, mut stream: UnixStream, peer: &PeerIdentity) -> std::io::Result<()> {
        let reader = BufReader::new(stream.try_clone()?);
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let response = match Request::parse(&line) {
                Ok(req) => self.handle_request(peer, req),
                Err(message) => Response::Err {
                    id: 0,
                    code: String::from("bad_request"),
                    message,
                },
            };
            stream.write_all(response.encode().as_bytes())?;
            stream.flush()?;
        }
        Ok(())
    }

    /// Escucha en un socket Unix local.
    pub fn bind_and_serve(
        &mut self,
        socket_path: &Path,
        peer_for_connection: PeerIdentity,
        max_connections: Option<usize>,
    ) -> std::io::Result<()> {
        if let Some(parent) = socket_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(socket_path);
        let listener = UnixListener::bind(socket_path)?;

        for (idx, incoming) in listener.incoming().enumerate() {
            let stream = incoming?;
            let _ = self.serve_stream(stream, &peer_for_connection);
            if let Some(limit) = max_connections
                && idx + 1 >= limit
            {
                break;
            }
        }
        Ok(())
    }
}

fn parse_bool(arg: Option<&str>) -> Result<bool, (&'static str, String)> {
    match arg {
        Some("true" | "1" | "on") => Ok(true),
        Some("false" | "0" | "off") => Ok(false),
        other => Err(("bad_arg", format!("valor booleano inválido: {other:?}"))),
    }
}
