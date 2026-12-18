#![no_std]
#![no_main]

use core::arch::global_asm;
use linux::call;
mod journal;
mod linux;
mod medium;
mod process;
mod rootfs;
mod security;
mod services;
mod supervisor;

// Linux entra con rsp alineado a 16; crear una llamada ABI normal a Rust.
global_asm!(
    ".global _start",
    "_start:",
    "xor rbp, rbp",
    "and rsp, -16",
    "call cairn_start",
    "ud2",
);

fn write(message: &[u8]) {
    let mut sent = 0;
    while sent < message.len() {
        let count = call(
            1,
            [
                1,
                message[sent..].as_ptr() as usize,
                message.len() - sent,
                0,
                0,
                0,
            ],
        );
        if count <= 0 {
            break;
        }
        sent += count as usize;
    }
    journal::record(message);
}

fn mount(kind: &[u8], location: &[u8]) {
    let result = call(
        165,
        [
            kind.as_ptr() as usize,
            location.as_ptr() as usize,
            kind.as_ptr() as usize,
            0,
            0,
            0,
        ],
    );
    if result < 0 {
        fail(b"CAIRN_INIT_MOUNT_FAILED\n");
    }
}

fn poweroff() -> ! {
    halt(b"CAIRN_POWEROFF\n", 0x4321fedc)
}

fn reboot() -> ! {
    halt(b"CAIRN_REBOOT\n", 0x01234567)
}

fn halt(message: &[u8], command: usize) -> ! {
    supervisor::shutdown();
    write(message);
    drain_console();
    call(162, [0; 6]); // sync
    call(169, [0xfee1dead, 0x28121969, command, 0, 0, 0]);
    loop {
        call(34, [0; 6]);
    }
}

fn drain_console() {
    // Drenar la consola activa evita perder las últimas líneas al apagar.
    let fd = process::console_fd(0x102);
    if fd >= 0 {
        call(16, [fd as usize, 0x5409, 1, 0, 0, 0]); // TCSBRK(1): tcdrain
        call(3, [fd as usize, 0, 0, 0, 0, 0]);
    }
}

fn fail(message: &[u8]) -> ! {
    write(message);
    write(b"CAIRN_INIT_FAILED\n");
    // En pantalla hay una persona delante: que pueda leer el motivo antes de que
    // el equipo se apague. Con consola serie (servidor o banco de pruebas), no.
    if !serial_console() {
        write(b"\nCairnOS no pudo arrancar (motivo arriba). El equipo se apagara en 60 s.\n");
        if message == b"CAIRN_ROOT_UUID_NOT_FOUND\n" {
            write(b"No aparece el sistema de CairnOS en ninguna memoria ni disco. Comprueba\n");
            write(b"que cairnos.iso se copio completa (su suma SHA-256) y vuelve a intentarlo.\n");
        }
        linux::pause(60_000);
    }
    poweroff()
}

/// ¿La consola principal es un puerto serie? Sin fallar si /proc no está.
fn serial_console() -> bool {
    let fd = linux::open(c"/proc/cmdline", 0, 0);
    if fd < 0 {
        return false;
    }
    let mut buffer = [0u8; 2048];
    let length = call(0, [fd as usize, buffer.as_mut_ptr() as usize, buffer.len(), 0, 0, 0]);
    call(3, [fd as usize, 0, 0, 0, 0, 0]);
    if length <= 0 {
        return false;
    }
    let last = buffer[..length as usize]
        .split(|b| *b == b' ' || *b == b'\n')
        .filter(|arg| arg.starts_with(b"console="))
        .last();
    last.is_some_and(|arg| arg.starts_with(b"console=ttyS"))
}

fn kernel_arg(expected: &[u8]) -> bool {
    let fd = call(2, [c"/proc/cmdline".as_ptr() as usize, 0, 0, 0, 0, 0]);
    if fd < 0 {
        fail(b"CAIRN_CMDLINE_FAILED\n");
    }
    let mut buffer = [0u8; 2048];
    let length = call(
        0,
        [
            fd as usize,
            buffer.as_mut_ptr() as usize,
            buffer.len(),
            0,
            0,
            0,
        ],
    );
    call(3, [fd as usize, 0, 0, 0, 0, 0]);
    if length <= 0 {
        fail(b"CAIRN_CMDLINE_READ_FAILED\n");
    }
    buffer[..length as usize]
        .split(|b| *b == b' ' || *b == b'\n')
        .any(|arg| arg == expected)
}

/// Cada instalación tiene UUID propio; nunca se elige la raíz por posición.
fn root_uuid() -> Option<[u8; 36]> {
    let fd = linux::open(c"/proc/cmdline", 0, 0);
    if fd < 0 { fail(b"CAIRN_CMDLINE_FAILED\n"); }
    let mut buffer = [0u8; 2048];
    let n = call(0, [fd as usize, buffer.as_mut_ptr() as usize, buffer.len(), 0, 0, 0]);
    call(3, [fd as usize, 0, 0, 0, 0, 0]);
    if n < 0 { fail(b"CAIRN_CMDLINE_READ_FAILED\n"); }
    for arg in buffer[..n as usize].split(u8::is_ascii_whitespace) {
        if let Some(value) = arg.strip_prefix(b"cairn.rootuuid=") {
            if value.len() != 36 || !value.iter().enumerate().all(|(i, c)| {
                if [8,13,18,23].contains(&i) { *c == b'-' } else { c.is_ascii_hexdigit() }
            }) { fail(b"CAIRN_ROOT_UUID_INVALID\n"); }
            let mut out = [0u8; 36]; out.copy_from_slice(value); return Some(out);
        }
    }
    None
}

#[unsafe(no_mangle)]
extern "C" fn cairn_start() -> ! {
    // No montar ni reiniciar el host si alguien ejecuta este binario por accidente.
    if call(39, [0; 6]) != 1 {
        write(b"cairn-init debe ejecutarse como PID 1.\n");
        call(60, [1, 0, 0, 0, 0, 0]);
        loop {
            core::hint::spin_loop();
        }
    }
    write(b"CairnOS: PID 1 en Rust\n");
    mount(b"devtmpfs\0", b"/dev\0");
    mount(b"proc\0", b"/proc\0");
    mount(b"sysfs\0", b"/sys\0");
    mount(b"tmpfs\0", b"/run\0");
    if let Some(bytes) = root_uuid() {
        let uuid = core::str::from_utf8(&bytes).unwrap();
        supervisor::boot(uuid);
    }
    let testing = kernel_arg(b"cairn.test=1");
    let child = call(57, [0; 6]); // fork
    if child < 0 {
        fail(b"CAIRN_FORK_FAILED\n");
    }
    if child == 0 {
        call(112, [0; 6]); // setsid
        // La consola principal: la pantalla, o la serie si el arranque la pidió.
        let fd = process::console_fd(2);
        if fd < 0 {
            call(60, [126, 0, 0, 0, 0, 0]);
        }
        call(16, [fd as usize, 0x540e, 0, 0, 0, 0]); // TIOCSCTTY
        for to in 0..3 {
            call(33, [fd as usize, to, 0, 0, 0, 0]);
        }
        if fd > 2 {
            call(3, [fd as usize, 0, 0, 0, 0, 0]);
        }
        let argv = [
            c"sh".as_ptr(),
            if testing {
                c"/etc/cairn-smoke.sh".as_ptr()
            } else {
                c"-i".as_ptr()
            },
            core::ptr::null(),
        ];
        let env = [
            c"PATH=/usr/bin:/bin".as_ptr(),
            c"HOME=/root".as_ptr(),
            c"TERM=vt100".as_ptr(),
            c"LC_ALL=C".as_ptr(),
            c"PS1=cairn# ".as_ptr(),
            core::ptr::null(),
        ];
        call(
            59,
            [
                c"/bin/sh".as_ptr() as usize,
                argv.as_ptr() as usize,
                env.as_ptr() as usize,
                0,
                0,
                0,
            ],
        );
        write(b"CAIRN_EXEC_FAILED\n");
        call(60, [127, 0, 0, 0, 0, 0]);
        loop {
            core::hint::spin_loop();
        }
    }
    write(b"CAIRN_INIT_READY\n");
    // Recolectar también descendientes huérfanos mientras vive el shell.
    loop {
        let mut status = 0i32;
        let result = call(
            61,
            [usize::MAX, &mut status as *mut i32 as usize, 0, 0, 0, 0],
        );
        if result == child {
            drain_console();
            if status != 0 {
                fail(b"CAIRN_SHELL_FAILED\n");
            }
            write(b"CAIRN_SHELL_EXIT_OK\n");
            poweroff();
        }
        if result < 0 && result != -4 {
            fail(b"CAIRN_WAIT_FAILED\n");
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    fail(b"CAIRN_INIT_PANIC\n")
}

// Intrínsecos que LLVM puede emitir sin necesidad de libc ni allocator.
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(
    dest: *mut core::ffi::c_void,
    value: i32,
    count: usize,
) -> *mut core::ffi::c_void {
    for offset in 0..count {
        unsafe {
            dest.cast::<u8>().add(offset).write_volatile(value as u8);
        }
    }
    dest
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    dest: *mut core::ffi::c_void,
    source: *const core::ffi::c_void,
    count: usize,
) -> *mut core::ffi::c_void {
    for offset in 0..count {
        unsafe {
            dest.cast::<u8>()
                .add(offset)
                .write_volatile(source.cast::<u8>().add(offset).read_volatile());
        }
    }
    dest
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memmove(
    dest: *mut core::ffi::c_void,
    source: *const core::ffi::c_void,
    count: usize,
) -> *mut core::ffi::c_void {
    let (d, s) = (dest.cast::<u8>(), source.cast::<u8>());
    if (d as usize) <= (s as usize) {
        for offset in 0..count {
            unsafe { d.add(offset).write_volatile(s.add(offset).read_volatile()) };
        }
    } else {
        for offset in (0..count).rev() {
            unsafe { d.add(offset).write_volatile(s.add(offset).read_volatile()) };
        }
    }
    dest
}

// libcore precompilada conserva esta referencia, aunque panic=abort no desenrolla.
#[unsafe(no_mangle)]
extern "C" fn rust_eh_personality() -> ! {
    fail(b"CAIRN_UNWIND_UNEXPECTED\n")
}

#[unsafe(no_mangle)]
unsafe extern "C" fn bcmp(
    left: *const core::ffi::c_void,
    right: *const core::ffi::c_void,
    count: usize,
) -> i32 {
    for offset in 0..count {
        let a = unsafe { left.cast::<u8>().add(offset).read_volatile() };
        let b = unsafe { right.cast::<u8>().add(offset).read_volatile() };
        if a != b {
            return i32::from(a) - i32::from(b);
        }
    }
    0
}
