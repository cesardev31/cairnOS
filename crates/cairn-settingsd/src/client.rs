//! Cliente síncrono para conectar `cairn-shell` al socket Unix de `cairn-settingsd`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::protocol::{Request, Response};

pub struct SettingsClient {
    stream: UnixStream,
    next_id: u64,
}

impl SettingsClient {
    pub fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path).map_err(|err| {
            format!(
                "no se pudo conectar al socket de cairn-settingsd ({}): {err}",
                socket_path.display()
            )
        })?;
        Ok(Self { stream, next_id: 1 })
    }

    pub fn call(&mut self, verb: &str, arg: Option<&str>) -> Result<String, String> {
        let id = self.next_id;
        self.next_id += 1;
        let req = Request {
            id,
            verb: verb.to_owned(),
            arg: arg.map(str::to_owned),
        };
        self.stream
            .write_all(req.encode().as_bytes())
            .map_err(|err| format!("error enviando petición: {err}"))?;
        self.stream
            .flush()
            .map_err(|err| format!("error vaciando socket: {err}"))?;

        let mut line = String::new();
        let mut reader = BufReader::new(&self.stream);
        reader
            .read_line(&mut line)
            .map_err(|err| format!("error leyendo respuesta: {err}"))?;
        match Response::parse(&line)? {
            Response::Ok { payload, .. } => Ok(payload),
            Response::Err { code, message, .. } => Err(format!("{code}: {message}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::auth::{AuthPolicy, PeerIdentity};
    use crate::backends::BackendSet;
    use crate::server::SettingsService;

    #[test]
    fn unix_socket_ipc_roundtrip_and_authorization() {
        let sock = std::env::temp_dir().join(format!(
            "cairn-settingsd-ipc-test-{}.sock",
            std::process::id()
        ));
        let sock_server = sock.clone();

        let handle = thread::spawn(move || {
            let mut service = SettingsService::new(AuthPolicy::default(), BackendSet::mock());
            service
                .bind_and_serve(&sock_server, PeerIdentity::desktop_user(1000, 1000), Some(1))
                .expect("servidor debe aceptar 1 conexión");
        });

        // Esperar brevemente a que el socket esté creado.
        for _ in 0..50 {
            if sock.exists() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }

        let mut client = SettingsClient::connect(&sock).expect("cliente debe conectar");
        assert_eq!(client.call("ping", None).unwrap(), "pong");
        assert!(client.call("audio.set_volume", Some("80")).unwrap().contains("volume=80"));
        assert!(client.call("network.connect_wifi", Some("CasaCairn")).unwrap().contains("ssid=CasaCairn"));
        assert!(client.call("storage.mount", Some("UUID-USB-BACKUP")).unwrap().contains("/run/media/cairn/UUID-USB-BACKUP"));
        assert!(client.call("storage.unmount", Some("UUID-CAIRN-ROOT")).is_err());
        drop(client);

        handle.join().unwrap();
        let _ = std::fs::remove_file(&sock);
    }
}
