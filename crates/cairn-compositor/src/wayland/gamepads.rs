//! Los mandos de juego, solo para saber que se están usando: los juegos los leen por su
//! cuenta y al compositor no le llega nada, así que jugando con el mando la sesión parecía
//! abandonada y se bloqueaba. Aquí no se guarda ni se reparte qué botón fue.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const READ: Duration = Duration::from_secs(1);
const SCAN: Duration = Duration::from_secs(5);
/// Lo que tiene que moverse una palanca (de 65 535) para ser alguien: gastadas, tiemblan solas.
const MOVED: i32 = 8_000;
/// `struct js_event`: hora (4), valor (2), tipo (1) y número (1).
const EVENT: usize = 8;
const BUTTON: u8 = 1;
const AXIS: u8 = 2;
/// Estado al abrirlo, no algo que se acabe de tocar.
const INITIAL: u8 = 0x80;

/// Dónde estaba cada palanca la última vez que contó.
#[derive(Default)]
struct Axes(Vec<Option<i32>>);

impl Axes {
    /// ¿Hay en estos avisos algo que hiciera una persona?
    fn used(&mut self, events: &[u8]) -> bool {
        let mut used = false;
        for event in events.chunks_exact(EVENT) {
            let (value, kind, number) = (i32::from(i16::from_ne_bytes([event[4], event[5]])), event[6], usize::from(event[7]));
            match kind & !INITIAL {
                BUTTON => used |= kind & INITIAL == 0,
                AXIS => {
                    if self.0.len() <= number {
                        self.0.resize(number + 1, None);
                    }
                    let before = self.0[number].get_or_insert(value);
                    if (value - *before).abs() >= MOVED {
                        *before = value;
                        used = true;
                    }
                }
                _ => {}
            }
        }
        used
    }
}

struct Pad {
    path: PathBuf,
    file: File,
    axes: Axes,
}

#[derive(Default)]
pub struct Gamepads {
    pads: Vec<Pad>,
    read: Option<Instant>,
    scanned: Option<Instant>,
}

fn due(at: &mut Option<Instant>, now: Instant, every: Duration) -> bool {
    let due = at.is_none_or(|at| now.duration_since(at) >= every);
    if due {
        *at = Some(now);
    }
    due
}

impl Gamepads {
    /// ¿Se tocó algún mando desde la última vez? Mira como mucho una vez por segundo.
    pub fn used(&mut self, now: Instant) -> bool {
        if !due(&mut self.read, now, READ) {
            return false;
        }
        if due(&mut self.scanned, now, SCAN) {
            self.scan(Path::new("/dev/input"));
        }
        let mut used = false;
        self.pads.retain_mut(|pad| {
            let mut events = [0; EVENT * 64];
            // Con tope: un mando roto que no calle no puede parar la pantalla.
            for _ in 0..16 {
                match pad.file.read(&mut events) {
                    Ok(0) => return false,
                    Ok(n) => used |= pad.axes.used(&events[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    // Lo desenchufaron.
                    Err(_) => return false,
                }
            }
            true
        });
        used
    }

    fn scan(&mut self, dir: &Path) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let number = entry.file_name().to_str().and_then(|n| n.strip_prefix("js")?.parse::<u32>().ok());
            if number.is_none() || self.pads.iter().any(|p| p.path == path) {
                continue;
            }
            if let Ok(file) = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(&path) {
                self.pads.push(Pad { path, file, axes: Axes::default() });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(value: i16, kind: u8, number: u8) -> [u8; EVENT] {
        let v = value.to_ne_bytes();
        [0, 0, 0, 0, v[0], v[1], kind, number]
    }

    #[test]
    fn cuenta_lo_que_hace_una_persona() {
        let mut axes = Axes::default();
        // Al abrirlo dice cómo está todo; los gatillos descansan en un extremo.
        assert!(!axes.used(&[event(0, BUTTON | INITIAL, 0), event(-32767, AXIS | INITIAL, 2), event(200, AXIS | INITIAL, 0)].concat()));
        assert!(!axes.used(&event(-32767, AXIS, 2)), "un gatillo quieto");
        assert!(!axes.used(&[event(900, AXIS, 0), event(-700, AXIS, 0)].concat()), "una palanca que tiembla");
        assert!(axes.used(&event(20_000, AXIS, 0)));
        assert!(!axes.used(&event(20_300, AXIS, 0)), "y se queda ahí");
        assert!(axes.used(&event(100, AXIS, 0)), "la soltó");
        assert!(axes.used(&event(1, BUTTON, 3)) && axes.used(&event(0, BUTTON, 3)));
        assert!(!axes.used(&[1, 2, 3]), "medio aviso no se lee");
    }
}
