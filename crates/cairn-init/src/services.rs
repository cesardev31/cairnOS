//! Unidades declarativas: añadir un servicio no cambia el bucle del supervisor.
use crate::linux::{call, number, save};
use crate::{fail, process, write};
use core::ffi::CStr;
use core::sync::atomic::{AtomicIsize, Ordering};

pub(crate) struct Unit {
    pub name: &'static [u8],
    pub pid_file: &'static CStr,
    pub program: &'static CStr,
    pub args: &'static [&'static CStr],
    pub capabilities: u64,
    pub restart_limit: u8,
    pub restart_delay_ms: i64,
}

const CAP_NET_ADMIN: u64 = 1 << 12;
const CAP_NET_RAW: u64 = 1 << 13;
const CAP_SYS_TIME: u64 = 1 << 25;
const CAP_SYSLOG: u64 = 1 << 34;

pub(crate) const UNITS: &[Unit] = &[
    Unit {
        name: b"syslogd",
        pid_file: c"/run/cairn/syslogd.pid",
        program: c"/usr/bin/busybox",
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
        restart_limit: 5,
        restart_delay_ms: 200,
    },
    Unit {
        name: b"klogd",
        pid_file: c"/run/cairn/klogd.pid",
        program: c"/usr/bin/busybox",
        args: &[c"busybox", c"klogd", c"-n"],
        capabilities: CAP_SYSLOG,
        restart_limit: 5,
        restart_delay_ms: 200,
    },
    Unit {
        name: b"dhcp",
        pid_file: c"/run/cairn/dhcp.pid",
        program: c"/usr/bin/busybox",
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
        restart_limit: 5,
        restart_delay_ms: 200,
    },
    Unit {
        name: b"ntpd",
        pid_file: c"/run/cairn/ntpd.pid",
        program: c"/usr/bin/busybox",
        args: &[c"busybox", c"ntpd", c"-n", c"-p", c"time.cloudflare.com"],
        capabilities: CAP_SYS_TIME,
        restart_limit: 5,
        restart_delay_ms: 200,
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

pub(crate) fn start(index: usize) -> isize {
    let unit = &UNITS[index];
    let pid = call(57, [0; 6]);
    if pid == 0 {
        let mut args = [core::ptr::null(); 16];
        if unit.args.len() >= args.len() {
            process::child_exit();
        }
        for (index, arg) in unit.args.iter().enumerate() {
            args[index] = arg.as_ptr();
        }
        process::exec(
            unit.program,
            &args,
            process::Stdio::Log,
            Some(unit.capabilities),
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
