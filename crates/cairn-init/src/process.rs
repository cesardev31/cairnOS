//! Preparación de sesión, descriptores y exec de procesos hijos.
use crate::linux::{call, open};
use core::ffi::CStr;

pub(crate) enum Stdio<'a> {
    Console,
    /// Sesión interactiva en una consola concreta.
    Terminal(&'a CStr),
    Log,
}

/// Privilegios con los que entra el programa.
pub(crate) enum Privileges {
    /// Sesión de consola: `sudo` (setuid) tiene que poder elevar.
    Session,
    /// Tarea de arranque: root, pero sin poder ganar privilegios nuevos.
    Task,
    /// Servicio con solo estas capacidades y estos topes de tamaño de archivo y de archivos abiertos.
    Confined(u64, u64, u64),
    /// Root completo. Solo para el gestor de servicios opcionales, que confina a
    /// los suyos uno por uno (los contenedores necesitan setuid y todas las capacidades).
    Full,
}
pub(crate) fn child_exit() -> ! {
    call(60, [127, 0, 0, 0, 0, 0]);
    loop {
        core::hint::spin_loop();
    }
}

/// Ruta de dispositivo de cada consola de `/sys/class/tty/console/active`, en
/// el orden del kernel (la última es la principal). `tty0` es la consola virtual
/// en pantalla: su sesión va a `/dev/tty1`.
pub(crate) const MAX_CONSOLES: usize = 4;
pub(crate) type ConsolePath = [u8; 80];

pub(crate) fn consoles(paths: &mut [ConsolePath; MAX_CONSOLES]) -> usize {
    let info = open(c"/sys/class/tty/console/active", 0, 0);
    if info < 0 {
        return 0;
    }
    let mut names = [0u8; 128];
    let count = call(0, [info as usize, names.as_mut_ptr() as usize, names.len(), 0, 0, 0]);
    call(3, [info as usize, 0, 0, 0, 0, 0]);
    if count <= 0 {
        return 0;
    }
    let mut found = 0;
    for name in names[..count as usize].split(|byte| byte.is_ascii_whitespace()) {
        let name: &[u8] = if name == b"tty0" { b"tty1" } else { name };
        if name.is_empty()
            || name.len() >= 64
            || found == MAX_CONSOLES
            || !name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
        {
            continue;
        }
        let mut path = [0u8; 80];
        path[..5].copy_from_slice(b"/dev/");
        path[5..5 + name.len()].copy_from_slice(name);
        if !paths[..found].contains(&path) {
            paths[found] = path;
            found += 1;
        }
    }
    found
}

pub(crate) fn console_path(path: &ConsolePath) -> &CStr {
    CStr::from_bytes_until_nul(path).unwrap_or(c"/dev/console")
}

/// Abre el TTY principal. /dev/console no siempre admite TIOCSCTTY.
pub(crate) fn console_fd(flags: usize) -> isize {
    let mut paths = [[0u8; 80]; MAX_CONSOLES];
    let count = consoles(&mut paths);
    if count > 0 {
        let tty = open(console_path(&paths[count - 1]), flags, 0);
        if tty >= 0 {
            return tty;
        }
    }
    open(c"/dev/console", flags, 0)
}

pub(crate) fn exec(path: &CStr, args: &[*const i8], io: Stdio, privileges: Privileges) -> ! {
    let console = !matches!(io, Stdio::Log);
    // Solo una sesión interactiva es dueña del TTY. Su hangup no debe borrar
    // la salida pendiente de tareas de arranque de corta duración.
    if !matches!(io, Stdio::Console) {
        call(112, [0; 6]);
    }
    let output = if let Stdio::Terminal(path) = io {
        open(path, 2, 0)
    } else if console {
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
    if matches!(io, Stdio::Terminal(_)) {
        for (resource, maximum) in [(6, 8192), (7, 1024), (4, 0)] {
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
    match privileges {
        Privileges::Confined(keep, file_limit, open_files) => {
            if !crate::security::restrict(keep, file_limit, open_files) {
                child_exit();
            }
        }
        // Los servicios llevan NoNewPrivs; las sesiones de consola no.
        Privileges::Task => {
            if call(157, [38, 1, 0, 0, 0, 0]) < 0 {
                child_exit();
            }
        }
        Privileges::Session => {}
        Privileges::Full => {
            call(95, [0o022, 0, 0, 0, 0, 0]); // umask habitual: los contenedores crean archivos de todos
        }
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
