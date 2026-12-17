//! Interfaz mínima con la ABI de Linux x86_64.
use core::arch::asm;
use core::ffi::CStr;
unsafe fn syscall(n: usize, args: [usize; 6]) -> isize {
    let result: isize;
    unsafe {
        asm!("syscall", inlateout("rax") n => result,
             in("rdi") args[0], in("rsi") args[1], in("rdx") args[2],
             in("r10") args[3], in("r8") args[4], in("r9") args[5],
             lateout("rcx") _, lateout("r11") _, options(nostack));
    }
    result
}

pub(crate) fn call(n: usize, args: [usize; 6]) -> isize {
    // Los punteros de cada llamada permanecen vivos durante el syscall.
    unsafe { syscall(n, args) }
}

pub(crate) fn pause(ms: i64) {
    let value = [ms / 1000, (ms % 1000) * 1_000_000];
    call(35, [value.as_ptr() as usize, 0, 0, 0, 0, 0]);
}

pub(crate) fn open(path: &CStr, flags: usize, mode: usize) -> isize {
    call(2, [path.as_ptr() as usize, flags, mode, 0, 0, 0])
}

pub(crate) fn close(fd: isize) {
    if fd >= 0 {
        call(3, [fd as usize, 0, 0, 0, 0, 0]);
    }
}

pub(crate) fn bytes(fd: isize, value: &[u8]) {
    let mut at = 0;
    while fd >= 0 && at < value.len() {
        let n = call(
            1,
            [
                fd as usize,
                value[at..].as_ptr() as usize,
                value.len() - at,
                0,
                0,
                0,
            ],
        );
        if n <= 0 {
            break;
        }
        at += n as usize;
    }
}

pub(crate) fn save(path: &CStr, value: &[u8], mode: usize) {
    let fd = open(path, 0x80241, mode); // CLOEXEC|WRONLY|CREAT|TRUNC
    if fd < 0 {
        crate::fail(b"CAIRN_SAVE_FAILED\n");
    }
    bytes(fd, value);
    close(fd);
}

pub(crate) fn number(value: usize, buffer: &mut [u8; 24]) -> &[u8] {
    let mut n = value;
    let mut at = buffer.len();
    loop {
        at -= 1;
        buffer[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    &buffer[at..]
}

/// Levanta la interfaz local `lo`: con ella el kernel pone 127.0.0.1 y ::1, que
/// usan los programas que se hablan por `localhost` (servidores locales, editores,
/// herramientas de desarrollo). Devuelve `false` si no se pudo.
pub(crate) fn loopback_up() -> bool {
    // socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0)
    let fd = call(41, [2, 2 | 0x80000, 0, 0, 0, 0]);
    if fd < 0 {
        return false;
    }
    // struct ifreq: nombre (16 bytes) y, para estas órdenes, las banderas (short).
    let mut request = [0u8; 40];
    request[..2].copy_from_slice(b"lo");
    let pointer = request.as_mut_ptr() as usize;
    let mut ok = call(16, [fd as usize, 0x8913, pointer, 0, 0, 0]) == 0; // SIOCGIFFLAGS
    if ok {
        let flags = u16::from_ne_bytes([request[16], request[17]]) | 1; // IFF_UP
        request[16..18].copy_from_slice(&flags.to_ne_bytes());
        ok = call(16, [fd as usize, 0x8914, pointer, 0, 0, 0]) == 0; // SIOCSIFFLAGS
    }
    close(fd);
    ok
}
