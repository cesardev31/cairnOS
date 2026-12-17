//! Diálogo en la terminal de control. Restaura el eco incluso al cancelar.
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
type Res<T> = Result<T, &'static str>;
pub(super) const WATCHED: [i32; 9] = [
    libc::SIGHUP,
    libc::SIGINT,
    libc::SIGQUIT,
    libc::SIGTERM,
    libc::SIGTSTP,
    libc::SIGTTIN,
    libc::SIGTTOU,
    libc::SIGALRM,
    libc::SIGPIPE,
];
pub(super) struct SignalMask(pub(super) libc::sigset_t);
impl SignalMask {
    pub(super) fn block(signals: &[i32]) -> Res<(Self, libc::sigset_t)> {
        let mut set = unsafe { std::mem::zeroed() };
        let mut old = unsafe { std::mem::zeroed() };
        unsafe {
            libc::sigemptyset(&mut set);
            for &s in signals {
                libc::sigaddset(&mut set, s);
            }
            if libc::sigprocmask(libc::SIG_BLOCK, &set, &mut old) != 0 {
                return Err("falló la máscara de señales");
            }
        }
        Ok((Self(old), set))
    }
}
impl Drop for SignalMask {
    fn drop(&mut self) {
        unsafe {
            libc::sigprocmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut());
        }
    }
}
struct Echo {
    fd: RawFd,
    saved: libc::termios,
    active: bool,
}
impl Echo {
    fn disable(fd: RawFd) -> Res<Self> {
        let mut saved: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut saved) } != 0
            || unsafe { libc::tcgetpgrp(fd) != libc::getpgrp() }
        {
            return Err("se requiere terminal en primer plano");
        }
        let mut quiet = saved;
        quiet.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ECHOE | libc::ECHOK);
        quiet.c_lflag |= libc::ICANON | libc::ISIG;
        let guard = Self {
            fd,
            saved,
            active: true,
        };
        let mut actual = saved;
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &quiet) } != 0
            || unsafe { libc::tcgetattr(fd, &mut actual) } != 0
            || actual.c_lflag & (libc::ECHO | libc::ECHONL) != 0
            || actual.c_lflag & libc::ICANON == 0
        {
            return Err("no se pudo desactivar el eco");
        }
        Ok(guard)
    }
    fn restore(&mut self) -> Res<()> {
        if self.active {
            if unsafe { libc::tcsetattr(self.fd, libc::TCSAFLUSH, &self.saved) } != 0 {
                return Err("no se pudo restaurar la terminal");
            }
            self.active = false;
        }
        Ok(())
    }
}
impl Drop for Echo {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

pub(super) fn prompt(label: &str, buf: &mut [u8]) -> Res<usize> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_CLOEXEC | libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open("/dev/tty")
        .map_err(|_| "se necesita una terminal de control")?;
    let fd = tty.as_raw_fd();
    let n = {
        let (_mask, set) = SignalMask::block(&WATCHED)?;
        let sig = unsafe { libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK) };
        if sig < 0 {
            return Err("no se pudieron vigilar las señales");
        }
        let _signal_fd = unsafe { File::from_raw_fd(sig) };
        let mut guard = Echo::disable(fd)?;
        write!(tty, "{label}: ").map_err(|_| "falló el diálogo")?;
        let mut fds = [
            libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: sig,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, 90_000) };
        if rc == 0 {
            return Err("tiempo de autenticación agotado");
        }
        if fds[1].revents & libc::POLLIN != 0 {
            // Consumir la señal de cancelación antes de desbloquearla. Así Ctrl+Z
            // no deja suspendido al lector mientras aún conserva el flock.
            let mut info = [0u8; std::mem::size_of::<libc::signalfd_siginfo>()];
            unsafe {
                libc::read(sig, info.as_mut_ptr().cast(), info.len());
            }
            guard.restore()?;
            let _ = writeln!(tty);
            return Err("diálogo cancelado");
        }
        if rc < 0 || fds[1].revents != 0 || fds[0].revents != libc::POLLIN {
            return Err("diálogo cancelado");
        }
        let n = tty.read(buf).map_err(|_| "no se pudo leer la terminal")?;
        guard.restore()?;
        let _ = writeln!(tty);
        n
    };
    Ok(n)
}
