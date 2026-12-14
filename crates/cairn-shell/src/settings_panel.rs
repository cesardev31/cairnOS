//! Panel de ajustes conectado a la API local de `cairn-settingsd` por socket Unix.

use std::path::Path;

use cairn_settingsd::client::SettingsClient;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Network,
    Audio,
    Bluetooth,
    Power,
    Storage,
}

/// Estado sincronizado del panel de ajustes de CairnOS.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SettingsSnapshot {
    pub network_raw: String,
    pub audio_raw: String,
    pub bluetooth_raw: String,
    pub power_raw: String,
    pub storage_raw: String,
}

pub struct SettingsPanel {
    pub active_section: SettingsSection,
    pub snapshot: SettingsSnapshot,
    client: SettingsClient,
}

impl SettingsPanel {
    pub fn connect(socket_path: &Path) -> Result<Self, String> {
        let client = SettingsClient::connect(socket_path)?;
        let mut panel = Self {
            active_section: SettingsSection::Network,
            snapshot: SettingsSnapshot::default(),
            client,
        };
        panel.refresh()?;
        Ok(panel)
    }

    pub fn refresh(&mut self) -> Result<&SettingsSnapshot, String> {
        self.snapshot.network_raw = self.client.call("network.status", None)?;
        self.snapshot.audio_raw = self.client.call("audio.status", None)?;
        self.snapshot.bluetooth_raw = self.client.call("bluetooth.status", None)?;
        self.snapshot.power_raw = self.client.call("power.status", None)?;
        self.snapshot.storage_raw = self.client.call("storage.list", None)?;
        Ok(&self.snapshot)
    }

    pub fn set_wifi(&mut self, enabled: bool) -> Result<String, String> {
        let out = self
            .client
            .call("network.set_wifi", Some(if enabled { "true" } else { "false" }))?;
        self.snapshot.network_raw = self.client.call("network.status", None)?;
        Ok(out)
    }

    pub fn connect_wifi(&mut self, ssid: &str) -> Result<String, String> {
        let out = self.client.call("network.connect_wifi", Some(ssid))?;
        self.snapshot.network_raw = self.client.call("network.status", None)?;
        Ok(out)
    }

    pub fn set_volume(&mut self, volume_pct: u8) -> Result<String, String> {
        let out = self
            .client
            .call("audio.set_volume", Some(&volume_pct.to_string()))?;
        self.snapshot.audio_raw = self.client.call("audio.status", None)?;
        Ok(out)
    }

    pub fn set_muted(&mut self, muted: bool) -> Result<String, String> {
        let out = self
            .client
            .call("audio.set_muted", Some(if muted { "true" } else { "false" }))?;
        self.snapshot.audio_raw = self.client.call("audio.status", None)?;
        Ok(out)
    }

    pub fn set_bluetooth(&mut self, powered: bool) -> Result<String, String> {
        let out = self
            .client
            .call("bluetooth.set_powered", Some(if powered { "true" } else { "false" }))?;
        self.snapshot.bluetooth_raw = self.client.call("bluetooth.status", None)?;
        Ok(out)
    }

    pub fn set_power_profile(&mut self, profile: &str) -> Result<String, String> {
        let out = self.client.call("power.set_profile", Some(profile))?;
        self.snapshot.power_raw = self.client.call("power.status", None)?;
        Ok(out)
    }

    pub fn mount_volume(&mut self, id: &str) -> Result<String, String> {
        let out = self.client.call("storage.mount", Some(id))?;
        self.snapshot.storage_raw = self.client.call("storage.list", None)?;
        Ok(out)
    }

    pub fn unmount_volume(&mut self, id: &str) -> Result<String, String> {
        let out = self.client.call("storage.unmount", Some(id))?;
        self.snapshot.storage_raw = self.client.call("storage.list", None)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use cairn_settingsd::auth::{AuthPolicy, PeerIdentity};
    use cairn_settingsd::backends::BackendSet;
    use cairn_settingsd::server::SettingsService;

    use super::*;

    #[test]
    fn settings_panel_controls_all_subsystems_over_unix_socket() {
        let sock = std::env::temp_dir().join(format!(
            "cairn-shell-settings-test-{}.sock",
            std::process::id()
        ));
        let sock_srv = sock.clone();
        let server_thread = thread::spawn(move || {
            let mut srv = SettingsService::new(AuthPolicy::default(), BackendSet::mock());
            srv.bind_and_serve(&sock_srv, PeerIdentity::desktop_user(1000, 1000), Some(1))
                .expect("settingsd debe atender la sesión");
        });

        for _ in 0..50 {
            if sock.exists() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }

        let mut panel = SettingsPanel::connect(&sock).expect("panel debe conectar");
        assert!(panel.snapshot.audio_raw.contains("volume=65"));
        assert!(panel.set_volume(90).unwrap().contains("volume=90"));
        assert!(panel.set_bluetooth(false).unwrap().contains("powered=false"));
        assert!(panel.set_power_profile("power-saver").unwrap().contains("power-saver"));
        assert!(panel.mount_volume("UUID-USB-BACKUP").unwrap().contains("/run/media/cairn/UUID-USB-BACKUP"));
        assert!(panel.unmount_volume("UUID-USB-BACKUP").unwrap().contains("unmounted=UUID-USB-BACKUP"));
        drop(panel);

        server_thread.join().unwrap();
        let _ = std::fs::remove_file(&sock);
    }
}
