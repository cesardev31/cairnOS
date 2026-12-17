//! Ajustes → Energía: lo que el equipo tiene (batería, tapa, perfiles,
//! suspensión). Lo que no tiene no se enseña. Los tiempos y acciones se guardan
//! en `desktop.conf` y los aplica el compositor; el perfil, `cairn-power`.
use crate::controls::{Battery, Profile};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Energy {
    pub battery: Option<Battery>,
    /// El equipo tiene tapa (un portátil).
    pub lid: bool,
    /// Perfiles que admite el firmware o el procesador.
    pub profiles: Vec<Profile>,
    pub profile: Option<Profile>,
    pub can_suspend: bool,
}

impl Energy {
    pub fn read() -> Self {
        let reply = ask("state").unwrap_or_default();
        let value = |key: &str| reply.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        let find = |id: &str| Profile::ALL.into_iter().find(|p| p.id() == id);
        let profiles: Vec<Profile> = value("profiles").unwrap_or("").split(',').filter_map(find).collect();
        Self {
            battery: crate::controls::battery(Path::new("/sys")),
            lid: has_lid(Path::new("/proc/acpi/button/lid"), Path::new("/proc/bus/input/devices")),
            profile: value("profile").and_then(find).filter(|_| !profiles.is_empty()),
            profiles,
            can_suspend: value("suspend") == Some("1"),
        }
    }

    /// Pide a `cairn-power` otro perfil. `true` si lo aplicó.
    pub fn set_profile(&mut self, profile: Profile) -> bool {
        let done = ask(&format!("profile {}", profile.id())).is_some_and(|r| r.ends_with("ok\n"));
        if done {
            self.profile = Some(profile);
        }
        done
    }
}

/// Tapa por ACPI o un interruptor de tapa en la lista de dispositivos de entrada
/// (`SW_LID` es el bit 0 de `B: SW=`).
fn has_lid(acpi: &Path, devices: &Path) -> bool {
    if std::fs::read_dir(acpi).is_ok_and(|mut d| d.next().is_some()) {
        return true;
    }
    std::fs::read_to_string(devices).is_ok_and(|text| {
        text.lines()
            .filter_map(|l| l.strip_prefix("B: SW="))
            .any(|bits| u64::from_str_radix(bits.trim(), 16).is_ok_and(|b| b & 1 == 1))
    })
}

fn ask(request: &str) -> Option<String> {
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect("/run/cairn-power.sock").ok()?;
    let timeout = Some(std::time::Duration::from_secs(2));
    stream.set_read_timeout(timeout).ok()?;
    stream.write_all(format!("{request}\n").as_bytes()).ok()?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok()?;
    Some(reply)
}

/// «5 min», «1 h», «Nunca».
pub fn minutes_label(minutes: u16) -> String {
    match minutes {
        0 => crate::i18n::tr("Nunca").into(),
        m if m % 60 == 0 => format!("{} h", m / 60),
        m => format!("{m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_lid_by_acpi_or_input_switch() {
        let dir = std::env::temp_dir().join(format!("cairn-lid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("acpi")).unwrap();
        let devices = dir.join("devices");
        std::fs::write(&devices, "N: Name=\"Power Button\"\nB: EV=3\nB: KEY=10000000000000 0\n").unwrap();
        assert!(!has_lid(&dir.join("acpi"), &devices));
        std::fs::write(&devices, "N: Name=\"Lid Switch\"\nB: EV=21\nB: SW=1\n").unwrap();
        assert!(has_lid(&dir.join("acpi"), &devices));
        std::fs::create_dir_all(dir.join("acpi/LID0")).unwrap();
        assert!(has_lid(&dir.join("acpi"), Path::new("/nonexistent")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn labels_minutes() {
        assert_eq!(minutes_label(5), "5 min");
        assert_eq!(minutes_label(120), "2 h");
        assert_eq!(minutes_label(0), "Nunca");
    }
}
