//! Interfaz `org.freedesktop.impl.portal.Access` conectada a `cairn-settingsd::auth`.

use std::collections::HashMap;
use std::path::PathBuf;

use cairn_settingsd::auth::{AuthPolicy, Capability, PeerIdentity};
use cairn_settingsd::client::SettingsClient;
use zbus::{ObjectPath, OwnedVariant, Variant, interface};

pub struct AccessPortal {
    pub policy: AuthPolicy,
    pub peer: PeerIdentity,
    pub settingsd_socket: Option<PathBuf>,
}

impl AccessPortal {
    pub fn new(policy: AuthPolicy, peer: PeerIdentity, settingsd_socket: Option<PathBuf>) -> Self {
        Self {
            policy,
            peer,
            settingsd_socket,
        }
    }

    fn map_capability(resource: &str) -> Capability {
        match resource {
            "network" => Capability::NetworkManage,
            "audio" => Capability::AudioControl,
            "bluetooth" => Capability::BluetoothManage,
            "power" => Capability::PowerSuspend,
            "storage" => Capability::StorageMount,
            _ => Capability::ReadStatus,
        }
    }
}

#[interface(name = "org.freedesktop.impl.portal.Access")]
impl AccessPortal {
    #[allow(clippy::too_many_arguments)]
    fn access_dialog(
        &self,
        _handle: ObjectPath<'_>,
        app_id: &str,
        _parent_window: &str,
        _title: &str,
        _subtitle: &str,
        _body: &str,
        options: HashMap<String, Variant<'_>>,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        let resource = options
            .get("resource")
            .and_then(|v| v.downcast_ref::<&str>().ok())
            .unwrap_or("read");
        let cap = Self::map_capability(resource);

        let mut results = HashMap::new();
        results.insert(
            String::from("app_id"),
            OwnedVariant::try_from(Variant::from(app_id)).unwrap(),
        );
        results.insert(
            String::from("capability"),
            OwnedVariant::try_from(Variant::from(cap.as_str())).unwrap(),
        );

        // Si hay socket de cairn-settingsd configurado, comprobamos disponibilidad.
        if let Some(sock) = &self.settingsd_socket
            && let Ok(mut client) = SettingsClient::connect(sock)
            && let Ok(pong) = client.call("ping", None)
        {
            results.insert(
                String::from("settingsd"),
                OwnedVariant::try_from(Variant::from(pong)).unwrap(),
            );
        }

        match self.policy.authorize(&self.peer, cap) {
            Ok(()) => {
                results.insert(
                    String::from("granted"),
                    OwnedVariant::from(true),
                );
                (0, results)
            }
            Err(reason) => {
                results.insert(
                    String::from("granted"),
                    OwnedVariant::from(false),
                );
                results.insert(
                    String::from("reason"),
                    OwnedVariant::try_from(Variant::from(reason)).unwrap(),
                );
                (2, results)
            }
        }
    }
}
