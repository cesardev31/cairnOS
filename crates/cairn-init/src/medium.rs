//! Dónde está el sistema del medio live. La ISO lleva la raíz en `/cairn/root.img`
//! (ext4) y se puede usar de cuatro formas:
//!
//! - **Ventoy**: la ISO es un archivo dentro de la memoria. Ventoy deja en la
//!   variable UEFI `VentoyOsParam` el disco, la partición y la ruta del archivo
//!   (la ISO se marca «VENTOY COMPATIBLE», así que Ventoy no toca el arranque).
//! - **Grabada** (dd, Etcher, Rufus en modo DD): la memoria entera es la ISO.
//! - **Copiada** (Rufus en modo ISO): los archivos de la ISO en una FAT32.
//! - **Partición propia**: la raíz ext4 directamente en una partición.
//!
//! En todos los casos se comprueba el UUID de la raíz que pasa el cargador.
use crate::linux::{call, close, open, pause};
use crate::rootfs::{matches_uuid, ROOT_CANDIDATES};
use crate::write;
use core::ffi::CStr;

const MOUNT: usize = 165;
const UMOUNT2: usize = 166;
const IOCTL: usize = 16;
const PREAD: usize = 17;
const READ_ONLY: usize = 1 | 2 | 4 | 8; // MS_RDONLY|MS_NOSUID|MS_NODEV|MS_NOEXEC
const CLOEXEC: usize = 0o2000000;

/// Discos enteros donde Ventoy puede haber escrito su GUID.
const DISKS: &[&CStr] = &[
    c"/dev/sda", c"/dev/sdb", c"/dev/sdc", c"/dev/sdd", c"/dev/sde", c"/dev/sdf",
    c"/dev/vda", c"/dev/vdb", c"/dev/nvme0n1", c"/dev/nvme1n1", c"/dev/mmcblk0", c"/dev/mmcblk1",
];

fn try_mount(source: &CStr, target: &CStr, kind: &CStr, flags: usize, data: Option<&CStr>) -> bool {
    let data = data.map_or(0, |d| d.as_ptr() as usize);
    call(MOUNT, [source.as_ptr() as usize, target.as_ptr() as usize, kind.as_ptr() as usize, flags, data, 0]) >= 0
}

fn umount(target: &CStr) {
    call(UMOUNT2, [target.as_ptr() as usize, 0, 0, 0, 0, 0]);
}

fn mkdir(path: &CStr) {
    call(83, [path.as_ptr() as usize, 0o755, 0, 0, 0, 0]);
}

/// Texto + número decimal + NUL en `out`.
fn numbered<'a>(prefix: &[u8], number: usize, separator: bool, out: &'a mut [u8; 48]) -> Option<&'a CStr> {
    let mut digits = [0u8; 20];
    let (mut n, mut len) = (number, 0);
    loop {
        digits[len] = b'0' + (n % 10) as u8;
        len += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let extra = usize::from(separator);
    if prefix.len() + extra + len + 1 > out.len() {
        return None;
    }
    out[..prefix.len()].copy_from_slice(prefix);
    if separator {
        out[prefix.len()] = b'p';
    }
    for i in 0..len {
        out[prefix.len() + extra + i] = digits[len - 1 - i];
    }
    out[prefix.len() + extra + len] = 0;
    CStr::from_bytes_until_nul(&out[..]).ok()
}

/// Un archivo como dispositivo de bloques de solo lectura. Devuelve el
/// descriptor del dispositivo: mientras siga abierto (o montado) no se libera.
fn attach<'a>(file: &CStr, path: &'a mut [u8; 48]) -> Option<(isize, &'a CStr)> {
    let control = open(c"/dev/loop-control", 2 | CLOEXEC, 0);
    if control < 0 {
        return None;
    }
    let number = call(IOCTL, [control as usize, 0x4C82, 0, 0, 0, 0]); // LOOP_CTL_GET_FREE
    close(control);
    if number < 0 {
        return None;
    }
    let device_path = numbered(b"/dev/loop", number as usize, false, path)?;
    let mut device = -1;
    for _ in 0..50 {
        device = open(device_path, CLOEXEC, 0);
        if device >= 0 {
            break;
        }
        pause(20); // devtmpfs crea el nodo al registrarse el dispositivo.
    }
    if device < 0 {
        return None;
    }
    let backing = open(file, CLOEXEC, 0);
    if backing < 0 {
        close(device);
        return None;
    }
    // struct loop_config: fd, block_size, loop_info64 (lo_flags en +52), reservado.
    let mut config = [0u8; 304];
    config[..4].copy_from_slice(&(backing as u32).to_ne_bytes());
    config[60..64].copy_from_slice(&(1u32 | 4).to_ne_bytes()); // LO_FLAGS_READ_ONLY|AUTOCLEAR
    let ok = call(IOCTL, [device as usize, 0x4C0A, config.as_ptr() as usize, 0, 0, 0]) >= 0; // LOOP_CONFIGURE
    close(backing);
    if !ok {
        close(device);
        return None;
    }
    Some((device, device_path))
}

/// `/cairn/root.img` de un medio ya montado: si es la raíz esperada, queda en /live/lower.
fn root_image(file: &CStr, uuid: &[u8]) -> bool {
    let mut path = [0u8; 48];
    let Some((device, device_path)) = attach(file, &mut path) else {
        return false;
    };
    let found = matches_uuid(device, uuid)
        && try_mount(device_path, c"/live/lower", c"ext4", 1 | 4, Some(c"noload"));
    close(device); // Montado, el dispositivo sigue; si no, se libera solo.
    found
}

/// Grabada o copiada: ISO9660 en el disco (o una partición) o FAT32 con los archivos.
fn copied(uuid: &[u8]) -> Option<&'static [u8]> {
    for device in ROOT_CANDIDATES {
        for (kind, name) in [(c"iso9660", b"CAIRN_LIVE_MEDIUM=iso\n".as_slice()), (c"vfat", b"CAIRN_LIVE_MEDIUM=fat\n")] {
            if !try_mount(device, c"/live/medium", kind, READ_ONLY, None) {
                continue;
            }
            if root_image(c"/live/medium/cairn/root.img", uuid) {
                return Some(name);
            }
            umount(c"/live/medium");
        }
    }
    None
}

/// Ventoy: la variable `VentoyOsParam` (512 bytes) dice dónde está la ISO.
fn ventoy(uuid: &[u8]) -> bool {
    let mut param = [0u8; 516];
    if !try_mount(c"efivarfs", c"/sys/firmware/efi/efivars", c"efivarfs", READ_ONLY, None) {
        return false;
    }
    let fd = open(c"/sys/firmware/efi/efivars/VentoyOsParam-77772020-2e77-6576-6e74-6f792e6e6574", CLOEXEC, 0);
    let length = if fd >= 0 { call(0, [fd as usize, param.as_mut_ptr() as usize, param.len(), 0, 0, 0]) } else { -1 };
    close(fd);
    umount(c"/sys/firmware/efi/efivars");
    if length != 516 {
        return false;
    }
    let p = &param[4..]; // Los 4 primeros bytes son los atributos de la variable.
    if &p[..16] != b"  www.ventoy.net" || p.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) != 0 {
        return false;
    }
    let guid = &p[17..33];
    let partition = u16::from_le_bytes([p[41], p[42]]) as usize;
    let kind = match u16::from_le_bytes([p[43], p[44]]) {
        0 => c"exfat",
        1 => c"ntfs3",
        2 => c"ext4",
        5 => c"vfat",
        _ => return false,
    };
    let file = &p[45..429];
    let file = &file[..file.iter().position(|b| *b == 0).unwrap_or(file.len())];
    if file.first() != Some(&b'/') || file.windows(2).any(|w| w == b"..") {
        return false;
    }
    for disk in DISKS {
        let fd = open(disk, CLOEXEC, 0);
        if fd < 0 {
            continue;
        }
        let mut stored = [0u8; 16];
        let read = call(PREAD, [fd as usize, stored.as_mut_ptr() as usize, 16, 384, 0, 0]);
        close(fd);
        if read != 16 || stored != *guid {
            continue;
        }
        let name = disk.to_bytes();
        let mut buffer = [0u8; 48];
        let Some(device) = numbered(name, partition, name.last().is_some_and(u8::is_ascii_digit), &mut buffer) else {
            return false;
        };
        if !try_mount(device, c"/live/medium", kind, READ_ONLY, None) {
            return false;
        }
        let mut iso = [0u8; 400];
        iso[..12].copy_from_slice(b"/live/medium");
        iso[12..12 + file.len()].copy_from_slice(file);
        let found = CStr::from_bytes_until_nul(&iso).ok().is_some_and(|iso| {
            let mut path = [0u8; 48];
            let Some((device, device_path)) = attach(iso, &mut path) else {
                return false;
            };
            let mounted = try_mount(device_path, c"/live/iso", c"iso9660", READ_ONLY, None);
            close(device);
            if mounted && root_image(c"/live/iso/cairn/root.img", uuid) {
                return true;
            }
            if mounted {
                umount(c"/live/iso");
            }
            false
        });
        if !found {
            umount(c"/live/medium");
        }
        return found;
    }
    false
}

/// Deja la raíz del medio en /live/lower. Hasta 30 s: el USB tarda en enumerarse.
pub(crate) fn find(uuid: &[u8]) -> bool {
    for directory in [c"/live/medium", c"/live/iso", c"/live/lower"] {
        mkdir(directory);
    }
    for _ in 0..300 {
        for device in ROOT_CANDIDATES {
            let fd = open(device, CLOEXEC, 0);
            if fd >= 0 {
                let matches = matches_uuid(fd, uuid);
                close(fd);
                if matches && try_mount(device, c"/live/lower", c"ext4", 1 | 4, Some(c"noload")) {
                    write(b"CAIRN_LIVE_MEDIUM=partition\n");
                    return true;
                }
            }
        }
        if ventoy(uuid) {
            write(b"CAIRN_LIVE_MEDIUM=ventoy\n");
            return true;
        }
        if let Some(name) = copied(uuid) {
            write(name);
            return true;
        }
        pause(100);
    }
    false
}
