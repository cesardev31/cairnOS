//! Aparatos de mentira hechos con uinput: `--pad SEGUNDOS` es un mando que pulsa un botón cada
//! segundo; `--touchpad DEDOS,X,Y…` un panel táctil de 3000 × 2000 que hace esos gestos.
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::time::Duration;

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

const UI_SET_EVBIT: u64 = 0x4004_5564;
const UI_SET_KEYBIT: u64 = 0x4004_5565;
const UI_SET_ABSBIT: u64 = 0x4004_5567;
const UI_SET_PROPBIT: u64 = 0x4004_556e;
const UI_DEV_CREATE: u64 = 0x5501;
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const BTN_SOUTH: u16 = 0x130;
const BTN_LEFT: u16 = 0x110;
const BTN_TOUCH: u16 = 0x14a;
/// Cuántos dedos hay: uno, dos o tres.
const FINGERS: [u16; 3] = [0x145, 0x14d, 0x14e];
const SLOT: u16 = 0x2f;
const POSITION: [u16; 2] = [0x35, 0x36];
const TRACKING: u16 = 0x39;

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

/// Crea el aparato con esos botones y esos ejes (número, mínimo y máximo).
fn create(name: &str, keys: &[u16], axes: &[(u16, i32, i32)], pointer: bool) -> Outcome<File> {
    let mut device = OpenOptions::new().write(true).open("/dev/uinput")?;
    let ask = |request: u64, value: i32| match unsafe { ioctl(device.as_raw_fd(), request, value) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    };
    ask(UI_SET_EVBIT, EV_KEY.into())?;
    ask(UI_SET_EVBIT, EV_ABS.into())?;
    for &key in keys {
        ask(UI_SET_KEYBIT, key.into())?;
    }
    if pointer {
        ask(UI_SET_PROPBIT, 0)?;
    }
    // `struct uinput_user_dev`: nombre (80), identidad (8), efectos (4) y cuatro tablas de 64.
    let mut setup = vec![0u8; 80 + 8 + 4 + 4 * 64 * 4];
    setup[..name.len()].copy_from_slice(name.as_bytes());
    setup[80] = 3;
    for &(axis, low, high) in axes {
        ask(UI_SET_ABSBIT, axis.into())?;
        let at = 92 + usize::from(axis) * 4;
        setup[at..][..4].copy_from_slice(&high.to_ne_bytes());
        setup[at + 256..][..4].copy_from_slice(&low.to_ne_bytes());
    }
    device.write_all(&setup)?;
    if unsafe { ioctl(device.as_raw_fd(), UI_DEV_CREATE) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(device)
}

/// Un cambio completo: los valores y el aviso de que ya están todos.
fn send(device: &mut File, values: &[(u16, u16, i32)]) -> std::io::Result<()> {
    let mut events = Vec::with_capacity((values.len() + 1) * 24);
    for (kind, code, value) in values.iter().chain(&[(EV_SYN, 0, 0)]) {
        events.extend([0u8; 16]);
        events.extend(kind.to_ne_bytes());
        events.extend(code.to_ne_bytes());
        events.extend(value.to_ne_bytes());
    }
    device.write_all(&events)
}

pub fn run(args: &[String]) -> Outcome<()> {
    let seconds: u64 = args.first().ok_or("faltan los segundos")?.parse()?;
    let mut device = create("Mando prueba", &[BTN_SOUTH], &[(0, -32_768, 32_767), (1, -32_768, 32_767)], false)?;
    println!("pad ready");
    for second in 0..seconds {
        send(&mut device, &[(EV_KEY, BTN_SOUTH, (second % 2 == 0) as i32)])?;
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

pub fn touchpad(gestures: &[String]) -> Outcome<()> {
    let (width, height) = (3000, 2000);
    let axes = [(0, 0, width), (1, 0, height), (SLOT, 0, 4), (POSITION[0], 0, width), (POSITION[1], 0, height), (TRACKING, 0, 65_535)];
    let mut device = create("Panel prueba", &[BTN_LEFT, BTN_TOUCH, FINGERS[0], FINGERS[1], FINGERS[2]], &axes, true)?;
    // Lo que tarda el escritorio en verlo.
    std::thread::sleep(Duration::from_secs(2));
    println!("touchpad ready");
    let mut touch = 0;
    for gesture in gestures {
        let parts: Vec<i32> = gesture.split(',').map(str::parse).collect::<Result<_, _>>()?;
        let &[fingers @ 1..=3, dx, dy] = parts.as_slice() else { return Err("cada gesto es DEDOS,X,Y".into()) };
        let steps = 30;
        for step in 0..=steps {
            let mut values = Vec::new();
            for finger in 0..fingers {
                values.push((EV_ABS, SLOT, finger));
                if step == 0 {
                    touch += 1;
                    values.push((EV_ABS, TRACKING, touch));
                }
                let at = [width / 2 - dx / 2 + dx * step / steps + (finger - 1) * 400, height / 2 - dy / 2 + dy * step / steps];
                values.extend([(EV_ABS, POSITION[0], at[0]), (EV_ABS, POSITION[1], at[1])]);
                if finger == 0 {
                    values.extend([(EV_ABS, 0, at[0]), (EV_ABS, 1, at[1])]);
                }
            }
            if step == 0 {
                values.extend([(EV_KEY, BTN_TOUCH, 1), (EV_KEY, FINGERS[fingers as usize - 1], 1)]);
            }
            send(&mut device, &values)?;
            std::thread::sleep(Duration::from_millis(15));
        }
        let mut lift: Vec<_> = (0..fingers).flat_map(|finger| [(EV_ABS, SLOT, finger), (EV_ABS, TRACKING, -1)]).collect();
        lift.extend([(EV_KEY, BTN_TOUCH, 0), (EV_KEY, FINGERS[fingers as usize - 1], 0)]);
        send(&mut device, &lift)?;
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}
