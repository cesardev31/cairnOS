//! Backends simulados deterministas para pruebas en macOS y desarrollo sin hardware.

use super::{
    AudioBackend, AudioStatus, BluetoothBackend, BluetoothDevice, BluetoothStatus, NetworkBackend,
    NetworkInterface, NetworkStatus, PowerBackend, PowerProfile, PowerStatus, StorageBackend,
    StorageDevice,
};

pub struct MockNetwork {
    status: NetworkStatus,
}

impl Default for MockNetwork {
    fn default() -> Self {
        Self {
            status: NetworkStatus {
                wifi_enabled: true,
                interfaces: vec![
                    NetworkInterface {
                        name: String::from("wlan0"),
                        kind: String::from("wifi"),
                        connected: true,
                        ssid: Some(String::from("CairnLab")),
                    },
                    NetworkInterface {
                        name: String::from("eth0"),
                        kind: String::from("ethernet"),
                        connected: false,
                        ssid: None,
                    },
                ],
            },
        }
    }
}

impl NetworkBackend for MockNetwork {
    fn status(&self) -> Result<NetworkStatus, String> {
        Ok(self.status.clone())
    }

    fn set_wifi_enabled(&mut self, enabled: bool) -> Result<NetworkStatus, String> {
        self.status.wifi_enabled = enabled;
        if !enabled {
            for iface in &mut self.status.interfaces {
                if iface.kind == "wifi" {
                    iface.connected = false;
                    iface.ssid = None;
                }
            }
        }
        Ok(self.status.clone())
    }

    fn connect_wifi(&mut self, ssid: &str) -> Result<NetworkStatus, String> {
        self.status.wifi_enabled = true;
        if let Some(iface) = self.status.interfaces.iter_mut().find(|i| i.kind == "wifi") {
            iface.connected = true;
            iface.ssid = Some(ssid.to_owned());
        }
        Ok(self.status.clone())
    }
}

pub struct MockAudio {
    status: AudioStatus,
}

impl Default for MockAudio {
    fn default() -> Self {
        Self {
            status: AudioStatus {
                sink_name: String::from("Altavoces integrados"),
                volume_pct: 65,
                muted: false,
            },
        }
    }
}

impl AudioBackend for MockAudio {
    fn status(&self) -> Result<AudioStatus, String> {
        Ok(self.status.clone())
    }

    fn set_volume(&mut self, volume_pct: u8) -> Result<AudioStatus, String> {
        self.status.volume_pct = volume_pct.min(100);
        Ok(self.status.clone())
    }

    fn set_muted(&mut self, muted: bool) -> Result<AudioStatus, String> {
        self.status.muted = muted;
        Ok(self.status.clone())
    }
}

pub struct MockBluetooth {
    status: BluetoothStatus,
}

impl Default for MockBluetooth {
    fn default() -> Self {
        Self {
            status: BluetoothStatus {
                powered: true,
                devices: vec![BluetoothDevice {
                    address: String::from("AA:BB:CC:11:22:33"),
                    name: String::from("Auriculares Cairn"),
                    connected: false,
                }],
            },
        }
    }
}

impl BluetoothBackend for MockBluetooth {
    fn status(&self) -> Result<BluetoothStatus, String> {
        Ok(self.status.clone())
    }

    fn set_powered(&mut self, powered: bool) -> Result<BluetoothStatus, String> {
        self.status.powered = powered;
        if !powered {
            for dev in &mut self.status.devices {
                dev.connected = false;
            }
        }
        Ok(self.status.clone())
    }

    fn connect_device(&mut self, address: &str) -> Result<BluetoothStatus, String> {
        self.status.powered = true;
        let dev = self
            .status
            .devices
            .iter_mut()
            .find(|d| d.address == address)
            .ok_or_else(|| format!("dispositivo Bluetooth no encontrado: {address}"))?;
        dev.connected = true;
        Ok(self.status.clone())
    }
}

pub struct MockPower {
    status: PowerStatus,
}

impl Default for MockPower {
    fn default() -> Self {
        Self {
            status: PowerStatus {
                on_battery: true,
                battery_pct: Some(82),
                profile: PowerProfile::Balanced,
                suspended_count: 0,
            },
        }
    }
}

impl PowerBackend for MockPower {
    fn status(&self) -> Result<PowerStatus, String> {
        Ok(self.status.clone())
    }

    fn set_profile(&mut self, profile: PowerProfile) -> Result<PowerStatus, String> {
        self.status.profile = profile;
        Ok(self.status.clone())
    }

    fn suspend(&mut self) -> Result<PowerStatus, String> {
        self.status.suspended_count += 1;
        Ok(self.status.clone())
    }
}

pub struct MockStorage {
    devices: Vec<StorageDevice>,
}

impl Default for MockStorage {
    fn default() -> Self {
        Self {
            devices: vec![
                StorageDevice {
                    id: String::from("UUID-CAIRN-ROOT"),
                    label: String::from("CairnOS"),
                    mount_point: Some(String::from("/")),
                    removable: false,
                },
                StorageDevice {
                    id: String::from("UUID-USB-BACKUP"),
                    label: String::from("Respaldo USB"),
                    mount_point: None,
                    removable: true,
                },
            ],
        }
    }
}

impl StorageBackend for MockStorage {
    fn list_devices(&self) -> Result<Vec<StorageDevice>, String> {
        Ok(self.devices.clone())
    }

    fn mount(&mut self, id: &str) -> Result<StorageDevice, String> {
        let dev = self
            .devices
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| format!("volumen no encontrado: {id}"))?;
        if dev.mount_point.is_none() {
            dev.mount_point = Some(format!("/run/media/cairn/{}", dev.id));
        }
        Ok(dev.clone())
    }

    fn unmount(&mut self, id: &str) -> Result<StorageDevice, String> {
        let dev = self
            .devices
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| format!("volumen no encontrado: {id}"))?;
        if !dev.removable {
            return Err(format!("el volumen del sistema '{}' no es desmontable", dev.id));
        }
        dev.mount_point = None;
        Ok(dev.clone())
    }
}
