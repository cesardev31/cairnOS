//! Orden de arranque, sesión principal, reinicios y apagado.
use crate::linux::{call, pause};
use crate::{fail, kernel_arg, poweroff, services, write};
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

fn primary(check: Option<&core::ffi::CStr>) -> isize {
    let pid = call(57, [0; 6]);
    if pid == 0 {
        let null = core::ptr::null();
        if let Some(script) = check {
            crate::process::exec(
                c"/bin/sh",
                &[c"sh".as_ptr(), script.as_ptr(), null],
                crate::process::Stdio::Console,
                None,
            );
        }
        let live = crate::linux::open(c"/usr/share/cairnos/installer/manifest.json", 0, 0);
        if live >= 0 {
            call(3, [live as usize, 0, 0, 0, 0, 0]);
            crate::process::exec(c"/usr/bin/busybox", &[c"busybox".as_ptr(), c"login".as_ptr(), c"-f".as_ptr(), c"cairn".as_ptr(), null], crate::process::Stdio::Interactive, None);
        }
        crate::process::exec(
            c"/usr/bin/busybox",
            &[c"busybox".as_ptr(), c"login".as_ptr(), null],
            crate::process::Stdio::Interactive,
            None,
        );
    }
    if pid < 0 {
        fail(b"CAIRN_LOGIN_FORK_FAILED\n");
    }
    pid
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
            None,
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
    for index in 0..services::COUNT {
        services::start(index);
    }
    let mut checking = selftest();
    let mut session = primary(checking);
    let mut restarts = [0u8; services::COUNT];
    write(b"CAIRN_BASE_READY\n");
    loop {
        let mut status = 0i32;
        let pid = call(
            61,
            [usize::MAX, &mut status as *mut i32 as usize, 0, 0, 0, 0],
        );
        if pid == session {
            crate::drain_console();
            if checking.is_some() {
                if status != 0 {
                    fail(b"CAIRN_PRIVILEGED_CHECK_FAILED\n");
                }
                checking = None;
                session = primary(None);
            } else {
                write(b"CAIRN_SESSION_CLOSED\n");
                poweroff();
            }
        }
        for (index, count) in restarts.iter_mut().enumerate() {
            if pid == services::pid(index) {
                services::clear(index);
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
