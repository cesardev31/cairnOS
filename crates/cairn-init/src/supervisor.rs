//! Orden de arranque, sesión principal, reinicios y apagado.
use crate::linux::{call, pause};
use crate::{fail, kernel_arg, poweroff, reboot, services, write};
/// Comprobación privilegiada que pide el arranque de prueba (`cairn.selftest=`):
/// seguridad de la base o el gestor de paquetes.
fn selftest() -> Option<&'static core::ffi::CStr> {
    if kernel_arg(b"cairn.selftest=base") {
        Some(c"/usr/libexec/cairn-tests/security-root.sh")
    } else if kernel_arg(b"cairn.selftest=packages") {
        Some(c"/usr/libexec/cairn-tests/packages-root.sh")
    } else if kernel_arg(b"cairn.selftest=updates") {
        Some(c"/usr/libexec/cairn-tests/updates-root.sh")
    } else {
        None
    }
}

/// Comprobación privilegiada de un arranque de prueba, en la consola principal.
fn check(script: &core::ffi::CStr) -> isize {
    let pid = call(57, [0; 6]);
    if pid == 0 {
        crate::process::exec(
            c"/bin/sh",
            &[c"sh".as_ptr(), script.as_ptr(), core::ptr::null()],
            crate::process::Stdio::Console,
            crate::process::Privileges::Task,
        );
    }
    if pid < 0 {
        fail(b"CAIRN_LOGIN_FORK_FAILED\n");
    }
    pid
}

/// `cairn-login` en una consola. En el medio de instalación la consola principal
/// abre directamente la cuenta sin privilegios del instalador.
fn login(tty: &core::ffi::CStr, primary: bool) -> isize {
    let pid = call(57, [0; 6]);
    if pid == 0 {
        let null = core::ptr::null();
        let io = crate::process::Stdio::Terminal(tty);
        let live = crate::linux::open(c"/usr/share/cairnos/installer/manifest.json", 0, 0);
        if live >= 0 && primary {
            call(3, [live as usize, 0, 0, 0, 0, 0]);
            // El medio de instalación no necesita sudo: su sesión sigue sin poder elevar.
            if call(157, [38, 1, 0, 0, 0, 0]) < 0 {
                crate::process::child_exit();
            }
            crate::process::exec(c"/usr/bin/cairn-login", &[c"cairn-login".as_ptr(), c"-f".as_ptr(), c"cairn".as_ptr(), null], io, crate::process::Privileges::Session);
        }
        crate::process::exec(c"/usr/bin/cairn-login", &[c"cairn-login".as_ptr(), null], io, crate::process::Privileges::Session);
    }
    if pid < 0 {
        fail(b"CAIRN_LOGIN_FORK_FAILED\n");
    }
    pid
}

/// Consolas que existen de verdad: un puerto serie anunciado en la línea del
/// kernel puede no estar presente en el equipo.
fn usable_consoles(paths: &mut [crate::process::ConsolePath; crate::process::MAX_CONSOLES]) -> usize {
    let count = crate::process::consoles(paths);
    let mut kept = 0;
    for index in 0..count {
        let fd = crate::linux::open(crate::process::console_path(&paths[index]), 0x902, 0); // O_RDWR|O_NOCTTY|O_NONBLOCK
        if fd >= 0 {
            call(3, [fd as usize, 0, 0, 0, 0, 0]);
            paths[kept] = paths[index];
            kept += 1;
        }
    }
    if kept == 0 {
        paths[0] = [0u8; 80];
        paths[0][..12].copy_from_slice(b"/dev/console");
        kept = 1;
    }
    kept
}

pub(crate) fn boot(uuid: &str) -> ! {
    crate::rootfs::activate(uuid);
    // Ajustes mediante script raíz de solo lectura para el usuario.
    let child = call(57, [0; 6]);
    if child == 0 {
        crate::process::exec(
            c"/bin/sh",
            &[
                c"sh".as_ptr(),
                c"/etc/cairn/hardening.sh".as_ptr(),
                core::ptr::null(),
            ],
            crate::process::Stdio::Console,
            crate::process::Privileges::Task,
        );
    }
    let mut status = 0i32;
    if call(
        61,
        [child as usize, &mut status as *mut i32 as usize, 0, 0, 0, 0],
    ) != child
        || status != 0
    {
        fail(b"CAIRN_HARDENING_FAILED\n");
    }
    crate::drain_console();
    if !crate::linux::loopback_up() {
        crate::write(b"CAIRN_LOOPBACK_FAILED\n");
    }
    for index in 0..services::COUNT {
        services::start(index);
    }
    let mut checking = selftest();
    let mut ttys = [[0u8; 80]; crate::process::MAX_CONSOLES];
    let consoles = usable_consoles(&mut ttys);
    let mut sessions = [0isize; crate::process::MAX_CONSOLES];
    let mut failures = [0i64; crate::process::MAX_CONSOLES];
    let start_logins = |sessions: &mut [isize; crate::process::MAX_CONSOLES]| {
        for index in 0..consoles {
            sessions[index] = login(crate::process::console_path(&ttys[index]), index == consoles - 1);
        }
    };
    match checking {
        Some(script) => sessions[0] = check(script),
        None => start_logins(&mut sessions),
    }
    let mut restarts = [0u8; services::COUNT];
    write(b"CAIRN_BASE_READY\n");
    loop {
        let mut status = 0i32;
        let pid = call(
            61,
            [usize::MAX, &mut status as *mut i32 as usize, 0, 0, 0, 0],
        );
        if let Some(index) = sessions.iter().position(|&session| pid > 0 && session == pid) {
            crate::drain_console();
            if checking.is_some() {
                if status != 0 {
                    fail(b"CAIRN_PRIVILEGED_CHECK_FAILED\n");
                }
                checking = None;
                sessions[0] = 0;
                start_logins(&mut sessions);
            } else if status == 0 {
                // Una sesión autenticada terminó: el equipo se apaga.
                write(b"CAIRN_SESSION_CLOSED\n");
                poweroff();
            } else {
                // La consola se cerró antes de autenticar o el login falló:
                // se relanza con una espera creciente, sin apagar el equipo.
                write(b"CAIRN_LOGIN_RESTART\n");
                failures[index] = (failures[index] + 1).min(10);
                pause(1000 * failures[index]);
                sessions[index] = login(crate::process::console_path(&ttys[index]), false);
            }
        }
        for (index, count) in restarts.iter_mut().enumerate() {
            if pid == services::pid(index) {
                services::clear(index);
                if services::UNITS[index].name == b"power" {
                    // `cairn-power` termina así cuando alguien lo pide en el escritorio.
                    match status >> 8 {
                        10 => poweroff(),
                        11 => reboot(),
                        _ => {}
                    }
                }
                if services::UNITS[index].restart_limit == 0 {
                    // Unidad de una sola ejecución; su salida es lo esperado.
                    if status != 0 {
                        write(b"CAIRN_SERVICE_FAILED ");
                        write(services::UNITS[index].name);
                        write(b" status=");
                        let mut bytes=[0u8;24];write(crate::linux::number(status as usize,&mut bytes));write(b"\n");
                    }
                    continue;
                }
                write(b"CAIRN_SERVICE_EXIT ");write(services::UNITS[index].name);write(b" status=");
                let mut bytes=[0u8;24];write(crate::linux::number(status as usize,&mut bytes));write(b"\n");
                services::clear(index);
                *count += 1;
                if *count <= services::UNITS[index].restart_limit {
                    write(b"CAIRN_SERVICE_RESTART ");
                    write(services::UNITS[index].name);
                    write(b"\n");
                    pause(services::UNITS[index].restart_delay_ms * i64::from(*count));
                    services::start(index);
                } else {
                    write(b"CAIRN_SERVICE_DISABLED ");
                    write(services::UNITS[index].name);
                    write(b"\n");
                }
            }
        }
        if pid < 0 && pid != -4 {
            fail(b"CAIRN_SUPERVISOR_FAILED\n");
        }
    }
}

pub(crate) fn shutdown() {
    if !crate::rootfs::begin_shutdown() {
        return;
    }
    write(b"CAIRN_SERVICES_STOPPING\n");
    call(62, [usize::MAX, 15, 0, 0, 0, 0]); // kill(-1,SIGTERM), solo dentro del invitado
    for _ in 0..30 {
        let mut status = 0i32;
        while call(
            61,
            [usize::MAX, &mut status as *mut i32 as usize, 1, 0, 0, 0],
        ) > 0
        {}
        pause(100);
    }
    call(62, [usize::MAX, 9, 0, 0, 0, 0]);
    for _ in 0..10 {
        let mut status = 0i32;
        while call(
            61,
            [usize::MAX, &mut status as *mut i32 as usize, 1, 0, 0, 0],
        ) > 0
        {}
        pause(100);
    }
    crate::journal::stop();
    call(162, [0; 6]);
    crate::rootfs::readonly();
}
