//! Modelo de autorización explícito por usuario y grupo para `cairn-settingsd`.
//!
//! La sesión normal del escritorio se ejecuta sin `root`; las operaciones privilegiadas se
//! conceden únicamente a grupos concretos declarados en `AuthPolicy`.

/// Capacidades controladas por `cairn-settingsd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    ReadStatus,
    AudioControl,
    NetworkManage,
    BluetoothManage,
    PowerSuspend,
    PowerShutdown,
    StorageMount,
}

impl Capability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadStatus => "read-status",
            Self::AudioControl => "audio-control",
            Self::NetworkManage => "network-manage",
            Self::BluetoothManage => "bluetooth-manage",
            Self::PowerSuspend => "power-suspend",
            Self::PowerShutdown => "power-shutdown",
            Self::StorageMount => "storage-mount",
        }
    }
}

/// Identidad del cliente conectado al socket Unix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerIdentity {
    pub uid: u32,
    pub gid: u32,
    pub groups: Vec<String>,
}

impl PeerIdentity {
    pub fn has_group(&self, name: &str) -> bool {
        self.groups.iter().any(|g| g == name)
    }

    /// Identidad típica de un usuario de escritorio sin root.
    pub fn desktop_user(uid: u32, gid: u32) -> Self {
        Self {
            uid,
            gid,
            groups: vec![
                String::from("seat"),
                String::from("audio"),
                String::from("netdev"),
                String::from("bluetooth"),
                String::from("power"),
                String::from("storage"),
            ],
        }
    }
}

/// Política explícita de autorización por grupos.
#[derive(Debug, Clone)]
pub struct AuthPolicy {
    pub allow_root: bool,
    pub admin_group: String,
    pub session_group: String,
    pub audio_group: String,
    pub network_group: String,
    pub bluetooth_group: String,
    pub power_group: String,
    pub storage_group: String,
}

impl Default for AuthPolicy {
    fn default() -> Self {
        Self {
            allow_root: true,
            admin_group: String::from("wheel"),
            session_group: String::from("seat"),
            audio_group: String::from("audio"),
            network_group: String::from("netdev"),
            bluetooth_group: String::from("bluetooth"),
            power_group: String::from("power"),
            storage_group: String::from("storage"),
        }
    }
}

impl AuthPolicy {
    pub fn authorize(&self, peer: &PeerIdentity, cap: Capability) -> Result<(), String> {
        if self.allow_root && peer.uid == 0 {
            return Ok(());
        }
        if peer.has_group(&self.admin_group) {
            return Ok(());
        }
        let allowed = match cap {
            Capability::ReadStatus => peer.has_group(&self.session_group),
            Capability::AudioControl => {
                peer.has_group(&self.audio_group) || peer.has_group(&self.session_group)
            }
            Capability::NetworkManage => peer.has_group(&self.network_group),
            Capability::BluetoothManage => peer.has_group(&self.bluetooth_group),
            Capability::PowerSuspend => {
                peer.has_group(&self.power_group) || peer.has_group(&self.session_group)
            }
            Capability::PowerShutdown => peer.has_group(&self.power_group),
            Capability::StorageMount => peer.has_group(&self.storage_group),
        };
        if allowed {
            Ok(())
        } else {
            Err(format!(
                "uid {} sin autorización para '{}'",
                peer.uid,
                cap.as_str()
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_user_has_everyday_permissions_without_root() {
        let policy = AuthPolicy::default();
        let user = PeerIdentity::desktop_user(1000, 1000);
        for cap in [
            Capability::ReadStatus,
            Capability::AudioControl,
            Capability::NetworkManage,
            Capability::BluetoothManage,
            Capability::PowerSuspend,
            Capability::StorageMount,
        ] {
            assert!(policy.authorize(&user, cap).is_ok());
        }
    }

    #[test]
    fn restricted_user_is_denied_privileged_changes() {
        let policy = AuthPolicy::default();
        let guest = PeerIdentity {
            uid: 1001,
            gid: 1001,
            groups: vec![String::from("seat")],
        };
        assert!(policy.authorize(&guest, Capability::ReadStatus).is_ok());
        assert!(policy.authorize(&guest, Capability::AudioControl).is_ok());
        assert!(policy.authorize(&guest, Capability::NetworkManage).is_err());
        assert!(policy.authorize(&guest, Capability::BluetoothManage).is_err());
        assert!(policy.authorize(&guest, Capability::StorageMount).is_err());
        assert!(policy.authorize(&guest, Capability::PowerShutdown).is_err());
    }
}
