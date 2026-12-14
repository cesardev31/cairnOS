//! Cambio de raíz y política de montaje del sistema persistente.
use crate::linux::{call, close, open, pause};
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

pub(crate) fn activate() {
    for _ in 0..100 {
        let fd = open(c"/dev/vda", 0, 0);
        if fd >= 0 {
            close(fd);
            break;
        }
        pause(100);
    }
    call(83, [c"/newroot".as_ptr() as usize, 0o755, 0, 0, 0, 0]);
    mount(Some(c"/dev/vda"), c"/newroot", Some(c"ext4"), 6, None); // nosuid,nodev
    for (source, target) in [
        (c"/dev", c"/newroot/dev"),
        (c"/proc", c"/newroot/proc"),
        (c"/sys", c"/newroot/sys"),
        (c"/run", c"/newroot/run"),
    ] {
        mount(Some(source), target, None, 8192, None); // MS_MOVE
    }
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
        Some(c"hidepid=2"),
    );
    mount(None, c"/sys", Some(c"sysfs"), 32 | 1 | 2 | 4 | 8, None);
    mount(None, c"/dev", Some(c"devtmpfs"), 32 | 2 | 8, None);
    mount(
        None,
        c"/run",
        Some(c"tmpfs"),
        32 | 2 | 4 | 8,
        Some(c"mode=0755,size=64m"),
    );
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
    let rc = call(165, [0, c"/".as_ptr() as usize, 0, 32 | 1 | 2 | 4, 0, 0]);
    if rc < 0 {
        write(b"CAIRN_ROOT_REMOUNT_FAILED\n");
    } else {
        write(b"CAIRN_ROOT_READONLY\n");
    }
}
