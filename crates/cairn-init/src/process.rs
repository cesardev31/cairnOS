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

pub(crate) fn exec(path: &CStr, args: &[*const i8], io: Stdio, caps: Option<u64>) -> ! {
    let console = !matches!(io, Stdio::Log);
    // Solo una sesión interactiva es dueña del TTY. Su hangup no debe borrar
    // la salida pendiente de tareas de arranque de corta duración.
    if !matches!(io, Stdio::Console) {
        call(112, [0; 6]);
    }
    let output = if console {
        open(c"/dev/ttyS0", 2, 0)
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
    if let Some(keep) = caps {
        if !crate::security::restrict(keep) {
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
