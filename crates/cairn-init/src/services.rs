//! Unidades declarativas: añadir un servicio no cambia el bucle del supervisor.
use crate::linux::{call, number, save};
use crate::{fail, process, write};
use core::ffi::CStr;
use core::sync::atomic::{AtomicIsize, Ordering};

pub(crate) struct Unit {
    pub name: &'static [u8],
    pub pid_file: &'static CStr,
    pub program: &'static CStr,
    pub condition: Option<&'static CStr>,
    pub args: &'static [&'static CStr],
    pub capabilities: u64,
    pub file_limit: u64,
    pub restart_limit: u8,
    pub restart_delay_ms: i64,
    /// Espacio de montaje propio con /sys escribible (udev escribe en uevent).
    pub writable_sysfs: bool,
}

const CAP_CHOWN: u64 = 1 << 0;
const CAP_DAC_OVERRIDE: u64 = 1 << 1;
const CAP_FOWNER: u64 = 1 << 3;
const CAP_SYS_ADMIN: u64 = 1 << 21;
const CAP_SYS_TTY_CONFIG: u64 = 1 << 26;
const CAP_MKNOD: u64 = 1 << 27;
const CAP_NET_ADMIN: u64 = 1 << 12;
const CAP_NET_RAW: u64 = 1 << 13;
const CAP_SYS_TIME: u64 = 1 << 25;
const CAP_SYSLOG: u64 = 1 << 34;

pub(crate) const UNITS: &[Unit] = &[
    Unit {
        name: b"bootstatus",
        pid_file: c"/run/cairn/bootstatus.pid",
        program: c"/usr/bin/cairn-boot",
        condition: Some(c"/usr/bin/cairn-boot"),
        args: &[c"cairn-boot", c"mark-good"],
        capabilities: CAP_SYS_ADMIN | CAP_DAC_OVERRIDE | CAP_FOWNER,
        file_limit: 1024 * 1024,
        // Una sola ejecución: registrar el arranque correcto no se reintenta.
        restart_limit: 0,
        restart_delay_ms: 0,
        writable_sysfs: false,
    },
    Unit {
        name: b"installer",
        pid_file: c"/run/cairn/installer.pid",
        program: c"/usr/bin/cairn-installer",
        condition: Some(c"/usr/share/cairnos/installer/manifest.json"),
        args: &[c"cairn-installer"],
        capabilities: CAP_SYS_ADMIN | CAP_DAC_OVERRIDE | CAP_CHOWN | CAP_FOWNER,
        file_limit: 64 * 1024 * 1024,
        restart_limit: 2,
        restart_delay_ms: 500,
        writable_sysfs: false,
    },
    Unit {
        name: b"syslogd",
        pid_file: c"/run/cairn/syslogd.pid",
        program: c"/usr/bin/busybox",
        condition: None,
        args: &[
            c"busybox",
            c"syslogd",
            c"-n",
            c"-O",
            c"/var/log/messages",
            c"-s",
            c"256",
            c"-b",
            c"2",
        ],
        capabilities: 0,
        file_limit: 1024 * 1024,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: false,
    },
    Unit {
        name: b"klogd",
        pid_file: c"/run/cairn/klogd.pid",
        program: c"/usr/bin/busybox",
        condition: None,
        args: &[c"busybox", c"klogd", c"-n"],
        capabilities: CAP_SYSLOG,
        file_limit: 1024 * 1024,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: false,
    },
    Unit {
        name: b"dhcp",
        pid_file: c"/run/cairn/dhcp.pid",
        program: c"/usr/bin/busybox",
        condition: None,
        args: &[
            c"busybox",
            c"udhcpc",
            c"-f",
            c"-i",
            c"eth0",
            c"-s",
            c"/etc/cairn/udhcpc.script",
            c"-t",
            c"5",
            c"-T",
            c"2",
        ],
        capabilities: CAP_NET_ADMIN | CAP_NET_RAW,
        file_limit: 1024 * 1024,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: false,
    },
    Unit {
        name: b"ntpd",
        pid_file: c"/run/cairn/ntpd.pid",
        program: c"/usr/bin/busybox",
        condition: None,
        args: &[c"busybox", c"ntpd", c"-n", c"-p", c"time.cloudflare.com"],
        capabilities: CAP_SYS_TIME,
        file_limit: 1024 * 1024,
        restart_limit: 5,
        restart_delay_ms: 200,
        writable_sysfs: false,
    },
    Unit {
        name: b"devices",
        pid_file: c"/run/cairn/devices.pid",
        program: c"/bin/sh",
        condition: Some(c"/usr/sbin/udevd"),
        args: &[c"sh", c"/etc/cairn/device-service.sh"],
        // udevd reparte eventos a sus workers por netlink, que exige CAP_NET_ADMIN.
        capabilities: CAP_CHOWN
            | CAP_DAC_OVERRIDE
            | CAP_FOWNER
            | CAP_SYS_ADMIN
            | CAP_MKNOD
            | CAP_NET_ADMIN,
        file_limit: 1024 * 1024,
        restart_limit: 3,
        restart_delay_ms: 500,
        writable_sysfs: true,
    },
    Unit {
        name: b"seat",
        pid_file: c"/run/cairn/seat.pid",
        program: c"/usr/bin/seatd",
        condition: Some(c"/usr/bin/seatd"),
        args: &[c"seatd", c"-g", c"seat"],
        capabilities: CAP_CHOWN
            | CAP_DAC_OVERRIDE
            | CAP_FOWNER
            | CAP_SYS_ADMIN
            | CAP_SYS_TTY_CONFIG,
        file_limit: 1024 * 1024,
        restart_limit: 3,
        restart_delay_ms: 500,
        writable_sysfs: false,
    },
];
pub(crate) const COUNT: usize = UNITS.len();
static PIDS: [AtomicIsize; COUNT] = [const { AtomicIsize::new(-1) }; COUNT];

pub(crate) fn pid(index: usize) -> isize {
    PIDS[index].load(Ordering::Relaxed)
}
pub(crate) fn clear(index: usize) {
    PIDS[index].store(-1, Ordering::Relaxed);
}

/// Desvincula el espacio de montaje del proceso hijo y vuelve a montar /sys
/// con escritura solo en esa copia; el resto del sistema lo sigue viendo ro.
fn writable_sysfs() -> bool {
    const CLONE_NEWNS: usize = 0x20000;
    const MS_REC_PRIVATE: usize = 0x4000 | 0x40000;
    const MS_REMOUNT_BIND: usize = 32 | 4096;
    const NOSUID_NODEV_NOEXEC: usize = 2 | 4 | 8;
    call(272, [CLONE_NEWNS, 0, 0, 0, 0, 0]) >= 0
        && call(165, [0, c"/".as_ptr() as usize, 0, MS_REC_PRIVATE, 0, 0]) >= 0
        && call(
            165,
            [
                0,
                c"/sys".as_ptr() as usize,
                0,
                MS_REMOUNT_BIND | NOSUID_NODEV_NOEXEC,
                0,
                0,
            ],
        ) >= 0
}

pub(crate) fn start(index: usize) -> isize {
    let unit = &UNITS[index];
    if let Some(condition) = unit.condition {
        let fd = crate::linux::open(condition, 0, 0);
        if fd < 0 {
            return -1;
        }
        call(3, [fd as usize, 0, 0, 0, 0, 0]);
    }
    let pid = call(57, [0; 6]);
    if pid == 0 {
        let mut args = [core::ptr::null(); 16];
        if unit.args.len() >= args.len() {
            process::child_exit();
        }
        for (index, arg) in unit.args.iter().enumerate() {
            args[index] = arg.as_ptr();
        }
        if unit.writable_sysfs && !writable_sysfs() {
            process::child_exit();
        }
        process::exec(
            unit.program,
            &args,
            process::Stdio::Log,
            Some((unit.capabilities, unit.file_limit)),
        );
    }
    if pid < 0 {
        fail(b"CAIRN_SERVICE_FORK_FAILED\n");
    }
    PIDS[index].store(pid, Ordering::Relaxed);
    let mut buffer = [0u8; 24];
    save(unit.pid_file, number(pid as usize, &mut buffer), 0o600);
    write(b"CAIRN_SERVICE_STARTED ");
    write(unit.name);
    write(b"\n");
    pid
}
