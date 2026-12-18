//! Pasarela al sistema para las herramientas de desarrollo, como
//! `flatpak-spawn --host`: dentro del encierro, `cairn host ORDEN…` pide a
//! `cairn run`, que sigue fuera, que ejecute la orden en el sistema real con la
//! misma cuenta. Le pasa su entrada, su salida y su salida de errores, así que
//! la orden escribe directamente en la terminal de quien la pidió.
//!
//! Solo existe para apps con el permiso «desarrollo», que ya trabajan con la
//! carpeta personal real: no da más privilegios que los de la cuenta.
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Dónde ve el encierro el socket y el propio `cairn`.
pub const INSIDE: &str = "/run/host";
pub const SOCKET_VAR: &str = "CAIRN_HOST_SOCKET";
const MAX_REQUEST: usize = 256 * 1024;

#[derive(Debug, PartialEq)]
pub struct Request {
    pub argv: Vec<String>,
    pub cwd: String,
}

/// `argv` y carpeta separados por NUL: la carpeta primero.
pub fn encode(request: &Request) -> Vec<u8> {
    let mut out = request.cwd.as_bytes().to_vec();
    for arg in &request.argv {
        out.push(0);
        out.extend_from_slice(arg.as_bytes());
    }
    out
}

pub fn decode(bytes: &[u8]) -> Option<Request> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut parts = text.split('\0');
    let cwd = parts.next()?.to_owned();
    let argv: Vec<String> = parts.map(str::to_owned).collect();
    (!argv.is_empty() && !argv[0].is_empty()).then_some(Request { argv, cwd })
}

/// Envía la petición con tres descriptores (entrada, salida, errores).
fn send(stream: &UnixStream, payload: &[u8], fds: [RawFd; 3]) -> std::io::Result<()> {
    let length = (payload.len() as u32).to_be_bytes();
    let mut iov = [libc::iovec { iov_base: length.as_ptr() as *mut _, iov_len: 4 }];
    let space = unsafe { libc::CMSG_SPACE(std::mem::size_of_val(&fds) as u32) } as usize;
    let mut control = vec![0u8; space];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = iov.as_mut_ptr();
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr().cast();
    msg.msg_controllen = space as _;
    unsafe {
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of_val(&fds) as u32) as _;
        std::ptr::copy_nonoverlapping(fds.as_ptr(), libc::CMSG_DATA(cmsg).cast::<RawFd>(), 3);
        if libc::sendmsg(stream.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    (&*stream).write_all(payload)
}

/// Recibe la longitud con los descriptores y después la petición.
fn receive(stream: &UnixStream) -> std::io::Result<(Vec<u8>, Vec<OwnedFd>)> {
    let mut length = [0u8; 4];
    let mut iov = [libc::iovec { iov_base: length.as_mut_ptr().cast(), iov_len: 4 }];
    let space = unsafe { libc::CMSG_SPACE((3 * std::mem::size_of::<RawFd>()) as u32) } as usize;
    let mut control = vec![0u8; space];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = iov.as_mut_ptr();
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr().cast();
    msg.msg_controllen = space as _;
    let read = unsafe { libc::recvmsg(stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) };
    if read != 4 {
        return Err(std::io::Error::other("petición incompleta"));
    }
    let mut fds = Vec::new();
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let count = ((*cmsg).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / std::mem::size_of::<RawFd>();
                let data = libc::CMSG_DATA(cmsg).cast::<RawFd>();
                for i in 0..count {
                    fds.push(OwnedFd::from_raw_fd(*data.add(i)));
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    let length = u32::from_be_bytes(length) as usize;
    if fds.len() != 3 || length > MAX_REQUEST {
        return Err(std::io::Error::other("petición no válida"));
    }
    let mut payload = vec![0; length];
    (&*stream).read_exact(&mut payload)?;
    Ok((payload, fds))
}

/// Atiende peticiones hasta que se cierra el socket. Cada orden corre con el
/// entorno de la sesión (el de `cairn run`) y muere si quien la pidió se va.
pub fn serve(listener: UnixListener) {
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || {
            if let Err(error) = handle(stream) {
                eprintln!("cairn host: {error}");
            }
        });
    }
}

fn handle(stream: UnixStream) -> std::io::Result<()> {
    let (payload, mut fds) = receive(&stream)?;
    let request = decode(&payload).ok_or_else(|| std::io::Error::other("orden vacía"))?;
    let (stderr, stdout, stdin) = (fds.pop().unwrap(), fds.pop().unwrap(), fds.pop().unwrap());
    let mut command = Command::new(&request.argv[0]);
    command.args(&request.argv[1..]).stdin(Stdio::from(stdin)).stdout(Stdio::from(stdout)).stderr(Stdio::from(stderr));
    if Path::new(&request.cwd).is_dir() {
        command.current_dir(&request.cwd);
    }
    let code = match command.spawn() {
        Ok(mut child) => {
            // Si el cliente se va (Ctrl+C, cierre), la orden también.
            let pid = child.id() as i32;
            let watcher = stream.try_clone()?;
            std::thread::spawn(move || {
                let mut byte = [0u8; 1];
                if (&watcher).read(&mut byte).unwrap_or(0) == 0 {
                    unsafe { libc::kill(pid, libc::SIGTERM) };
                }
            });
            let status = child.wait()?;
            use std::os::unix::process::ExitStatusExt;
            status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
        }
        Err(error) => {
            let message = format!("cairn host: {}: {error}\n", request.argv[0]);
            eprint!("{message}");
            127
        }
    };
    (&stream).write_all(&(code as i32).to_be_bytes())
}

/// Cliente: dentro del encierro. Devuelve el código de salida de la orden.
pub fn run(argv: &[String]) -> Result<i32, String> {
    if argv.is_empty() {
        return Err("uso: cairn host ORDEN [ARGUMENTOS…]".into());
    }
    let socket = std::env::var_os(SOCKET_VAR)
        .map(PathBuf::from)
        .ok_or("cairn host solo funciona dentro de una app con el permiso «desarrollo»")?;
    let stream = UnixStream::connect(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let request = Request { argv: argv.to_vec(), cwd };
    send(&stream, &encode(&request), [0, 1, 2]).map_err(|e| e.to_string())?;
    let mut code = [0u8; 4];
    (&stream).read_exact(&mut code).map_err(|_| "la orden se interrumpió".to_string())?;
    Ok(i32::from_be_bytes(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peticion_ida_y_vuelta_y_rechazo_de_vacias() {
        let request = Request { argv: vec!["ls".into(), "-l".into(), "a b".into()], cwd: "/home/ana".into() };
        assert_eq!(decode(&encode(&request)), Some(request));
        assert_eq!(decode(b"/home/ana"), None);
        assert_eq!(decode(b"/home/ana\0"), None);
    }

    #[test]
    fn ejecuta_fuera_con_la_salida_de_quien_pide() {
        let dir = std::env::temp_dir().join(format!("cairn-host-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("host.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || serve(listener));
        let out = dir.join("salida");
        let file = std::fs::File::create(&out).unwrap();
        let stream = UnixStream::connect(&socket).unwrap();
        let request = Request { argv: vec!["sh".into(), "-c".into(), "pwd; exit 3".into()], cwd: dir.display().to_string() };
        let null = std::fs::File::open("/dev/null").unwrap();
        send(&stream, &encode(&request), [null.as_raw_fd(), file.as_raw_fd(), file.as_raw_fd()]).unwrap();
        let mut code = [0u8; 4];
        (&stream).read_exact(&mut code).unwrap();
        assert_eq!(i32::from_be_bytes(code), 3);
        assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), dir.display().to_string());
        let _ = std::fs::remove_dir_all(dir);
    }
}
