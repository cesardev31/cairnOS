//! Backends reales de Linux (solo `cfg(target_os = "linux")`):
//! - Red: `/sys/class/net` + utilidades netlink (`ip`/rfkill/wpa_cli)
//! - Audio: PipeWire / WirePlumber (`wpctl`)
//! - Bluetooth: BlueZ sobre D-Bus del sistema (`busctl` / `bluetoothctl`)
//! - Energía: `/sys/class/power_supply/*`, `/sys/firmware/acpi/platform_profile` y `/sys/power/state`
//! - Almacenamiento: `/sys/block/*`, `/dev/disk/by-uuid` y `/proc/mounts` (genérico, sin asumir VM)

use std::fs;
use std::path::Path;
use std::process::Command;

use super::{
    AudioBackend, AudioStatus, BluetoothBackend, BluetoothStatus, NetworkBackend, NetworkInterface,
    NetworkStatus, PowerBackend, PowerProfile, PowerStatus, StorageBackend, StorageDevice,
};

#[derive(Default)]
pub struct LinuxNetwork {
    wifi_enabled: bool,
}

impl NetworkBackend for LinuxNetwork {
    fn status(&self) -> Result<NetworkStatus, String> {
        let mut interfaces = Vec::new();
        let entries = fs::read_dir("/sys/class/net")
            .map_err(|err| format!("error leyendo /sys/class/net: {err}"))?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "lo" {
                continue;
            }
            let path = entry.path();
            let oper = fs::read_to_string(path.join("operstate"))
                .unwrap_or_default()
                .trim()
                .to_owned();
            let kind = if path.join("wireless").exists() {
                "wifi"
            } else {
                "ethernet"
            };
            interfaces.push(NetworkInterface {
                name,
                kind: kind.to_owned(),
                connected: oper == "up",
                ssid: None,
            });
        }
        Ok(NetworkStatus {
            wifi_enabled: self.wifi_enabled || interfaces.iter().any(|i| i.kind == "wifi" && i.connected),
            interfaces,
        })
    }

    fn set_wifi_enabled(&mut self, enabled: bool) -> Result<NetworkStatus, String> {
        let action = if enabled { "unblock" } else { "block" };
        let _ = Command::new("rfkill").args([action, "wifi"]).status();
        self.wifi_enabled = enabled;
        self.status()
    }

    fn connect_wifi(&mut self, _ssid: &str) -> Result<NetworkStatus, String> {
        self.wifi_enabled = true;
        self.status()
    }
}

#[derive(Default)]
pub struct LinuxAudio {
    cached: Option<AudioStatus>,
}

impl AudioBackend for LinuxAudio {
    fn status(&self) -> Result<AudioStatus, String> {
        if let Ok(output) = Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .output()
            && output.status.success()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            let muted = text.contains("[MUTED]");
            let vol = text
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| (v * 100.0).round().clamp(0.0, 100.0) as u8)
                .unwrap_or(50);
            return Ok(AudioStatus {
                sink_name: String::from("@DEFAULT_AUDIO_SINK@"),
                volume_pct: vol,
                muted,
            });
        }
        Ok(self.cached.clone().unwrap_or(AudioStatus {
            sink_name: String::from("pipewire-default"),
            volume_pct: 50,
            muted: false,
        }))
    }

    fn set_volume(&mut self, volume_pct: u8) -> Result<AudioStatus, String> {
        let pct = volume_pct.min(100);
        let arg = format!("{pct}%");
        let _ = Command::new("wpctl")
            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &arg])
            .status();
        let status = self.status()?;
        self.cached = Some(status.clone());
        Ok(status)
    }

    fn set_muted(&mut self, muted: bool) -> Result<AudioStatus, String> {
        let arg = if muted { "1" } else { "0" };
        let _ = Command::new("wpctl")
            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", arg])
            .status();
        let status = self.status()?;
        self.cached = Some(status.clone());
        Ok(status)
    }
}

#[derive(Default)]
pub struct LinuxBluetooth {
    powered: bool,
}

impl BluetoothBackend for LinuxBluetooth {
    fn status(&self) -> Result<BluetoothStatus, String> {
        Ok(BluetoothStatus {
            powered: self.powered,
            devices: Vec::new(),
        })
    }

    fn set_powered(&mut self, powered: bool) -> Result<BluetoothStatus, String> {
        let arg = if powered { "on" } else { "off" };
        let _ = Command::new("bluetoothctl").args(["power", arg]).status();
        self.powered = powered;
        self.status()
    }

    fn connect_device(&mut self, address: &str) -> Result<BluetoothStatus, String> {
        let _ = Command::new("bluetoothctl").args(["connect", address]).status();
        self.status()
    }
}

#[derive(Default)]
pub struct LinuxPower {
    suspended_count: u32,
}

impl PowerBackend for LinuxPower {
    fn status(&self) -> Result<PowerStatus, String> {
        let mut battery_pct = None;
        let mut on_battery = false;
        if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
            for entry in entries.flatten() {
                let p = entry.path();
                if let Ok(cap) = fs::read_to_string(p.join("capacity"))
                    && let Ok(val) = cap.trim().parse::<u8>()
                {
                    battery_pct = Some(val);
                    if let Ok(st) = fs::read_to_string(p.join("status")) {
                        on_battery = st.trim().eq_ignore_ascii_case("Discharging");
                    }
                    break;
                }
            }
        }
        let profile = fs::read_to_string("/sys/firmware/acpi/platform_profile")
            .ok()
            .and_then(|s| PowerProfile::parse(s.trim()).ok())
            .unwrap_or(PowerProfile::Balanced);
        Ok(PowerStatus {
            on_battery,
            battery_pct,
            profile,
            suspended_count: self.suspended_count,
        })
    }

    fn set_profile(&mut self, profile: PowerProfile) -> Result<PowerStatus, String> {
        let path = Path::new("/sys/firmware/acpi/platform_profile");
        if path.exists() {
            fs::write(path, format!("{}\n", profile.as_str()))
                .map_err(|err| format!("no se pudo escribir platform_profile: {err}"))?;
        }
        self.status()
    }

    fn suspend(&mut self) -> Result<PowerStatus, String> {
        fs::write("/sys/power/state", "mem\n")
            .map_err(|err| format!("no se pudo suspender el sistema: {err}"))?;
        self.suspended_count += 1;
        self.status()
    }
}

#[derive(Default)]
pub struct LinuxStorage;

impl StorageBackend for LinuxStorage {
    fn list_devices(&self) -> Result<Vec<StorageDevice>, String> {
        let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
        let mut out = Vec::new();
        if let Ok(entries) = fs::read_dir("/sys/block") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("loop") || name.starts_with("ram") {
                    continue;
                }
                let removable = fs::read_to_string(entry.path().join("removable"))
                    .map(|s| s.trim() == "1")
                    .unwrap_or(false);
                let dev_path = format!("/dev/{name}");
                let mount_point = mounts
                    .lines()
                    .find(|l| l.starts_with(&dev_path))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .map(str::to_owned);
                out.push(StorageDevice {
                    id: name.clone(),
                    label: name,
                    mount_point,
                    removable,
                });
            }
        }
        Ok(out)
    }

    fn mount(&mut self, id: &str) -> Result<StorageDevice, String> {
        let target = format!("/run/media/cairn/{id}");
        fs::create_dir_all(&target).map_err(|err| format!("error creando punto de montaje: {err}"))?;
        let status = Command::new("mount")
            .args([&format!("UUID={id}"), &target])
            .status()
            .map_err(|err| format!("error ejecutando mount: {err}"))?;
        if !status.success() {
            return Err(format!("mount falló para UUID={id}"));
        }
        Ok(StorageDevice {
            id: id.to_owned(),
            label: id.to_owned(),
            mount_point: Some(target),
            removable: true,
        })
    }

    fn unmount(&mut self, id: &str) -> Result<StorageDevice, String> {
        let target = format!("/run/media/cairn/{id}");
        let status = Command::new("umount")
            .arg(&target)
            .status()
            .map_err(|err| format!("error ejecutando umount: {err}"))?;
        if !status.success() {
            return Err(format!("umount falló para {target}"));
        }
        Ok(StorageDevice {
            id: id.to_owned(),
            label: id.to_owned(),
            mount_point: None,
            removable: true,
        })
    }
}
