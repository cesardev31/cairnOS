//! Imágenes listas para pintar. Un hilo las lee, las lleva a su tamaño y les da
//! las esquinas; la ventana solo las copia. Se guardan las que están a la vista
//! y pocas más: cada portada ocupa medio mega ya abierta.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use crate::paint::{Canvas, Rect};

const KEEP: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cover,
    /// Fondo grande, oscurecido donde va el texto.
    Hero,
    /// Fondo de toda la pantalla, para poner texto encima.
    Backdrop,
    /// Título: entero, sin recortar.
    Logo,
}

struct Ready {
    canvas: Canvas,
    size: (u32, u32),
    since: Instant,
    used: u64,
}

type Ask = (PathBuf, Kind, (u32, u32));

pub struct Shelf {
    ask: Sender<Ask>,
    got: Receiver<(Ask, Option<Canvas>)>,
    ready: HashMap<PathBuf, Ready>,
    /// Pedidas, o que no se pudieron leer.
    asked: HashMap<PathBuf, (u32, u32)>,
    waiting: usize,
    turn: u64,
    keep: usize,
}

impl Shelf {
    pub fn new() -> Self {
        Self::keeping(KEEP)
    }

    /// Con sitio para `keep` imágenes.
    pub fn keeping(keep: usize) -> Self {
        let (ask, asks) = channel::<Ask>();
        let (give, got) = channel();
        std::thread::spawn(move || {
            for ask in asks {
                let picture = prepare(&ask.0, ask.1, ask.2);
                if give.send((ask, picture)).is_err() {
                    return;
                }
            }
        });
        Self { ask, got, ready: HashMap::new(), asked: HashMap::new(), waiting: 0, turn: 0, keep }
    }

    /// Empieza un dibujo: lo que se pida desde aquí es lo que está a la vista.
    pub fn begin(&mut self) {
        self.turn += 1;
    }

    /// La imagen y cuánto lleva lista (0 a 1), para que aparezca poco a poco.
    /// Al cambiar de tamaño se usa la de antes mientras llega la nueva.
    pub fn get(&mut self, path: &Path, kind: Kind, size: (u32, u32)) -> Option<(&Canvas, f32)> {
        let fresh = self.ready.get(path).is_some_and(|r| r.size == size);
        if !fresh && self.asked.get(path) != Some(&size) {
            self.asked.insert(path.to_path_buf(), size);
            self.waiting += 1;
            let _ = self.ask.send((path.to_path_buf(), kind, size));
        }
        let ready = self.ready.get_mut(path)?;
        ready.used = self.turn;
        Some((&ready.canvas, (ready.since.elapsed().as_secs_f32() / 0.22).min(1.)))
    }

    /// ¿Falta alguna por llegar o por terminar de aparecer?
    pub fn moving(&self) -> bool {
        self.waiting > 0 || self.ready.values().any(|r| r.used == self.turn && r.since.elapsed().as_millis() < 240)
    }

    /// Recoge las que llegaron.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok(((path, _, size), canvas)) = self.got.try_recv() {
            self.waiting = self.waiting.saturating_sub(1);
            any = true;
            // Una más nueva de otro tamaño está en camino.
            if self.asked.get(&path) != Some(&size) {
                continue;
            }
            if let Some(canvas) = canvas {
                let since = self.ready.get(&path).map_or_else(Instant::now, |r| r.since);
                self.ready.insert(path, Ready { canvas, size, since, used: self.turn });
            }
        }
        if self.ready.len() > self.keep {
            let mut ages: Vec<u64> = self.ready.values().map(|r| r.used).collect();
            ages.sort_unstable();
            let old = ages[ages.len() - self.keep].min(self.turn);
            let asked = &mut self.asked;
            self.ready.retain(|path, r| {
                let keep = r.used >= old;
                if !keep {
                    asked.remove(path);
                }
                keep
            });
        }
        any
    }

    /// La biblioteca cambió: las imágenes pueden ser otras.
    pub fn forget(&mut self) {
        self.asked.clear();
        for r in self.ready.values_mut() {
            r.size = (0, 0);
        }
    }

    /// Espera a que lleguen todas: para dibujar una imagen suelta.
    pub fn wait(&mut self) {
        let start = Instant::now();
        while self.waiting > 0 && start.elapsed().as_secs() < 20 {
            self.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for r in self.ready.values_mut() {
            r.since = Instant::now().checked_sub(std::time::Duration::from_secs(1)).unwrap();
        }
    }
}

/// Portadas para la caja de apps. Las pequeñas de «Todas» y las grandes de
/// «Juegos» son dos tamaños de la misma imagen: cada uno en su estante. Con
/// la caja cerrada no queda nada.
#[derive(Default)]
pub struct Covers {
    shelves: std::cell::RefCell<[Option<Shelf>; 2]>,
}

impl crate::launcher::Pictures for Covers {
    fn begin(&self) {
        self.shelves.borrow_mut().iter_mut().flatten().for_each(Shelf::begin);
    }

    fn draw(&self, canvas: &mut Canvas, path: &Path, r: Rect) {
        let mut shelves = self.shelves.borrow_mut();
        let shelf = shelves[usize::from(r.w >= 80.)].get_or_insert_with(Shelf::new);
        if let Some((picture, seen)) = shelf.get(path, Kind::Cover, (r.w as u32, r.h as u32)) {
            canvas.draw_canvas_scaled(picture, r, seen);
        }
    }

    fn moving(&self) -> bool {
        self.shelves.borrow_mut().iter_mut().flatten().fold(false, |any, shelf| shelf.poll() | shelf.moving() | any)
    }

    fn wait(&self) {
        self.shelves.borrow_mut().iter_mut().flatten().for_each(Shelf::wait);
    }

    fn clear(&self) {
        *self.shelves.borrow_mut() = [None, None];
    }
}

fn prepare(path: &Path, kind: Kind, (w, h): (u32, u32)) -> Option<Canvas> {
    let (src, _) = crate::thumbnails::picture(path, 1600)?;
    let (sw, sh, wf, hf) = (src.width as f32, src.height as f32, w as f32, h as f32);
    let ratio = [wf / sw, hf / sh];
    let scale = if kind == Kind::Logo { ratio[0].min(ratio[1]) } else { ratio[0].max(ratio[1]) };
    let (pw, ph) = ((sw * scale).round().max(1.), (sh * scale).round().max(1.));
    let small = crate::app_icons::scale(&src, pw as usize, ph as usize);
    if kind == Kind::Logo {
        return Some(small);
    }
    let mut out = Canvas::new(w as usize, h as usize);
    out.draw_canvas(&small, ((wf - pw) / 2.) as i32, ((hf - ph) * 0.35) as i32);
    if kind == Kind::Hero {
        for (i, px) in out.data.iter_mut().enumerate() {
            let (x, y) = ((i % w as usize) as f32 / wf, (i / w as usize) as f32 / hf);
            // Oscuro a la izquierda y abajo: ahí van el título y los botones.
            let side = 1. - ((x - 0.05) / 0.6).clamp(0., 1.);
            let low = ((y - 0.35) / 0.65).clamp(0., 1.);
            let keep = 1. - (0.78 * side * side * (3. - 2. * side)).max(0.55 * low * low);
            for c in &mut px[..3] {
                *c *= keep;
            }
        }
    }
    if kind == Kind::Backdrop {
        let width = w as usize;
        crate::paint::rows(&mut out.data, width, |y, row| {
            let low = ((y as f32 / hf - 0.3) / 0.7).clamp(0., 1.);
            let top = (1. - y as f32 / hf / 0.16).clamp(0., 1.);
            let shade = (1. - 0.88 * low * low * (3. - 2. * low)) * (1. - 0.45 * top);
            for (x, px) in row.iter_mut().enumerate() {
                let side = 1. - (x as f32 / wf / 0.62).clamp(0., 1.);
                let keep = shade * (1. - 0.72 * side * side * (3. - 2. * side));
                for c in &mut px[..3] {
                    *c *= keep;
                }
                px[3] = 1.;
            }
        });
        return Some(out);
    }
    let radius = if kind == Kind::Hero { 20. } else { crate::launcher::cover_radius(wf) };
    out.mask_rounded(Rect::new(0., 0., wf, hf), radius, 1.);
    Some(out)
}
