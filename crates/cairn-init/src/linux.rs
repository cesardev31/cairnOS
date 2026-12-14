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
