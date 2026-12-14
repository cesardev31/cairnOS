//! Preparación de sesión, descriptores y exec de procesos hijos.
use crate::linux::{call, open};
use core::ffi::CStr;

pub(crate) enum Stdio {
    Console,
    Interactive,
    Log,
}
pub(crate) fn child_exit() -> ! {
    call(60, [127, 0, 0, 0, 0, 0]);
    loop {
        core::hint::spin_loop();
    }
}

/// Abre el TTY elegido por el kernel. /dev/console no siempre admite TIOCSCTTY.
pub(crate) fn console_fd(flags: usize) -> isize {
    let info = open(c"/sys/class/tty/console/active", 0, 0);
    if info >= 0 {
        let mut names = [0u8; 128];
        let count = call(
            0,
            [
                info as usize,
                names.as_mut_ptr() as usize,
                names.len(),
                0,
                0,
                0,
            ],
        );
        call(3, [info as usize, 0, 0, 0, 0, 0]);
        if count > 0 {
            let active = names[..count as usize]
                .split(|byte| byte.is_ascii_whitespace())
                .rfind(|name| !name.is_empty())
                .unwrap_or(b"");
            if active == b"tty0" {
                return open(c"/dev/tty1", flags, 0);
            }
            if !active.is_empty()
                && active.len() < 64
                && active
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
            {
                let mut path = [0u8; 80];
                path[..5].copy_from_slice(b"/dev/");
                path[5..5 + active.len()].copy_from_slice(active);
                if let Ok(path) = CStr::from_bytes_until_nul(&path) {
                    let tty = open(path, flags, 0);
                    if tty >= 0 {
                        return tty;
                    }
                }
            }
        }
    }
    open(c"/dev/console", flags, 0)
}

pub(crate) fn exec(path: &CStr, args: &[*const i8], io: Stdio, caps: Option<(u64, u64)>) -> ! {
    let console = !matches!(io, Stdio::Log);
    // Solo una sesión interactiva es dueña del TTY. Su hangup no debe borrar
    // la salida pendiente de tareas de arranque de corta duración.
    if !matches!(io, Stdio::Console) {
        call(112, [0; 6]);
    }
    let output = if console {
        console_fd(2)
    } else {
        open(c"/var/log/cairn-services.log", 0x80441, 0o640)
    };
    let input = if console {
        output
    } else {
        open(c"/dev/null", 0, 0)
    };
    if output < 0 || input < 0 {
        child_exit();
    }
    if !console && call(8, [output as usize, 0, 2, 0, 0, 0]) >= 1024 * 1024 {
        call(77, [output as usize, 0, 0, 0, 0, 0]);
    }
    if matches!(io, Stdio::Interactive) {
        for (resource, maximum) in [(6, 256), (7, 1024), (4, 0)] {
            if !crate::security::limit(resource, maximum) {
                child_exit();
            }
        }
        call(16, [output as usize, 0x540e, 0, 0, 0, 0]);
    }
    for (from, to) in [(input, 0), (output, 1), (output, 2)] {
        call(33, [from as usize, to, 0, 0, 0, 0]);
    }
    call(436, [3, u32::MAX as usize, 0, 0, 0, 0]); // close_range: no heredar descriptores del init
    if let Some((keep, file_limit)) = caps {
        if !crate::security::restrict(keep, file_limit) {
            child_exit();
        }
    } else if call(157, [38, 1, 0, 0, 0, 0]) < 0 {
        child_exit();
    }
    let env = [
        c"PATH=/usr/bin:/bin".as_ptr(),
        c"HOME=/root".as_ptr(),
        c"TERM=vt100".as_ptr(),
        c"LC_ALL=C".as_ptr(),
        core::ptr::null(),
    ];
    call(
        59,
        [
            path.as_ptr() as usize,
            args.as_ptr() as usize,
            env.as_ptr() as usize,
            0,
            0,
            0,
        ],
    );
    child_exit()
}
