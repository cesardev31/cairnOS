//! Localización y montaje de la partición EFI del sistema.
//!
//! La ESP se identifica por el UUID FAT que el cargador pasa en
//! `cairn.espuuid=`. Si el núcleo no lo aporta, se consulta `/etc/fstab`.
//! Nunca se elige por la posición del disco.
use std::ffi::CString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Cada proceso monta la ESP en su propio directorio bajo `/run/cairn`: así
/// `mark-good` al arrancar y `sync` desde pacman no se desmontan la ESP entre sí.
pub const MOUNT_BASE: &str = "/run/cairn";
const FSTAB: &str = "/etc/fstab";
const CMDLINE: &str = "/proc/cmdline";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FatUuid(pub u32);

impl FatUuid {
    pub fn parse(text: &str) -> Option<Self> {
        let digits: String = text
            .trim()
            .chars()
            .filter(|c| *c != '-')
            .collect();
        if digits.len() != 8 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(&digits, 16).ok().map(Self)
    }

    pub fn text(self) -> String {
        format!("{:04X}-{:04X}", self.0 >> 16, self.0 & 0xffff)
    }
}

pub fn cmdline() -> String {
    fs::read_to_string(CMDLINE).unwrap_or_default()
}

pub fn cmdline_value(name: &str) -> Option<String> {
    cmdline()
        .split_ascii_whitespace()
        .find_map(|arg| arg.strip_prefix(name)?.strip_prefix('=').map(str::to_owned))
}

fn fstab_esp() -> Option<String> {
    let text = fs::read_to_string(FSTAB).ok()?;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        if fields.len() >= 2 && fields[1] == "/boot/efi" {
            if let Some(uuid) = fields[0].strip_prefix("UUID=") {
                return Some(uuid.to_owned());
            }
        }
    }
    None
}

fn candidates() -> Vec<String> {
    let mut out = Vec::new();
    for letter in b'a'..=b'f' {
        for name in [
            format!("/dev/sd{}", letter as char),
            format!("/dev/vd{}", letter as char),
        ] {
            out.push(name.clone());
            for part in 1..=4 {
                out.push(format!("{name}{part}"));
            }
        }
    }
    for disk in 0..=3 {
        for name in [
            format!("/dev/nvme{disk}n1"),
            format!("/dev/mmcblk{disk}"),
        ] {
            out.push(name.clone());
            for part in 1..=4 {
                out.push(format!("{name}p{part}"));
            }
        }
    }
    out
}

fn read_serial(path: &Path) -> Option<u32> {
    let mut file = fs::File::open(path).ok()?;
    let mut sector = [0u8; 512];
    file.read_exact(&mut sector).ok()?;
    // El UUID de la FAT es el número de serie del volumen (offset 67). Comprobar
    // la firma evita confundir una partición cualquiera con la ESP.
    let kind = &sector[82..87];
    if kind != b"FAT32" && kind != b"FAT16" {
        return None;
    }
    Some(u32::from_le_bytes(sector[67..71].try_into().ok()?))
}

pub struct Esp {
    pub path: PathBuf,
    pub uuid: Option<FatUuid>,
    mounted: bool,
}

impl Esp {
    /// ESP ya montada por el instalador o el banco de pruebas.
    pub fn directory(path: PathBuf, uuid: Option<FatUuid>) -> Result<Self, String> {
        if !path.is_dir() {
            return Err(format!("{} no es un directorio", path.display()));
        }
        Ok(Self {
            path,
            uuid,
            mounted: false,
        })
    }

    /// ESP del sistema en ejecución: se busca por UUID y se monta.
    pub fn open(uuid: Option<String>) -> Result<Self, String> {
        let text = uuid
            .or_else(|| cmdline_value("cairn.espuuid"))
            .or_else(fstab_esp)
            .ok_or("no se conoce el UUID de la ESP (cairn.espuuid ni /boot/efi)")?;
        let wanted = FatUuid::parse(&text).ok_or_else(|| format!("UUID FAT inválido: {text}"))?;
        let mut found = None;
        for _ in 0..50 {
            for candidate in candidates() {
                let path = Path::new(&candidate);
                if read_serial(path) == Some(wanted.0) {
                    found = Some(path.to_owned());
                    break;
                }
            }
            if found.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let device = found.ok_or_else(|| format!("no se encontró la ESP {}", wanted.text()))?;
        let mountpoint = PathBuf::from(format!("{MOUNT_BASE}/esp-{}", std::process::id()));
        fs::create_dir_all(&mountpoint)
            .map_err(|e| format!("no se pudo crear {}: {e}", mountpoint.display()))?;
        let source = CString::new(device.as_os_str().as_encoded_bytes())
            .map_err(|_| "ruta de dispositivo inválida")?;
        let target = CString::new(mountpoint.as_os_str().as_encoded_bytes())
            .map_err(|_| "ruta de montaje inválida")?;
        let kind = CString::new("vfat").unwrap();
        let options = CString::new("umask=0077").unwrap();
        let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
        if unsafe {
            libc::mount(
                source.as_ptr(),
                target.as_ptr(),
                kind.as_ptr(),
                flags,
                options.as_ptr().cast(),
            )
        } < 0
        {
            let error = std::io::Error::last_os_error();
            let _ = fs::remove_dir(&mountpoint);
            return Err(format!(
                "no se pudo montar {} en {}: {error}",
                device.display(),
                mountpoint.display()
            ));
        }
        Ok(Self {
            path: mountpoint.to_owned(),
            uuid: Some(wanted),
            mounted: true,
        })
    }
}

impl Drop for Esp {
    fn drop(&mut self) {
        if self.mounted {
            let target = CString::new(self.path.as_os_str().as_encoded_bytes()).unwrap();
            unsafe { libc::sync() };
            if unsafe { libc::umount2(target.as_ptr(), 0) } == 0 {
                let _ = fs::remove_dir(&self.path);
            }
        }
    }
}
