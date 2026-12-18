//! Cambio de raíz y política de montaje del sistema persistente.
use crate::linux::{call, close, number, open, pause};
use crate::{fail, write};
use core::ffi::CStr;
use core::sync::atomic::{AtomicBool, Ordering};
static PERSISTENT: AtomicBool = AtomicBool::new(false);
fn mount(
    source: Option<&CStr>,
    target: &CStr,
    kind: Option<&CStr>,
    flags: usize,
    data: Option<&CStr>,
) {
    let p = |value: Option<&CStr>| value.map_or(0, |v| v.as_ptr() as usize);
    if call(
        165,
        [
            p(source),
            target.as_ptr() as usize,
            p(kind),
            flags,
            p(data),
            0,
        ],
    ) < 0
    {
        fail(b"CAIRN_PERSISTENT_MOUNT_FAILED\n");
    }
}

// Discos SATA y USB (sd*), virtuales, NVMe y tarjetas: en un portátil con NVMe
// y SATA, un USB de arranque suele ser sdb o sdc.
pub(crate) const ROOT_CANDIDATES: &[&CStr] = &[
    c"/dev/sda",
    c"/dev/sda1",
    c"/dev/sda2",
    c"/dev/sda3",
    c"/dev/sda4",
    c"/dev/sdb",
    c"/dev/sdb1",
    c"/dev/sdb2",
    c"/dev/sdb3",
    c"/dev/sdb4",
    c"/dev/sdc",
    c"/dev/sdc1",
    c"/dev/sdc2",
    c"/dev/sdc3",
    c"/dev/sdc4",
    c"/dev/sdd",
    c"/dev/sdd1",
    c"/dev/sdd2",
    c"/dev/sdd3",
    c"/dev/sdd4",
    c"/dev/sde",
    c"/dev/sde1",
    c"/dev/sde2",
    c"/dev/sde3",
    c"/dev/sde4",
    c"/dev/sdf",
    c"/dev/sdf1",
    c"/dev/sdf2",
    c"/dev/sdf3",
    c"/dev/sdf4",
    c"/dev/vda",
    c"/dev/vda1",
    c"/dev/vda2",
    c"/dev/vda3",
    c"/dev/vda4",
    c"/dev/vdb",
    c"/dev/vdb1",
    c"/dev/vdb2",
    c"/dev/vdb3",
    c"/dev/vdb4",
    c"/dev/nvme0n1",
    c"/dev/nvme0n1p1",
    c"/dev/nvme0n1p2",
    c"/dev/nvme0n1p3",
    c"/dev/nvme0n1p4",
    c"/dev/nvme1n1",
    c"/dev/nvme1n1p1",
    c"/dev/nvme1n1p2",
    c"/dev/nvme1n1p3",
    c"/dev/nvme1n1p4",
    c"/dev/mmcblk0",
    c"/dev/mmcblk0p1",
    c"/dev/mmcblk0p2",
    c"/dev/mmcblk0p3",
    c"/dev/mmcblk0p4",
    c"/dev/mmcblk1",
    c"/dev/mmcblk1p1",
    c"/dev/mmcblk1p2",
    c"/dev/mmcblk1p3",
    c"/dev/mmcblk1p4",
];

pub(crate) fn matches_uuid(fd: isize, expected: &[u8]) -> bool {
    let mut stored = [0u8; 16];
    if call(
        17,
        [
            fd as usize,
            stored.as_mut_ptr() as usize,
            stored.len(),
            1024 + 104,
            0,
            0,
        ],
    ) != 16
    {
        return false;
    }
    let mut at = 0;
    for byte in stored {
        while expected.get(at) == Some(&b'-') {
            at += 1;
        }
        let Some(high) = expected.get(at).copied().and_then(hex) else {
            return false;
        };
        let Some(low) = expected.get(at + 1).copied().and_then(hex) else {
            return false;
        };
        if byte != (high << 4 | low) {
            return false;
        }
        at += 2;
    }
    expected[at..].iter().all(|byte| *byte == b'-')
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn find_root(uuid: &[u8]) -> Option<&'static CStr> {
    // Hasta 30 s: un disco USB aparece cuando termina de enumerarse el bus.
    for _ in 0..300 {
        for path in ROOT_CANDIDATES {
            let fd = open(path, 0, 0);
            if fd >= 0 {
                let matches = matches_uuid(fd, uuid);
                close(fd);
                if matches {
                    return Some(path);
                }
            }
        }
        pause(100);
    }
    None
}

/// Borra el contenido de un directorio del arranque temprano, menos `keep`.
fn empty(directory: isize, keep: &[u8]) {
    const UNLINKAT: usize = 263;
    const OPENAT: usize = 257;
    const REMOVEDIR: usize = 0x200;
    const DIRECTORY_NOFOLLOW: usize = 0o200000 | 0o400000;
    let directory = directory as usize;
    loop {
        let mut entries = [0u64; 128];
        let size = core::mem::size_of_val(&entries);
        call(8, [directory, 0, 0, 0, 0, 0]);
        let read = call(217, [directory, entries.as_mut_ptr() as usize, size, 0, 0, 0]);
        if read <= 0 {
            return;
        }
        let bytes = unsafe { core::slice::from_raw_parts(entries.as_ptr().cast::<u8>(), read as usize) };
        let (mut at, mut removed) = (0, false);
        while at + 19 < bytes.len() {
            let length = u16::from_ne_bytes([bytes[at + 16], bytes[at + 17]]) as usize;
            let Ok(name) = CStr::from_bytes_until_nul(&bytes[at + 19..at + length]) else { return };
            at += length;
            if [b".".as_slice(), b"..", keep].contains(&name.to_bytes()) {
                continue;
            }
            let name = name.as_ptr() as usize;
            if call(UNLINKAT, [directory, name, 0, 0, 0, 0]) >= 0 {
                removed = true;
                continue;
            }
            let inner = call(OPENAT, [directory, name, DIRECTORY_NOFOLLOW, 0, 0, 0]);
            if inner >= 0 {
                empty(inner, b"");
                close(inner);
                removed |= call(UNLINKAT, [directory, name, REMOVEDIR, 0, 0, 0]) >= 0;
            }
        }
        if !removed {
            return;
        }
    }
}

/// Devuelve la memoria del arranque temprano (programas de rescate y firmware),
/// que deja de poder alcanzarse en cuanto la raíz del disco ocupa su lugar.
fn release_early_root() {
    let root = open(c"/", 0o200000, 0);
    if root < 0 {
        return;
    }
    // Solo si de verdad está en memoria (ramfs o tmpfs): jamás sobre un disco.
    let mut info = [0u64; 16];
    let known = call(138, [root as usize, info.as_mut_ptr() as usize, 0, 0, 0, 0]) >= 0;
    if known && [0x8584_58f6, 0x0102_1994].contains(&info[0]) {
        empty(root, b"newroot");
    }
    close(root);
}

/// Medio live: la raíz del medio se monta en solo lectura (ver medium.rs) y los
/// cambios de la sesión van a una capa en memoria (overlayfs). El instalador
/// copia esa misma raíz, que no cambia mientras la sesión está abierta.
fn live_root(uuid: &[u8]) {
    call(83, [c"/live".as_ptr() as usize, 0o700, 0, 0, 0, 0]);
    mount(Some(c"tmpfs"), c"/live", Some(c"tmpfs"), 4, Some(c"mode=0700"));
    for directory in [c"/live/upper", c"/live/work"] {
        call(83, [directory.as_ptr() as usize, 0o755, 0, 0, 0, 0]);
    }
    // MS_RDONLY|MS_NODEV; `noload` no repasa el diario: el medio no se escribe.
    if !crate::medium::find(uuid) {
        fail(b"CAIRN_ROOT_UUID_NOT_FOUND\n");
    }
    mount(
        Some(c"overlay"),
        c"/newroot",
        Some(c"overlay"),
        4,
        Some(c"lowerdir=/live/lower,upperdir=/live/upper,workdir=/live/work"),
    );
    write(b"CAIRN_LIVE_ROOT_READY\n");
}

pub(crate) fn activate(uuid: &str) {
    call(83, [c"/newroot".as_ptr() as usize, 0o755, 0, 0, 0, 0]);
    let live = crate::kernel_arg(b"cairn.live=1");
    if live {
        live_root(uuid.as_bytes());
    } else {
        let Some(device) = find_root(uuid.as_bytes()) else {
            fail(b"CAIRN_ROOT_UUID_NOT_FOUND\n");
        };
        // nodev; sin nosuid porque `sudo` es setuid (el único: lo comprueba security-root.sh).
        mount(Some(device), c"/newroot", Some(c"ext4"), 4, None);
    }
    for (source, target) in [
        (c"/dev", c"/newroot/dev"),
        (c"/proc", c"/newroot/proc"),
        (c"/sys", c"/newroot/sys"),
        (c"/run", c"/newroot/run"),
    ] {
        mount(Some(source), target, None, 8192, None); // MS_MOVE
    }
    if live {
        // La raíz de solo lectura y la capa en memoria pasan a /mnt/live: el
        // instalador las ve en mountinfo (y no ofrece el USB como destino) y
        // release_early_root no recorre la capa de cambios.
        call(83, [c"/newroot/mnt/live".as_ptr() as usize, 0o700, 0, 0, 0, 0]);
        mount(Some(c"/live"), c"/newroot/mnt/live", None, 8192, None); // MS_MOVE
    }
    release_early_root();
    if call(80, [c"/newroot".as_ptr() as usize, 0, 0, 0, 0, 0]) < 0 {
        fail(b"CAIRN_CHDIR_FAILED\n");
    }
    mount(Some(c"."), c"/", None, 8192, None);
    if call(161, [c".".as_ptr() as usize, 0, 0, 0, 0, 0]) < 0 {
        fail(b"CAIRN_CHROOT_FAILED\n");
    }
    call(80, [c"/".as_ptr() as usize, 0, 0, 0, 0, 0]);
    if call(170, [b"cairn".as_ptr() as usize, 5, 0, 0, 0, 0]) < 0 {
        fail(b"CAIRN_HOSTNAME_FAILED\n");
    }
    PERSISTENT.store(true, Ordering::Relaxed);
    // Pseudo FS separados de la raíz; no permitir ejecutables ni bits setuid allí.
    mount(
        None,
        c"/proc",
        Some(c"proc"),
        32 | 2 | 4 | 8,
        Some(c"hidepid=2,gid=26"),
    );
    // sysfs queda de solo lectura por montaje, no por superbloque: así la unidad
    // de dispositivos puede tener una vista escribible en su propio espacio de
    // montaje (services::writable_sysfs) sin abrirla al resto del sistema.
    mount(None, c"/sys", Some(c"sysfs"), 32 | 2 | 4 | 8, None);
    mount(None, c"/sys", None, 32 | 4096 | 1 | 2 | 4 | 8, None); // MS_REMOUNT|MS_BIND|MS_RDONLY
    // Grupos de control v2 (contenedores): escribibles solo por root, aunque /sys no
    // lo sea. Sin ellos el sistema arranca igual; solo los contenedores no funcionan.
    if call(
        165,
        [
            c"cgroup2".as_ptr() as usize,
            c"/sys/fs/cgroup".as_ptr() as usize,
            c"cgroup2".as_ptr() as usize,
            2 | 4 | 8,
            c"nsdelegate".as_ptr() as usize,
            0,
        ],
    ) < 0
    {
        write(b"CAIRN_CGROUP_MOUNT_FAILED\n");
    }
    mount(None, c"/dev", Some(c"devtmpfs"), 32 | 2 | 8, None);
    mount(
        None,
        c"/run",
        Some(c"tmpfs"),
        32 | 2 | 4 | 8,
        Some(c"mode=0755,size=64m"),
    );
    // tmpfs ignora `mode` al remontar y el montaje inicial es 1777: sin este
    // chmod cualquier usuario podría crear archivos en /run.
    if call(90, [c"/run".as_ptr() as usize, 0o755, 0, 0, 0, 0]) < 0 {
        fail(b"CAIRN_RUN_MODE_FAILED\n");
    }
    mount(
        Some(c"tmpfs"),
        c"/tmp",
        Some(c"tmpfs"),
        2 | 4 | 8,
        Some(c"mode=1777,size=256m"),
    );
    call(83, [c"/dev/pts".as_ptr() as usize, 0o755, 0, 0, 0, 0]);
    mount(
        Some(c"devpts"),
        c"/dev/pts",
        Some(c"devpts"),
        2 | 8,
        Some(c"mode=0620,gid=5"),
    );
    // Memoria compartida POSIX (shm_open: Chromium, Steam, PipeWire, Wine) y colas de
    // mensajes, como en cualquier sistema. Sin ellas arranca igual, pero esas apps fallan.
    for (kind, target, flags, data) in [
        (c"tmpfs", c"/dev/shm", 2 | 4, c"mode=1777"),
        (c"mqueue", c"/dev/mqueue", 2 | 4 | 8, c""),
    ] {
        call(83, [target.as_ptr() as usize, 0o755, 0, 0, 0, 0]);
        if call(
            165,
            [kind.as_ptr() as usize, target.as_ptr() as usize, kind.as_ptr() as usize, flags, data.as_ptr() as usize, 0],
        ) < 0
        {
            write(b"CAIRN_SHARED_MEMORY_MOUNT_FAILED\n");
        }
    }
    call(83, [c"/run/cairn".as_ptr() as usize, 0o700, 0, 0, 0, 0]);
    call(95, [0o077, 0, 0, 0, 0, 0]); // umask
    if !crate::journal::start() {
        fail(b"CAIRN_LOG_FAILED\n");
    }
    write(b"CAIRN_PERSISTENT_ROOT_READY\n");
}

pub(crate) fn begin_shutdown() -> bool {
    PERSISTENT.swap(false, Ordering::Relaxed)
}
pub(crate) fn readonly() {
    for path in [c"/tmp", c"/run", c"/sys", c"/proc", c"/dev/pts"] {
        call(166, [path.as_ptr() as usize, 2, 0, 0, 0, 0]); // umount2(MNT_DETACH)
    }
    let rc = call(
        165,
        [
            c"/".as_ptr() as usize,
            c"/".as_ptr() as usize,
            0,
            32 | 4096 | 1,
            0,
            0,
        ],
    );
    if rc < 0 {
        write(b"CAIRN_ROOT_REMOUNT_FAILED\n");
        write(b"CAIRN_ROOT_REMOUNT_ERRNO=");
        let mut buffer = [0u8; 24];
        write(number(rc.wrapping_neg() as usize, &mut buffer));
        write(b"\n");
    } else {
        write(b"CAIRN_ROOT_READONLY\n");
    }
}
