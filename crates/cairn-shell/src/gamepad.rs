//! Mandos de juego leídos por evdev: los botones con el nombre que llevan en un mando de
//! Xbox, las direcciones con repetición y la posibilidad de quedarse el mando un rato, para
//! que el juego de detrás no reciba lo que se pulsa en la consola.
//!
//! El botón central es del sistema. [`GuideWatch`] solo despierta cuando se pulsa ese.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    /// Las dos pequeñas del centro: ☰ y ⧉.
    Menu,
    View,
    /// El central, con la marca.
    Guide,
}

impl Button {
    fn is_direction(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::Left | Self::Right)
    }
}

const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const BTN_SOUTH: u16 = 0x130;
pub const BTN_MODE: u16 = 0x13c;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;
const SONY: u16 = 0x054c;

/// `struct input_event` en 64 bits: hora (16), tipo (2), código (2) y valor (4).
const EVENT: usize = 24;
const KEYS: usize = 0x300 / 8;
const SCAN: Duration = Duration::from_secs(2);
/// Espera antes de repetir una dirección, y entre repeticiones.
const HOLD: Duration = Duration::from_millis(380);
const AGAIN: Duration = Duration::from_millis(105);
/// Desde cuándo el botón central está mantenido y no pulsado.
pub const GUIDE_HELD: Duration = Duration::from_millis(400);
/// Tiempo que se da a la persona para soltarlo todo antes de quedarse el mando: si no, el
/// juego se quedaría con un botón pulsado.
const RELEASE: Duration = Duration::from_millis(900);

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

const fn request(write: bool, number: u64, size: usize) -> u64 {
    ((if write { 1 } else { 2 }) << 30) | ((size as u64) << 16) | (0x45 << 8) | number
}

/// Lo que contesta el aparato a una pregunta de `N` bytes.
fn ask<const N: usize>(file: &File, number: u64) -> Option<[u8; N]> {
    let mut data = [0u8; N];
    // SAFETY: el núcleo escribe como mucho los `N` bytes que dice el número de la petición.
    (unsafe { ioctl(file.as_raw_fd(), request(false, number, N), data.as_mut_ptr()) } >= 0).then_some(data)
}

fn has(bits: &[u8], code: u16) -> bool {
    bits.get(usize::from(code / 8)).is_some_and(|b| b & (1 << (code % 8)) != 0)
}

fn keys(file: &File) -> Option<[u8; KEYS]> {
    ask(file, 0x20 + u64::from(EV_KEY))
}

/// Mínimo y máximo de un eje.
fn range(file: &File, axis: u16) -> Option<(i32, i32)> {
    let info: [u8; 24] = ask(file, 0x40 + u64::from(axis))?;
    let at = |i: usize| i32::from_ne_bytes(info[i..i + 4].try_into().unwrap());
    (at(8) > at(4)).then(|| (at(4), at(8)))
}

fn open(path: &Path) -> Option<File> {
    const NONBLOCK_CLOEXEC: i32 = 0o4000 | 0o2000000;
    OpenOptions::new().read(true).custom_flags(NONBLOCK_CLOEXEC).open(path).ok()
}

fn event_nodes(dir: &Path) -> Vec<PathBuf> {
    let mut nodes: Vec<(u32, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.strip_prefix("event")?.parse().ok()?, e.path())))
        .collect();
    nodes.sort();
    nodes.into_iter().map(|(_, path)| path).collect()
}

/// Lo creó un programa (el mando de Steam): repite lo que hace uno de verdad.
fn made_up(node: &Path) -> bool {
    let name = node.file_name().unwrap_or_default();
    std::fs::read_link(Path::new("/sys/class/input").join(name)).is_ok_and(|p| p.to_string_lossy().contains("/virtual/"))
}

/// Lee lo que haya y lo entrega de uno en uno; `false` si el aparato ya no está.
fn read_events(mut file: &File, mut each: impl FnMut(u16, u16, i32)) -> bool {
    let mut data = [0u8; EVENT * 64];
    // Con tope: un mando roto que no calle no puede parar lo demás.
    for _ in 0..16 {
        match file.read(&mut data) {
            Ok(0) => return false,
            Ok(n) => {
                for e in data[..n].chunks_exact(EVENT) {
                    let half = |i: usize| u16::from_ne_bytes([e[i], e[i + 1]]);
                    each(half(16), half(18), i32::from_ne_bytes(e[20..24].try_into().unwrap()));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    true
}

/// Qué está pulsado en un mando, a partir de sus avisos.
#[derive(Default)]
struct Map {
    /// Mandos de Sony: el cuadrado y el triángulo llegan al revés que X e Y.
    swapped: bool,
    x: (i32, i32),
    y: (i32, i32),
    /// Direcciones de la cruceta y de la palanca, por separado.
    hat: [Option<Button>; 2],
    stick: Option<Button>,
    at: (f32, f32),
    down: Vec<Button>,
}

impl Map {
    fn button(&self, code: u16) -> Option<Button> {
        Some(match code {
            0x130 => Button::A,
            0x131 => Button::B,
            0x133 if self.swapped => Button::Y,
            0x134 if self.swapped => Button::X,
            0x133 => Button::X,
            0x134 => Button::Y,
            0x136 => Button::Lb,
            0x137 => Button::Rb,
            0x13a => Button::View,
            0x13b => Button::Menu,
            BTN_MODE => Button::Guide,
            0x220 => Button::Up,
            0x221 => Button::Down,
            0x222 => Button::Left,
            0x223 => Button::Right,
            _ => return None,
        })
    }

    /// La palanca cuenta como una dirección a partir de más de la mitad, y la deja al bajar
    /// bastante de ahí: en el límite no parpadea.
    fn tilt(&mut self) {
        let (x, y) = self.at;
        let limit = if self.stick.is_some() { 0.4 } else { 0.58 };
        self.stick = match x.abs().max(y.abs()) < limit {
            true => None,
            false if x.abs() > y.abs() => Some(if x < 0. { Button::Left } else { Button::Right }),
            false => Some(if y < 0. { Button::Up } else { Button::Down }),
        };
    }

    /// Apunta un aviso. Devuelve lo que se acaba de pulsar.
    fn feed(&mut self, kind: u16, code: u16, value: i32) -> Option<Button> {
        let level = |(low, high): (i32, i32)| if high > low { (value - low) as f32 / (high - low) as f32 * 2. - 1. } else { 0. };
        match (kind, code) {
            (EV_KEY, code) => {
                let button = self.button(code)?;
                self.down.retain(|b| *b != button);
                if value == 0 {
                    return None;
                }
                self.down.push(button);
                return (value == 1).then_some(button);
            }
            (EV_ABS, ABS_HAT0X | ABS_HAT0Y) => {
                let across = code == ABS_HAT0X;
                let now = match value.signum() {
                    -1 => Some(if across { Button::Left } else { Button::Up }),
                    1 => Some(if across { Button::Right } else { Button::Down }),
                    _ => None,
                };
                let before = std::mem::replace(&mut self.hat[usize::from(!across)], now);
                return now.filter(|_| now != before);
            }
            (EV_ABS, ABS_X) => self.at.0 = level(self.x),
            (EV_ABS, ABS_Y) => self.at.1 = level(self.y),
            _ => return None,
        }
        let before = self.stick;
        self.tilt();
        self.stick.filter(|_| self.stick != before)
    }

    fn direction(&self) -> Option<Button> {
        let pressed = self.down.iter().copied().find(|b| b.is_direction());
        pressed.or(self.hat[0]).or(self.hat[1]).or(self.stick)
    }

    /// Nada pulsado: el mando se puede coger o devolver.
    fn calm(&self) -> bool {
        self.down.is_empty() && self.direction().is_none()
    }
}

struct Pad {
    path: PathBuf,
    file: File,
    made_up: bool,
    grabbed: bool,
    map: Map,
}

impl Pad {
    fn new(path: PathBuf) -> Option<Self> {
        let file = open(&path)?;
        // Con los botones de un mando y con palanca: un teclado no lo es.
        if !has(&keys(&file)?, BTN_SOUTH) {
            return None;
        }
        let (x, y) = (range(&file, ABS_X)?, range(&file, ABS_Y)?);
        let id: [u8; 8] = ask(&file, 0x02)?;
        let mut map = Map { swapped: u16::from_ne_bytes([id[2], id[3]]) == SONY, x, y, ..Map::default() };
        // Lo que ya está pulsado no se acaba de pulsar.
        let held: [u8; KEYS] = ask(&file, 0x18)?;
        map.down = (0x120..0x230).filter(|c| has(&held, *c)).filter_map(|c| map.button(c)).collect();
        Some(Self { made_up: made_up(&path), path, file, grabbed: false, map })
    }

    fn grab(&mut self, on: bool) {
        // SAFETY: `EVIOCGRAB` toma un entero y no toca memoria.
        let done = unsafe { ioctl(self.file.as_raw_fd(), request(true, 0x90, 4), i32::from(on)) } == 0;
        if done {
            self.grabbed = on;
        }
    }
}

/// Todos los mandos conectados, como si fueran uno.
#[derive(Default)]
pub struct Gamepads {
    pads: Vec<Pad>,
    /// Lo que ya se miró y no es un mando.
    other: HashSet<PathBuf>,
    scanned: Option<Instant>,
    /// Desde cuándo se quieren para la consola.
    wanted: Option<Instant>,
    repeat: Option<(Button, Instant)>,
    guide: GuidePress,
}

/// Un toque del botón central cuenta al soltarlo; mantenerlo es otra cosa, y cuenta una vez.
#[derive(Default)]
struct GuidePress {
    since: Option<Instant>,
    held: bool,
}

impl GuidePress {
    /// Lo pulsaron o lo soltaron. `true` si fue un toque.
    fn change(&mut self, down: bool, now: Instant) -> bool {
        let before = std::mem::replace(&mut self.since, down.then_some(now));
        !down && before.is_some()
    }

    fn look(&mut self, now: Instant) {
        if self.since.is_some_and(|at| now.duration_since(at) >= GUIDE_HELD) {
            (self.since, self.held) = (None, true);
        }
    }
}

impl Gamepads {
    /// Mientras sea `true`, lo que se pulse solo llega aquí.
    pub fn keep(&mut self, on: bool) {
        if on == self.wanted.is_some() {
            return;
        }
        self.wanted = on.then(Instant::now);
        self.repeat = None;
        self.guide = GuidePress::default();
        for pad in self.pads.iter_mut().filter(|p| p.grabbed && !on) {
            pad.grab(false);
        }
    }

    pub fn connected(&self) -> bool {
        !self.pads.is_empty()
    }

    /// Para esperar a que pase algo sin dar vueltas.
    pub fn files(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.pads.iter().map(|p| p.file.as_fd())
    }

    /// Cuándo toca mirar otra vez aunque no llegue nada.
    pub fn wait(&self, now: Instant) -> Duration {
        let repeat = self.repeat.map(|(_, at)| at.saturating_duration_since(now));
        let pending = (self.wanted.is_some() && self.pads.iter().any(|p| !p.grabbed)).then_some(Duration::from_millis(30));
        let guide = self.guide.since.map(|at| (at + GUIDE_HELD).saturating_duration_since(now));
        repeat.into_iter().chain(pending).chain(guide).fold(SCAN, Duration::min)
    }

    /// Mantienen el botón central. Se cuenta una vez.
    pub fn guide_held(&mut self) -> bool {
        std::mem::take(&mut self.guide.held)
    }

    /// Lo pulsado desde la última vez, con las repeticiones de una dirección mantenida.
    pub fn poll(&mut self, now: Instant) -> Vec<Button> {
        if self.scanned.is_none_or(|at| now.duration_since(at) >= SCAN) {
            self.scanned = Some(now);
            self.scan(Path::new("/dev/input"));
        }
        let mut pressed = Vec::new();
        // Con uno de verdad, los inventados solo repiten lo que ese hace.
        let real = self.pads.iter().any(|p| !p.made_up);
        let guide = &mut self.guide;
        guide.look(now);
        self.pads.retain_mut(|pad| {
            let heard = !(pad.made_up && real);
            let (map, grabbed) = (&mut pad.map, pad.grabbed);
            read_events(&pad.file, |kind, code, value| {
                let button = map.feed(kind, code, value);
                if (kind, code) != (EV_KEY, BTN_MODE) {
                    pressed.extend(button.filter(|_| heard));
                } else if heard && grabbed && value < 2 && guide.change(value == 1, now) {
                    // Sin tener el mando lo avisa el escritorio: aquí llegaría dos veces.
                    pressed.push(Button::Guide);
                }
            })
        });
        if let Some(since) = self.wanted {
            let late = now.duration_since(since) >= RELEASE;
            for pad in self.pads.iter_mut().filter(|p| !p.grabbed && (late || p.map.calm())) {
                pad.grab(true);
            }
        }
        let held = self.pads.iter().filter(|p| !(p.made_up && real)).find_map(|p| p.map.direction());
        self.repeat = repeat(self.repeat, held, now, &mut pressed);
        pressed
    }

    fn scan(&mut self, dir: &Path) {
        let nodes = event_nodes(dir);
        self.other.retain(|p| nodes.contains(p));
        for path in nodes {
            if self.other.contains(&path) || self.pads.iter().any(|p| p.path == path) {
                continue;
            }
            match Pad::new(path.clone()) {
                Some(pad) => self.pads.push(pad),
                None => drop(self.other.insert(path)),
            }
        }
    }
}

/// Lo mantenido se repite: devuelve cuándo toca otra vez.
pub(crate) fn repeat(before: Option<(Button, Instant)>, held: Option<Button>, now: Instant, pressed: &mut Vec<Button>) -> Option<(Button, Instant)> {
    let held = held?;
    match before {
        Some((button, at)) if button == held => {
            if now < at {
                return before;
            }
            pressed.push(held);
            Some((held, now + AGAIN))
        }
        _ => Some((held, now + HOLD)),
    }
}

/// El botón central de un mando, y nada más: el núcleo no entrega el resto, así que quien
/// lo mira no se despierta mientras se juega.
pub struct GuideWatch {
    file: File,
}

impl GuideWatch {
    /// `None` si no es un mando con ese botón.
    pub fn open(path: &Path) -> Option<Self> {
        let file = open(path)?;
        let all = keys(&file)?;
        if !has(&all, BTN_SOUTH) || !has(&all, BTN_MODE) {
            return None;
        }
        // El núcleo las quiere de 8 en 8 bytes.
        let mut kinds = [0u8; 8];
        kinds[0] = 1 << EV_KEY;
        let mut only = [0u8; KEYS];
        only[usize::from(BTN_MODE / 8)] = 1 << (BTN_MODE % 8);
        (mask(&file, 0, &kinds) && mask(&file, EV_KEY, &only)).then_some(Self { file })
    }

    /// Lo que pasó con él, en orden: pulsado (`true`) o soltado. `None` si lo desenchufaron.
    pub fn read(&mut self) -> Option<Vec<bool>> {
        let mut seen = Vec::new();
        let there = read_events(&self.file, |kind, code, value| {
            if kind == EV_KEY && code == BTN_MODE && value < 2 {
                seen.push(value == 1);
            }
        });
        there.then_some(seen)
    }
}

/// Busca los mandos que se van conectando.
#[derive(Default)]
pub struct GuideFinder {
    /// Lo que ya se miró, sea un mando o no.
    seen: HashSet<PathBuf>,
}

impl GuideFinder {
    pub fn fresh(&mut self) -> Vec<GuideWatch> {
        let nodes = event_nodes(Path::new("/dev/input"));
        self.seen.retain(|p| nodes.contains(p));
        let mut found = Vec::new();
        for path in nodes {
            // Recién conectado puede que aún no se deje leer: se prueba otra vez.
            if self.seen.contains(&path) || open(&path).is_none() {
                continue;
            }
            if !made_up_by_steam(&path) {
                found.extend(GuideWatch::open(&path));
            }
            self.seen.insert(path);
        }
        found
    }
}

impl AsFd for GuideWatch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

/// El mando que inventa Steam lleva su marca: su botón central sería el mismo dos veces.
fn made_up_by_steam(node: &Path) -> bool {
    let name = node.file_name().unwrap_or_default();
    let id = Path::new("/sys/class/input").join(name).join("device/id/vendor");
    std::fs::read_to_string(id).is_ok_and(|v| v.trim() == "28de") && made_up(node)
}

/// `EVIOCSMASK`: de ese tipo de avisos, solo los marcados.
fn mask(file: &File, kind: u16, codes: &[u8]) -> bool {
    #[repr(C)]
    struct Mask {
        kind: u32,
        size: u32,
        codes: u64,
    }
    let mask = Mask { kind: kind.into(), size: codes.len() as u32, codes: codes.as_ptr() as u64 };
    // SAFETY: el núcleo lee la estructura y los `size` bytes de `codes`, vivos durante la llamada.
    unsafe { ioctl(file.as_raw_fd(), request(true, 0x93, 16), &raw const mask) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Map {
        Map { x: (-32_768, 32_767), y: (-32_768, 32_767), ..Map::default() }
    }

    #[test]
    fn tocar_el_boton_central_no_es_mantenerlo() {
        let (start, mut guide) = (Instant::now(), GuidePress::default());
        let at = |ms| start + Duration::from_millis(ms);
        assert!(!guide.change(true, at(0)));
        guide.look(at(200));
        assert!(guide.change(false, at(210)) && !guide.held, "un toque cuenta al soltar");
        assert!(!guide.change(true, at(1000)));
        guide.look(at(1400));
        assert!(std::mem::take(&mut guide.held), "mantenido no espera a que se suelte");
        guide.look(at(1900));
        assert!(!guide.held && !guide.change(false, at(2000)), "y soltarlo no es otra cosa");
        assert!(!guide.change(false, at(2100)), "se pulsó antes de quedarse el mando");
    }

    #[test]
    fn los_botones_se_llaman_como_en_el_mando() {
        let mut m = map();
        assert_eq!(m.feed(EV_KEY, 0x130, 1), Some(Button::A));
        assert!(!m.calm(), "sigue pulsado");
        assert_eq!(m.feed(EV_KEY, 0x130, 0), None);
        assert!(m.calm());
        assert_eq!(m.feed(EV_KEY, 0x133, 1), Some(Button::X));
        assert_eq!(m.feed(EV_KEY, BTN_MODE, 1), Some(Button::Guide));
        assert_eq!(m.feed(EV_KEY, 0x2ff, 1), None);
        let mut sony = Map { swapped: true, ..map() };
        assert_eq!(sony.feed(EV_KEY, 0x133, 1), Some(Button::Y));
    }

    #[test]
    fn la_cruceta_y_la_palanca_son_direcciones() {
        let mut m = map();
        assert_eq!(m.feed(EV_ABS, ABS_HAT0X, -1), Some(Button::Left));
        assert_eq!(m.direction(), Some(Button::Left));
        assert_eq!(m.feed(EV_ABS, ABS_HAT0X, 0), None);
        assert_eq!(m.feed(EV_ABS, ABS_Y, 10_000), None, "poco inclinada");
        assert_eq!(m.feed(EV_ABS, ABS_Y, 30_000), Some(Button::Down));
        assert_eq!(m.feed(EV_ABS, ABS_Y, 16_000), None, "no parpadea en el límite");
        assert_eq!(m.direction(), Some(Button::Down));
        assert_eq!(m.feed(EV_ABS, ABS_Y, 0), None);
        assert!(m.calm());
    }

    #[test]
    fn una_direccion_mantenida_se_repite() {
        let start = Instant::now();
        let mut out = Vec::new();
        let first = repeat(None, Some(Button::Down), start, &mut out);
        assert!(out.is_empty(), "la primera ya llegó como pulsación");
        let same = repeat(first, Some(Button::Down), start + HOLD / 2, &mut out);
        assert!(out.is_empty() && same == first);
        let next = repeat(same, Some(Button::Down), start + HOLD, &mut out);
        assert_eq!(out, [Button::Down]);
        assert_eq!(next, Some((Button::Down, start + HOLD + AGAIN)));
        assert_eq!(repeat(next, None, start + HOLD, &mut out), None);
    }
}
