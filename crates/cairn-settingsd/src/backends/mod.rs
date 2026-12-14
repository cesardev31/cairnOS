//! Traits de backends de hardware/servicios para `cairn-settingsd`.

#[cfg(target_os = "linux")]
pub mod linux;
pub mod mock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkInterface {
    pub name: String,
    pub kind: String,
    pub connected: bool,
    pub ssid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkStatus {
    pub wifi_enabled: bool,
    pub interfaces: Vec<NetworkInterface>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioStatus {
    pub sink_name: String,
    pub volume_pct: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothStatus {
    pub powered: bool,
    pub devices: Vec<BluetoothDevice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerProfile {
    PowerSaver,
    Balanced,
    Performance,
}

impl PowerProfile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "power-saver" => Ok(Self::PowerSaver),
            "balanced" => Ok(Self::Balanced),
            "performance" => Ok(Self::Performance),
            other => Err(format!("perfil de energía inválido: '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerStatus {
    pub on_battery: bool,
    pub battery_pct: Option<u8>,
    pub profile: PowerProfile,
    pub suspended_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageDevice {
    pub id: String,
    pub label: String,
    pub mount_point: Option<String>,
    pub removable: bool,
}

pub trait NetworkBackend: Send {
    fn status(&self) -> Result<NetworkStatus, String>;
    fn set_wifi_enabled(&mut self, enabled: bool) -> Result<NetworkStatus, String>;
    fn connect_wifi(&mut self, ssid: &str) -> Result<NetworkStatus, String>;
}

pub trait AudioBackend: Send {
    fn status(&self) -> Result<AudioStatus, String>;
    fn set_volume(&mut self, volume_pct: u8) -> Result<AudioStatus, String>;
    fn set_muted(&mut self, muted: bool) -> Result<AudioStatus, String>;
}

pub trait BluetoothBackend: Send {
    fn status(&self) -> Result<BluetoothStatus, String>;
    fn set_powered(&mut self, powered: bool) -> Result<BluetoothStatus, String>;
    fn connect_device(&mut self, address: &str) -> Result<BluetoothStatus, String>;
}

pub trait PowerBackend: Send {
    fn status(&self) -> Result<PowerStatus, String>;
    fn set_profile(&mut self, profile: PowerProfile) -> Result<PowerStatus, String>;
    fn suspend(&mut self) -> Result<PowerStatus, String>;
}

pub trait StorageBackend: Send {
    fn list_devices(&self) -> Result<Vec<StorageDevice>, String>;
    fn mount(&mut self, id: &str) -> Result<StorageDevice, String>;
    fn unmount(&mut self, id: &str) -> Result<StorageDevice, String>;
}

/// Agrupación de los cinco subsistemas servidos por `cairn-settingsd`.
pub struct BackendSet {
    pub network: Box<dyn NetworkBackend>,
    pub audio: Box<dyn AudioBackend>,
    pub bluetooth: Box<dyn BluetoothBackend>,
    pub power: Box<dyn PowerBackend>,
    pub storage: Box<dyn StorageBackend>,
}

impl BackendSet {
    pub fn mock() -> Self {
        Self {
            network: Box::new(mock::MockNetwork::default()),
            audio: Box::new(mock::MockAudio::default()),
            bluetooth: Box::new(mock::MockBluetooth::default()),
            power: Box::new(mock::MockPower::default()),
            storage: Box::new(mock::MockStorage::default()),
        }
    }

    #[cfg(target_os = "linux")]
    pub fn linux() -> Self {
        Self {
            network: Box::new(linux::LinuxNetwork::default()),
            audio: Box::new(linux::LinuxAudio::default()),
            bluetooth: Box::new(linux::LinuxBluetooth::default()),
            power: Box::new(linux::LinuxPower::default()),
            storage: Box::new(linux::LinuxStorage::default()),
        }
    }
}
