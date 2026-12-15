//! `cairn-logd`: registro del sistema.
//!
//! - `cairn-logd`: recibe mensajes syslog en el socket `/dev/log` y los añade a
//!   `/var/log/messages` (rotación a 256 KiB, dos copias anteriores). Cada
//!   línea lleva el pid y el uid del remitente según el kernel. Corre sin
//!   capacidades.
//! - `cairn-logd --kernel`: lee `/dev/kmsg` (necesita `CAP_SYSLOG` con
//!   `dmesg_restrict=1`) y reenvía cada registro a `/dev/log`.
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixDatagram;

const SOCKET: &str = "/dev/log";
const LOG: &str = "/var/log/messages";
const ROTATE_AT: u64 = 256 * 1024;
const KEEP: usize = 2;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn host() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty() && !h.contains(char::is_whitespace))
        .unwrap_or_else(|| "cairn".into())
}

struct Journal {
    file: Option<std::fs::File>,
}

impl Journal {
    fn open() -> std::io::Result<std::fs::File> {
        std::fs::OpenOptions::new().create(true).append(true).mode(0o640).open(LOG)
    }

    fn rotate(&mut self) {
        self.file = None;
        for index in (0..KEEP).rev() {
            let from = if index == 0 { LOG.to_owned() } else { format!("{LOG}.{}", index - 1) };
            let _ = std::fs::rename(from, format!("{LOG}.{index}"));
        }
    }

    fn append(&mut self, line: &str) {
        if self.file.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|m| m.len() >= ROTATE_AT) {
            self.rotate();
        }
        if self.file.is_none() {
            self.file = Self::open().ok();
        }
        if let Some(file) = self.file.as_mut() {
            if file.write_all(line.as_bytes()).is_err() {
                self.file = None;
            }
        }
    }
}

/// Recibe un datagrama con las credenciales del remitente (SCM_CREDENTIALS).
fn receive(socket: &UnixDatagram, buffer: &mut [u8]) -> std::io::Result<(usize, Option<(u32, u32)>)> {
    let mut iov = libc::iovec { iov_base: buffer.as_mut_ptr().cast(), iov_len: buffer.len() };
    let mut control = [0u64; 8];
    let mut header: libc::msghdr = unsafe { std::mem::zeroed() };
    header.msg_iov = &mut iov;
    header.msg_iovlen = 1;
    header.msg_control = control.as_mut_ptr().cast();
    header.msg_controllen = std::mem::size_of_val(&control);
    let n = unsafe { libc::recvmsg(socket.as_raw_fd(), &mut header, libc::MSG_CMSG_CLOEXEC) };
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut sender = None;
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&header);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_CREDENTIALS {
                let cred = libc::CMSG_DATA(cmsg).cast::<libc::ucred>().read_unaligned();
                sender = Some((cred.pid as u32, cred.uid));
            }
            cmsg = libc::CMSG_NXTHDR(&header, cmsg);
        }
    }
    Ok((n as usize, sender))
}

fn serve() -> std::io::Result<()> {
    let _ = std::fs::remove_file(SOCKET);
    let socket = UnixDatagram::bind(SOCKET)?;
    std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o666))?;
    let on: libc::c_int = 1;
    unsafe {
        libc::setsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PASSCRED,
            (&raw const on).cast(), std::mem::size_of_val(&on) as libc::socklen_t);
    }
    let host = host();
    let mut journal = Journal { file: None };
    journal.append(&cairn_logd::line(now(), &host,
        &cairn_logd::Message { priority: 46, text: "cairn-logd: registro iniciado".into() }, None));
    let mut buffer = vec![0u8; 8192];
    loop {
        match receive(&socket, &mut buffer) {
            Ok((n, sender)) => {
                let message = cairn_logd::parse_syslog(&buffer[..n]);
                if !message.text.is_empty() {
                    journal.append(&cairn_logd::line(now(), &host, &message, sender));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

fn forward_kernel() -> std::io::Result<()> {
    use std::io::Read;
    let mut kmsg = std::fs::File::open("/dev/kmsg")?;
    let socket = UnixDatagram::unbound()?;
    let mut buffer = vec![0u8; 8192];
    loop {
        let n = match kmsg.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            // EPIPE: el búfer circular sobrescribió registros; se sigue con el siguiente.
            Err(e) if e.raw_os_error() == Some(libc::EPIPE) || e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let Some(message) = cairn_logd::parse_kmsg(&buffer[..n]) else { continue };
        let datagram = format!("<{}>{}", message.priority, message.text);
        // Si el registro aún no escucha (o se reinicia), se reintenta un momento.
        for attempt in 0..50 {
            if socket.send_to(datagram.as_bytes(), SOCKET).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100 * (attempt / 10 + 1)));
        }
    }
}

fn main() {
    let result = match std::env::args().nth(1).as_deref() {
        None => serve(),
        Some("--kernel") => forward_kernel(),
        Some(_) => {
            eprintln!("uso: cairn-logd [--kernel]");
            std::process::exit(2)
        }
    };
    if let Err(e) = result {
        eprintln!("cairn-logd: {e}");
        std::process::exit(1)
    }
}
