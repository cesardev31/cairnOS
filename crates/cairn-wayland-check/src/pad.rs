//! Un mando de mentira: `--pad SEGUNDOS`. Lo crea con uinput y pulsa un botón cada segundo.
use std::fs::OpenOptions;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::time::Duration;

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

const UI_SET_EVBIT: u64 = 0x4004_5564;
const UI_SET_KEYBIT: u64 = 0x4004_5565;
const UI_SET_ABSBIT: u64 = 0x4004_5567;
const UI_DEV_CREATE: u64 = 0x5501;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const BTN_SOUTH: u16 = 0x130;

pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let seconds: u64 = args.first().ok_or("faltan los segundos")?.parse()?;
    let mut device = OpenOptions::new().write(true).open("/dev/uinput")?;
    let ask = |request: u64, value: i32| match unsafe { ioctl(device.as_raw_fd(), request, value) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    };
    ask(UI_SET_EVBIT, EV_KEY.into())?;
    ask(UI_SET_EVBIT, EV_ABS.into())?;
    ask(UI_SET_KEYBIT, BTN_SOUTH.into())?;
    ask(UI_SET_ABSBIT, 0)?;
    ask(UI_SET_ABSBIT, 1)?;
    // `struct uinput_user_dev`: nombre (80), identidad (8), efectos (4) y cuatro tablas de 64.
    let mut setup = vec![0u8; 80 + 8 + 4 + 4 * 64 * 4];
    setup[..12].copy_from_slice(b"Mando prueba");
    setup[80] = 3;
    for axis in 0..2 {
        setup[92 + axis * 4..][..4].copy_from_slice(&32_767i32.to_ne_bytes());
        setup[92 + 256 + axis * 4..][..4].copy_from_slice(&(-32_768i32).to_ne_bytes());
    }
    device.write_all(&setup)?;
    if unsafe { ioctl(device.as_raw_fd(), UI_DEV_CREATE) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    println!("pad ready");
    for second in 0..seconds {
        let mut event = [0u8; 48];
        event[16..18].copy_from_slice(&EV_KEY.to_ne_bytes());
        event[18..20].copy_from_slice(&BTN_SOUTH.to_ne_bytes());
        event[20..24].copy_from_slice(&((second % 2 == 0) as i32).to_ne_bytes());
        device.write_all(&event)?;
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}
