//! `cairn-timesync SERVIDOR...`: mantiene la hora del sistema con SNTP.
//!
//! Corre como unidad del init con solo `CAP_SYS_TIME`. Reintenta con espera
//! creciente hasta la primera sincronización (la red puede tardar) y después
//! consulta cada 17 minutos. Un desfase mayor de 128 ms se corrige de golpe;
//! uno menor, de forma gradual con `adjtime`. Cada ajuste queda en el registro
//! del sistema.
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::unix::net::UnixDatagram;
use std::time::Duration;

fn random_u64() -> u64 {
    let mut value = 0u64;
    unsafe { libc::getrandom((&raw mut value).cast(), 8, 0) };
    value
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn log(text: &str) {
    if let Ok(socket) = UnixDatagram::unbound() {
        let _ = socket.send_to(format!("<29>cairn-timesync: {text}").as_bytes(), "/dev/log");
    }
    eprintln!("cairn-timesync: {text}");
}

fn resolve(name: &str) -> Vec<Ipv4Addr> {
    if let Ok(ip) = name.parse() {
        return vec![ip];
    }
    let resolv = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    for server in cairn_timesync::nameservers(&resolv) {
        let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else { continue };
        let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
        let id = random_u64() as u16;
        let Some(query) = cairn_timesync::dns_query(id, name) else { return Vec::new() };
        if socket.send_to(&query, (server, 53)).is_err() {
            continue;
        }
        let mut buffer = [0u8; 1500];
        while let Ok((n, from)) = socket.recv_from(&mut buffer) {
            // Solo vale la respuesta del servidor consultado y con el id esperado.
            if from == SocketAddr::from((server, 53)) {
                let found = cairn_timesync::dns_answers(&buffer[..n], id);
                if !found.is_empty() {
                    return found;
                }
                break;
            }
        }
    }
    Vec::new()
}

/// Una consulta SNTP: devuelve el desfase y el estrato del servidor.
fn query(server: Ipv4Addr) -> Result<(f64, u8), String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    let nonce = random_u64();
    let t1 = now();
    socket.send_to(&cairn_timesync::request(nonce), (server, 123)).map_err(|e| e.to_string())?;
    let mut buffer = [0u8; 128];
    loop {
        let (n, from) = socket.recv_from(&mut buffer).map_err(|e| e.to_string())?;
        let t4 = now();
        if from != SocketAddr::from((server, 123)) {
            continue;
        }
        let reply = cairn_timesync::parse_reply(&buffer[..n], nonce).map_err(|e| format!("{e:?}"))?;
        return Ok((cairn_timesync::offset(t1, &reply, t4), reply.stratum));
    }
}

fn apply(offset: f64) -> std::io::Result<&'static str> {
    if offset.abs() > 0.128 {
        let target = now() + offset;
        let spec = libc::timespec { tv_sec: target.floor() as libc::time_t, tv_nsec: (target.fract() * 1e9) as libc::c_long };
        if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &spec) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok("salto")
    } else {
        let delta = libc::timeval { tv_sec: offset.trunc() as libc::time_t, tv_usec: (offset.fract() * 1e6) as libc::suseconds_t };
        if unsafe { libc::adjtime(&delta, std::ptr::null_mut()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok("gradual")
    }
}

fn synchronize(servers: &[String]) -> bool {
    for name in servers {
        for address in resolve(name) {
            match query(address) {
                Ok((offset, stratum)) => match apply(offset) {
                    Ok(how) => {
                        log(&format!("hora sincronizada con {name} ({address}) estrato={stratum} desfase={offset:+.3}s ajuste={how}"));
                        if let Ok(mut file) = std::fs::File::create("/run/cairn/time-synced") {
                            use std::io::Write;
                            let _ = writeln!(file, "{name} {address}");
                        }
                        return true;
                    }
                    Err(e) => log(&format!("no se pudo ajustar el reloj: {e}")),
                },
                Err(e) => eprintln!("cairn-timesync: {name} ({address}): {e}"),
            }
        }
    }
    false
}

fn main() {
    let servers: Vec<String> = std::env::args().skip(1).collect();
    if servers.is_empty() {
        eprintln!("uso: cairn-timesync SERVIDOR...");
        std::process::exit(2);
    }
    let mut wait = 2u64;
    loop {
        if synchronize(&servers) {
            wait = 1024;
        } else {
            wait = if wait >= 1024 { 64 } else { (wait * 2).min(64) };
        }
        std::thread::sleep(Duration::from_secs(wait));
    }
}
