//! Comprueba, desde la sesión de una cuenta, lo que necesitan los juegos de Windows:
//! miles de archivos abiertos y las esperas de Windows dentro del kernel (`/dev/ntsync`).
use std::fs::File;
use std::io::Error;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

// De `linux/ntsync.h`.
#[repr(C)]
struct EventArgs {
    manual: u32,
    signaled: u32,
}
#[repr(C)]
struct WaitArgs {
    timeout: u64,
    objs: u64,
    count: u32,
    index: u32,
    flags: u32,
    owner: u32,
    alert: u32,
    pad: u32,
}
const fn code(direction: u64, number: u64, size: usize) -> libc::c_ulong {
    direction << 30 | (size as u64) << 16 | (b'N' as u64) << 8 | number
}
const CREATE_EVENT: libc::c_ulong = code(1, 0x87, size_of::<EventArgs>());
const WAIT_ANY: libc::c_ulong = code(3, 0x82, size_of::<WaitArgs>());
const EVENT_SET: libc::c_ulong = code(2, 0x88, 4);

fn check(ok: bool, what: &str) -> bool {
    println!("{}  {what}", if ok { "bien" } else { "MAL " });
    ok
}

/// Espera a cualquiera de `events` como mucho `most`: cuál avisó.
fn wait(device: &File, events: &[i32], most: Duration) -> Result<u32, Error> {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    let until = now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64 + most.as_nanos() as u64;
    let mut args = WaitArgs { timeout: until, objs: events.as_ptr() as u64, count: events.len() as u32, index: 0, flags: 0, owner: 1, alert: 0, pad: 0 };
    if unsafe { libc::ioctl(device.as_raw_fd(), WAIT_ANY, &mut args) } < 0 { Err(Error::last_os_error()) } else { Ok(args.index) }
}

fn events_work() -> Result<bool, Error> {
    let device = File::options().read(true).write(true).open("/dev/ntsync")?;
    let event = || {
        let args = EventArgs { manual: 0, signaled: 0 };
        match unsafe { libc::ioctl(device.as_raw_fd(), CREATE_EVENT, &args) } {
            fd if fd < 0 => Err(Error::last_os_error()),
            fd => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
        }
    };
    let (quiet, rung) = (event()?, event()?);
    let both = [quiet.as_raw_fd(), rung.as_raw_fd()];
    let started = Instant::now();
    let woke = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            let mut before = 0u32;
            unsafe { libc::ioctl(rung.as_raw_fd(), EVENT_SET, &mut before) };
        });
        wait(&device, &both, Duration::from_secs(5))
    })?;
    let took = started.elapsed();
    let again = wait(&device, &both, Duration::from_millis(50)).err().and_then(|e| e.raw_os_error());
    Ok(check(woke == 1 && (90..2000).contains(&took.as_millis()), "un hilo despierta cuando otro avisa, y sabe quién")
        & check(again == Some(libc::ETIMEDOUT), "el aviso se gasta: la siguiente espera se acaba sola"))
}

fn main() {
    let uid = unsafe { libc::getuid() };
    let mut ok = check(uid >= 1000, &format!("es la sesión de una persona (uid {uid})"));
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) };
    ok &= check((limit.rlim_cur, limit.rlim_max) == (1024, 524_288), &format!("archivos abiertos: {} de entrada, hasta {}", limit.rlim_cur, limit.rlim_max));
    limit.rlim_cur = limit.rlim_max;
    unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) };
    let open: Vec<File> = (0..20_000).map_while(|_| File::open("/dev/null").ok()).collect();
    ok &= check(open.len() == 20_000, &format!("abre {} archivos a la vez", open.len()));
    drop(open);
    ok &= events_work().unwrap_or_else(|e| check(false, &format!("/dev/ntsync: {e}")));
    println!("{}", if ok { "TODO BIEN" } else { "HAY FALLOS" });
    std::process::exit(i32::from(!ok));
}
