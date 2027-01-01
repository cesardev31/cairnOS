//! Cómo se ve la consola. Siempre oscura: el fondo es la imagen del juego elegido. Todo se
//! mide en partes de una pantalla de 768 de alto, para que se lea igual desde lejos en un
//! portátil que en un televisor.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::gamepad::Button;
use super::{By, Console, Hit, Open, Row, Tab, Tile, Value, View};
use crate::desktop_render::TextPainter;
use crate::games::shelf::{Kind, Shelf};
use crate::games::ui::{Games, approach, last_time, lines};
use crate::games::{Art, Game, Source};
use crate::i18n::{tr, trf};
use crate::icon;
use crate::paint::{Canvas, Color, Rect, Shadow};
use crate::preferences::Desktop;
use crate::settings::{Kit, P, ellipsis, style};

const NIGHT: u32 = 0x0a0c17;
/// Margen a los lados.
const SIDE: f32 = 60.;
/// Franjas de arriba (pestañas) y de abajo (ayudas).
const HEAD: f32 = 84.;
const FOOT: f32 = 56.;
const PANEL_W: f32 = 420.;
/// Pasar deprisa por encima de un juego no cambia el fondo.
const REST: Duration = Duration::from_millis(130);

/// Lo que se mueve y las imágenes: nada de esto cambia lo que hace la consola.
pub(super) struct Look {
    kit: Rc<Kit>,
    clock_24h: bool,
    still: bool,
    backdrops: Shelf,
    pictures: Shelf,
    /// Cuánto destaca cada portada (0 a 1), por su clave.
    lift: HashMap<String, f32>,
    /// Desplazamiento de la fila de la portada y de la biblioteca.
    along: f32,
    down: f32,
    /// Resalte de la fila elegida del panel o del sistema.
    row: Option<f32>,
    /// Entrada de la consola y de la pestaña, de 0 a 1.
    shown: f32,
    page: f32,
    back: Backdrop,
    ticked: Instant,
    moving: bool,
    hits: Vec<(Rect, Hit)>,
    /// Memoria del último dibujo: son muchos megas para pedirlos cada vez.
    spare: Vec<[f32; 4]>,
    /// Su tamaño.
    size: (usize, usize),
    /// Lo último dibujado es la espera de un juego y solo le falta girar al aro.
    waiting: bool,
}

/// La imagen de fondo que se ve, la que se va y la que se pidió.
#[derive(Default)]
struct Backdrop {
    now: Option<PathBuf>,
    old: Option<PathBuf>,
    mix: f32,
    wanted: Option<(Option<PathBuf>, Instant)>,
}

impl Look {
    pub fn new(prefs: &Desktop) -> Self {
        let dark = Desktop { mode: crate::preferences::Mode::Dark, ..prefs.clone() };
        // Sobre fotos oscuras el acento tal cual se pierde.
        let kit = Kit::new(&crate::preferences::theme(&dark));
        Self {
            kit: Rc::new(Kit { accent: kit.accent.mix(Color::WHITE, 0.72), ..kit }),
            clock_24h: prefs.clock_24h,
            still: prefs.reduced_motion,
            backdrops: Shelf::keeping(3),
            pictures: Shelf::new(),
            lift: HashMap::new(),
            along: 0.,
            down: 0.,
            row: None,
            shown: 0.,
            page: 1.,
            back: Backdrop { mix: 1., ..Backdrop::default() },
            ticked: Instant::now(),
            moving: false,
            hits: Vec::new(),
            spare: Vec::new(),
            waiting: false,
            size: (0, 0),
        }
    }

    /// Ya estaba ahí: sin movimiento de entrada.
    pub fn arrive(&mut self) {
        self.shown = 1.;
        self.page = 1.;
    }

    pub fn appear(&mut self) {
        self.shown = 0.;
        self.page = 1.;
        self.row = None;
        self.along = 0.;
        self.down = 0.;
        self.ticked = Instant::now();
    }

    pub fn turned(&mut self) {
        self.page = 0.;
        self.row = None;
    }

    pub fn at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, hit)| *hit)
    }

    /// Sin movimientos: cada cosa, en su sitio final.
    pub fn settled(&mut self) {
        self.still = true;
    }

    #[cfg(test)]
    pub fn hits(&self) -> &[(Rect, Hit)] {
        &self.hits
    }
}

fn shade(color: Color, seen: f32) -> Color {
    color.with_alpha(color.a * seen)
}

/// Tiempo corto: «42 min», «1 h 5 min».
fn spent(minutes: u32) -> String {
    crate::controls::duration(minutes.max(1))
}

impl Console {
    /// ¿Hay que seguir dibujando aunque no pase nada?
    pub fn moving(&self) -> bool {
        self.look.moving
    }

    /// Mientras se abre un juego el equipo está ocupado con él: solo se dibuja el aro que
    /// gira, sobre la imagen ya hecha. Devuelve su sitio y sus puntos.
    pub fn spin(&mut self, now: Instant, text: &mut dyn TextPainter) -> Option<((usize, usize), Canvas)> {
        let (_, since) = self.opening.as_ref().filter(|_| self.look.waiting && !self.look.moving)?;
        let (w, h) = self.look.size;
        if self.look.spare.len() != w * h {
            return None;
        }
        let u = h as f32 / 768.;
        let (x, y) = ring_place(w as f32, h as f32);
        let side = (48. * u).ceil() as usize;
        let (left, top) = (x as usize - side / 2, y as usize - side / 2);
        let mut c = Canvas::new(side, side);
        for (n, row) in c.data.chunks_exact_mut(side).enumerate() {
            let from = (top + n) * w + left;
            row.copy_from_slice(&self.look.spare[from..from + side]);
        }
        let kit = self.look.kit.clone();
        let mut p = P { c: &mut c, t: text, k: &kit };
        p.ring(x - left as f32, y - top as f32, 17. * u, None, now.duration_since(*since).as_secs_f32());
        Some(((left, top), c))
    }

    /// ¿Gira el aro sobre una imagen ya hecha?
    pub fn spinning(&self) -> bool {
        self.opening.is_some() && self.look.waiting && !self.look.moving
    }

    /// Recoge las imágenes que llegaron.
    pub fn poll(&mut self) -> bool {
        self.look.backdrops.poll() | self.look.pictures.poll()
    }

    /// Suelta las imágenes: con la consola quitada no hacen falta.
    pub fn rest(&mut self) {
        self.look.backdrops = Shelf::keeping(3);
        self.look.pictures = Shelf::new();
        self.look.back = Backdrop { mix: 1., ..Backdrop::default() };
        self.look.spare = Vec::new();
    }

    /// Devuelve la memoria de un dibujo ya enseñado.
    pub fn recycle(&mut self, canvas: Canvas) {
        self.look.size = (canvas.width, canvas.height);
        self.look.spare = canvas.data;
    }

    /// Como se verá al volver: en su sitio final, con las imágenes que ya hay.
    pub fn still(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let still = std::mem::replace(&mut self.look.still, true);
        let canvas = self.paint(w, h, text);
        self.look.still = still;
        canvas
    }

    /// Espera las imágenes y termina los movimientos: para una imagen suelta.
    pub fn settle(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        self.look.settled();
        for _ in 0..3 {
            let canvas = self.paint(w, h, text);
            self.recycle(canvas);
            std::thread::sleep(REST);
            self.look.backdrops.wait();
            self.look.pictures.wait();
        }
        self.paint(w, h, text)
    }

    pub fn paint(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas {
        let now = Instant::now();
        let dt = now.duration_since(self.look.ticked).as_secs_f32().clamp(0., 0.05);
        self.look.ticked = now;
        self.look.hits.clear();
        self.look.waiting = false;
        self.look.backdrops.begin();
        self.look.pictures.begin();
        let speed = if self.look.still { f32::INFINITY } else { 1. };
        let mut moving = step(&mut self.look.shown, 1., dt, 13. * speed);
        moving |= step(&mut self.look.page, 1., dt, 15. * speed);
        let mut c = Canvas::recycled(std::mem::take(&mut self.look.spare), w as usize, h as usize);
        let u = h as f32 / 768.;
        let kit = self.look.kit.clone();
        let mut p = P { c: &mut c, t: text, k: &kit };
        let size = (w as f32, h as f32);
        moving |= match self.view {
            View::Panel => self.paint_panel(&mut p, size, u, dt * speed),
            View::Switch => self.paint_cards(&mut p, size, u, dt * speed),
            View::Home => self.paint_home(&mut p, size, u, dt * speed, now),
        };
        self.paint_toast(&mut p, size, u);
        self.look.moving = moving | self.look.backdrops.moving() | self.look.pictures.moving();
        c
    }

    // ── Portada ─────────────────────────────────────────────────────────

    fn paint_home(&mut self, p: &mut P, (w, h): (f32, f32), u: f32, dt: f32, now: Instant) -> bool {
        let tiles = self.tiles();
        let chosen = match self.tab {
            Tab::Library => self.games.get(self.cell),
            _ => match &tiles[self.tile] {
                Tile::Game(i) => self.games.get(*i),
                _ => None,
            },
        };
        let shown = self.opening().and_then(|id| self.game(id)).or(chosen).cloned();
        let mut moving = self.paint_backdrop(p, (w, h), shown.as_ref(), dt, now);
        if let (Some(game), Some((_, since))) = (&shown, &self.opening) {
            let waited = now.duration_since(*since);
            return self.paint_opening(p, (w, h), u, game, waited) | moving;
        }
        let seen = self.look.page;
        match self.tab {
            Tab::Now => moving |= self.paint_now(p, (w, h), u, dt, &tiles, seen),
            Tab::Library => moving |= self.paint_library(p, (w, h), u, dt, seen),
            Tab::System => {
                let width = (680. * u).min(w - 2. * SIDE * u);
                let rows = self.rows();
                let top = (HEAD + 24.) * u;
                let row_h = ((h - top - FOOT * u) / rows.len() as f32).min(64. * u);
                let area = Rect::new(SIDE * u, top, width, row_h);
                moving |= self.paint_rows(p, area, u, dt, &rows);
            }
        }
        self.paint_head(p, w, u);
        self.paint_hints(p, (w, h), u);
        moving
    }

    fn paint_backdrop(&mut self, p: &mut P, (w, h): (f32, f32), game: Option<&Game>, dt: f32, now: Instant) -> bool {
        let all = Rect::new(0., 0., w, h);
        p.c.data.fill([0.; 4]);
        let night = Color::hex(NIGHT);
        let tint = game.map_or(p.k.accent, |g| crate::desktop_render::app_hue(&g.id)).mix(night, 0.2);
        p.c.fill_rect_vgradient(all, &[(0., tint), (0.75, night), (1., night)]);
        let want = game.and_then(|g| g.art.hero.clone());
        let back = &mut self.look.back;
        if want != back.now {
            match &back.wanted {
                Some((w, since)) if *w == want => {
                    if now.duration_since(*since) >= REST || back.now.is_none() {
                        back.old = std::mem::replace(&mut back.now, want);
                        back.mix = 0.;
                        back.wanted = None;
                    }
                }
                _ => back.wanted = Some((want, now)),
            }
        } else {
            back.wanted = None;
        }
        let size = (w as u32, h as u32);
        // En la biblioteca y en el sistema lo importante es otra cosa.
        let dim = match self.tab {
            _ if self.opening.is_some() => 1.,
            Tab::Now => 1.,
            Tab::Library => 0.32,
            Tab::System => 0.2,
        };
        let ready = back.now.as_ref().is_none_or(|n| self.look.backdrops.get(n, Kind::Backdrop, size).is_some());
        if ready {
            step(&mut back.mix, 1., dt, 7.);
        }
        let mix = back.mix;
        if mix < 1. && let Some((old, seen)) = back.old.as_ref().and_then(|o| self.look.backdrops.get(o, Kind::Backdrop, size)) {
            p.c.draw_canvas_scaled(old, all, seen * dim);
        }
        if let Some((new, _)) = back.now.as_ref().and_then(|n| self.look.backdrops.get(n, Kind::Backdrop, size)) {
            p.c.draw_canvas_scaled(new, all, mix * dim);
        } else if back.now.is_none() && mix < 1. {
            p.c.fill_rect(all, night.with_alpha(mix * 0.5));
        }
        mix < 1. || back.wanted.is_some()
    }

    fn paint_now(&mut self, p: &mut P, (w, h): (f32, f32), u: f32, dt: f32, tiles: &[Tile], seen: f32) -> bool {
        let (x, tall) = (SIDE * u, 212. * u);
        let (wide, gap) = ((tall / 1.5).round(), 18. * u);
        let top = h - FOOT * u - tall - 22. * u;
        // La elegida queda entera a la vista, con un poco de la siguiente.
        let room = w - 2. * x;
        let at = self.tile as f32 * (wide + gap);
        let last = (tiles.len() as f32 * (wide + gap) - gap - room).max(0.);
        let goal = (at - room + 2. * wide).clamp(0., last).min(at).max(self.look.along.min(at).min(last));
        let mut moving = step(&mut self.look.along, goal, dt, 14.);
        for (n, tile) in tiles.iter().enumerate() {
            let key = self.key(tile).unwrap_or_default();
            let on = n == self.tile;
            moving |= step(self.look.lift.entry(key.clone()).or_insert(0.), if on { 1. } else { 0. }, dt, 16.);
            let lift = self.look.lift[&key];
            let r = Rect::new(x + n as f32 * (wide + gap) - self.look.along, top + (1. - seen) * 30. * u, wide, tall);
            if r.x > w + gap || r.x + r.w < -gap {
                continue;
            }
            let grow = (lift - 0.5) * 0.07;
            let big = Rect::new(r.x - r.w * grow, r.y - r.h * grow - lift * 4. * u, r.w * (1. + 2. * grow), r.h * (1. + 2. * grow));
            let open = self.tile_window(tile).is_some();
            match tile {
                Tile::Game(i) => {
                    let game = self.games[*i].clone();
                    self.paint_cover(p, &game, (wide, tall), big, u, seen * (0.72 + 0.28 * lift));
                }
                Tile::Window(i) => {
                    let game = stranger(&self.open[*i]);
                    self.paint_cover(p, &game, (wide, tall), big, u, seen * (0.72 + 0.28 * lift));
                }
                Tile::All => {
                    p.c.fill_rounded(big, 14. * u, Color::WHITE.with_alpha(0.1 * seen));
                    let s = 34. * u;
                    icon::draw(p.c, "LayoutGrid", Rect::new(big.x + (big.w - s) / 2., big.y + big.h / 2. - s, s, s), 1.8, Color::WHITE.with_alpha(seen));
                    p.text_c(big.x + big.w / 2., big.y + big.h / 2. + 28. * u, tr("Ver todos"), 15. * u, 600., Color::WHITE.with_alpha(seen));
                }
            }
            if open {
                badge(p, big, u, tr("Abierto"));
            }
            ring(p, big, 14. * u, u, lift * seen);
            self.look.hits.push((clip(r, w, h), Hit::Tile(n)));
        }
        self.look.lift.retain(|_, v| *v > 0.);
        let tile = tiles[self.tile].clone();
        self.paint_chosen(p, (x, top - 34. * u, w), u, &tile, seen);
        moving
    }

    /// Título, datos y botón del elegido, de abajo arriba desde `floor`.
    fn paint_chosen(&mut self, p: &mut P, (x, floor, w): (f32, f32, f32), u: f32, tile: &Tile, seen: f32) {
        let ink = Color::WHITE.with_alpha(seen);
        let x = x + (1. - seen) * 18. * u;
        let (game, window) = match tile {
            Tile::Game(i) => (self.games[*i].clone(), self.tile_window(tile)),
            Tile::Window(i) => (stranger(&self.open[*i]), Some(self.open[*i].window)),
            Tile::All if self.games.is_empty() => {
                p.text(x, floor - 60. * u, tr("Aún no hay juegos"), 34. * u, 700., ink);
                p.text(x, floor - 24. * u, tr("Los que instales con Steam, Epic Games o Xbox aparecen aquí solos."), 16. * u, 400., ink.with_alpha(0.75 * seen));
                return;
            }
            Tile::All => {
                p.text(x, floor - 24. * u, tr("Todos los juegos"), 40. * u, 700., ink);
                return;
            }
        };
        let label = if window.is_some() || game.last_played > 0 { tr("Seguir jugando") } else { tr("Jugar") };
        let high = 46. * u;
        let mark = glyph_width(p, self.by, Button::A, u);
        let wide = p.t.measure(label, style(16. * u, 700., ink)) + mark + 48. * u;
        let button = Rect::new(x, floor - high, wide, high);
        p.c.fill_rounded(button, high / 2., Color::WHITE.with_alpha(0.95 * seen));
        let at = button.x + 13. * u;
        glyph(p, self.by, Button::A, (at, button.y + high / 2.), u, seen);
        p.text(at + mark + 11. * u, button.y + high / 2. + 5.8 * u, label, 16. * u, 700., Color::hex(NIGHT).with_alpha(seen));
        self.look.hits.push((button, Hit::Play));
        let mut right = button.x + wide + 20. * u;
        if window.is_some() {
            let sure = self.confirm.is_some_and(|(row, _)| row == Row::CloseGame);
            let label = self.row_label(Row::CloseGame);
            right += glyph(p, self.by, Button::Y, (right, button.y + high / 2.), u, seen) + 10. * u;
            p.text(right, button.y + high / 2. + 5.5 * u, &label, 15. * u, 600., if sure { Color::hex(0xff9b9b) } else { ink });
        }
        let mut facts: Vec<String> = game.source.store().map(str::to_string).into_iter().collect();
        facts.extend(match (window, self.played) {
            (Some(w), Some(played)) if self.open.first().is_some_and(|o| o.window == w) => Some(trf("Llevas {}", &[&spent(played.minutes)])),
            _ => last_time(game.last_played, self.look.clock_24h),
        });
        if game.size > 0 {
            facts.push(crate::settings::fmt_bytes(game.size));
        }
        let room = (w * 0.5).min(700. * u);
        let facts = ellipsis(p.t, &facts.join("  ·  "), room, 15. * u, 500.);
        p.text(x, button.y - 20. * u, &facts, 15. * u, 500., ink.with_alpha(0.8 * seen));
        let floor = button.y - 52. * u;
        let fits = (room.min(430. * u) as u32, (floor - (HEAD + 10.) * u).clamp(60., 170. * u) as u32);
        if let Some((logo, ready)) = game.art.logo.as_ref().and_then(|l| self.look.pictures.get(l, Kind::Logo, fits)) {
            let at = Rect::new(x, floor - logo.height as f32, logo.width as f32, logo.height as f32);
            p.c.draw_canvas_scaled(logo, at, ready * seen);
            return;
        }
        let size = 46. * u;
        let title = lines(p.t, &game.name, room, size, 700., 3);
        let mut y = floor - (title.len() as f32 - 1.) * size * 1.1 - 4. * u;
        for line in &title {
            p.text(x, y, line, size, 700., ink);
            y += size * 1.1;
        }
    }

    fn paint_cover(&mut self, p: &mut P, game: &Game, size: (f32, f32), r: Rect, u: f32, seen: f32) {
        p.c.drop_shadow(r, 14. * u, Shadow { offset_x: 0., offset_y: 10. * u, blur: 26. * u, spread: -6. * u, color: Color::BLACK.with_alpha(0.5 * seen) });
        let picture = game.art.cover.as_ref().and_then(|c| self.look.pictures.get(c, Kind::Cover, (size.0 as u32, size.1 as u32)));
        if picture.as_ref().is_none_or(|x| x.1 < 1.) {
            Games::plain_cover(p, game, &game.art.cover, r, 12. * u);
        }
        if let Some((picture, ready)) = picture {
            p.c.draw_canvas_scaled(picture, r, ready * seen);
        } else if game.art.cover.is_none() {
            let size = 18. * u;
            let mut y = r.y + r.h / 2. - 6. * u;
            for line in lines(p.t, &game.name, r.w - 24. * u, size, 700., 4) {
                p.text_c(r.x + r.w / 2., y, &line, size, 700., Color::WHITE.with_alpha(seen));
                y += size * 1.25;
            }
        }
        p.c.stroke_rounded(r, 12. * u, 1., Color::WHITE.with_alpha(0.1 * seen));
    }

    /// La espera, sin el aro: lo pone [`Console::spin`] encima. `true` mientras aparece.
    fn paint_opening(&mut self, p: &mut P, (w, h): (f32, f32), u: f32, game: &Game, waited: Duration) -> bool {
        self.look.waiting = true;
        let seen = (waited.as_secs_f32() / 0.35).min(1.);
        p.c.fill_rect(Rect::new(0., 0., w, h), Color::hex(NIGHT).with_alpha(0.5 * seen));
        let middle = h * 0.44;
        let fits = ((w * 0.42) as u32, (h * 0.24) as u32);
        if let Some((logo, ready)) = game.art.logo.as_ref().and_then(|l| self.look.pictures.get(l, Kind::Logo, fits)) {
            let (lw, lh) = (logo.width as f32, logo.height as f32);
            p.c.draw_canvas_scaled(logo, Rect::new((w - lw) / 2., middle - lh / 2., lw, lh), ready * seen);
        } else {
            let size = 48. * u;
            let mut y = middle;
            for line in lines(p.t, &game.name, w * 0.7, size, 700., 2) {
                p.text_c(w / 2., y, &line, size, 700., Color::WHITE.with_alpha(seen));
                y += size * 1.15;
            }
        }
        if seen < 1. {
            let (x, y) = ring_place(w, h);
            p.ring(x, y, 17. * u, None, waited.as_secs_f32());
        }
        p.text_c(w / 2., h * 0.68 + 54. * u, tr("Abriendo…"), 16. * u, 600., Color::WHITE.with_alpha(0.85 * seen));
        hints(p, self.by, &[(Button::B, if self.peek { tr("Ver qué pasa") } else { tr("Atrás") })], (w, h), u, seen);
        seen < 1.
    }

    // ── Biblioteca ──────────────────────────────────────────────────────

    fn paint_library(&mut self, p: &mut P, (w, h): (f32, f32), u: f32, dt: f32, seen: f32) -> bool {
        if self.games.is_empty() {
            p.text_c(w / 2., h / 2., tr("Aún no hay juegos"), 30. * u, 700., Color::WHITE.with_alpha(seen));
            return false;
        }
        let (side, gap, name) = (SIDE * u, 24. * u, 34. * u);
        let room = w - 2. * side;
        let columns = ((room + gap) / (150. * u + gap)).floor().max(2.);
        self.columns = columns as usize;
        let wide = ((room + gap) / columns - gap).floor();
        let tall = (wide * 1.5).round();
        let (top, floor) = ((HEAD + 16.) * u, h - FOOT * u);
        let pitch = tall + name + gap;
        let row = (self.cell / self.columns) as f32;
        let rows = self.games.len().div_ceil(self.columns) as f32;
        let most = (rows * pitch - (floor - top) + 8. * u).max(0.);
        let goal = self.look.down.clamp((row * pitch + tall + name + 14. * u - (floor - top)).max(0.), row * pitch).min(most);
        let mut moving = step(&mut self.look.down, goal, dt, 14.);
        // Lo que se sale por arriba y por abajo se tapa con el fondo de antes.
        let line = p.c.width;
        let (head, foot) = ((top - 12. * u) as usize * line, floor as usize * line);
        let (above, below) = (p.c.data[..head].to_vec(), p.c.data[foot..].to_vec());
        for n in 0..self.games.len() {
            let (column, r) = ((n % self.columns) as f32, (n / self.columns) as f32);
            let r = Rect::new(side + column * (wide + gap), top + r * pitch - self.look.down + (1. - seen) * 24. * u, wide, tall);
            let game = self.games[n].clone();
            let on = n == self.cell;
            let lift = self.look.lift.entry(game.id.clone()).or_insert(0.);
            moving |= step(lift, if on { 1. } else { 0. }, dt, 16.);
            let lift = *lift;
            if r.y > h || r.y + r.h + name < 0. {
                continue;
            }
            let grow = lift * 0.022;
            let big = Rect::new(r.x - r.w * grow, r.y - r.h * grow, r.w * (1. + 2. * grow), r.h * (1. + 2. * grow));
            self.paint_cover(p, &game, (wide, tall), big, u, seen * (0.8 + 0.2 * lift));
            if self.window_of(&game).is_some() {
                badge(p, big, u, tr("Abierto"));
            }
            ring(p, big, 14. * u, u, lift * seen);
            let label = ellipsis(p.t, &game.name, wide, 14. * u, 600.);
            p.text(r.x, r.y + r.h + 24. * u, &label, 14. * u, 600., Color::WHITE.with_alpha((0.62 + 0.38 * lift) * seen));
            let (from, to) = (r.y.max(top), (r.y + r.h).min(floor));
            if to > from {
                self.look.hits.push((Rect::new(r.x, from, r.w, to - from), Hit::Cell(n)));
            }
        }
        self.look.lift.retain(|_, v| *v > 0.);
        p.c.data[..head].copy_from_slice(&above);
        p.c.data[foot..].copy_from_slice(&below);
        moving
    }

    // ── Filas: el sistema y el panel ────────────────────────────────────

    /// `area` es la primera fila; las demás van debajo.
    fn paint_rows(&mut self, p: &mut P, area: Rect, u: f32, dt: f32, rows: &[Row]) -> bool {
        let goal = self.row as f32;
        let at = self.look.row.get_or_insert(goal);
        let moving = step(at, goal, dt, 22.);
        let gap = 6. * u;
        let mark = Rect::new(area.x, area.y + *at * area.h, area.w, area.h - gap);
        p.c.fill_rounded(mark, 14. * u, Color::WHITE.with_alpha(0.13));
        p.c.stroke_rounded(mark, 14. * u, 1.5 * u, p.k.accent.with_alpha(0.9));
        for (n, row) in rows.iter().enumerate() {
            let r = Rect::new(area.x, area.y + n as f32 * area.h, area.w, area.h - gap);
            let on = n == self.row;
            let middle = r.y + r.h / 2.;
            let base = middle + 5.6 * u;
            let sure = self.confirm.is_some_and(|(c, _)| c == *row);
            let ends = matches!(row, Row::CloseGame | Row::Power(_));
            let ink = match (sure, on) {
                (true, _) => Color::hex(0xff9b9b),
                (_, true) => Color::WHITE,
                _ => Color::WHITE.with_alpha(if ends { 0.66 } else { 0.82 }),
            };
            let s = 20. * u;
            icon::draw(p.c, self.row_icon(*row), Rect::new(r.x + 18. * u, middle - s / 2., s, s), 2. * u.min(1.6), ink);
            let x = r.x + 54. * u;
            let value = self.row_value(*row);
            let room = match value {
                Value::None => r.w - 72. * u,
                _ => r.w * 0.44,
            };
            let label = ellipsis(p.t, &self.row_label(*row), room, 16. * u, 600.);
            p.text(x, base, &label, 16. * u, 600., ink);
            let end = r.x + r.w - 20. * u;
            match value {
                Value::None => {}
                Value::Level(level, muted) => {
                    let number = if muted { "–".to_string() } else { level.to_string() };
                    p.text_r(end, base, &number, 15. * u, 600., ink);
                    let track = Rect::new(r.x + r.w * 0.52, middle - 3. * u, r.w * 0.48 - 66. * u, 6. * u);
                    p.c.fill_rounded(track, 3. * u, Color::WHITE.with_alpha(0.18));
                    let fill = Rect::new(track.x, track.y, (track.w * f32::from(level) / 100.).max(6. * u), track.h);
                    p.c.fill_rounded(fill, 3. * u, if muted { Color::WHITE.with_alpha(0.3) } else { p.k.accent });
                    if on {
                        p.c.fill_circle(fill.x + fill.w, middle, 8. * u, Color::WHITE);
                    }
                }
                Value::Choice(label) => {
                    let label = &ellipsis(p.t, &label, r.w * 0.38, 15. * u, 600.);
                    let wide = p.t.measure(label, style(15. * u, 600., ink));
                    // Las flechas solo en la elegida: es la que se cambia con ellas.
                    let (s, room) = (16. * u, if on { 24. * u } else { 0. });
                    p.text(end - room - wide, base, label, 15. * u, 600., ink);
                    if on {
                        for (name, x) in [("ChevronRight", end - s), ("ChevronLeft", end - 2. * room - wide)] {
                            icon::draw(p.c, name, Rect::new(x, middle - s / 2., s, s), 2.2 * u.min(1.6), ink);
                        }
                    }
                }
            }
            self.look.hits.push((r, Hit::Row(n)));
        }
        moving
    }

    fn row_icon(&self, row: Row) -> &'static str {
        match row {
            Row::Resume => "Play",
            Row::Volume if self.status.volume.is_some_and(|v| v.muted || v.percent == 0) => "VolumeX",
            Row::Volume => "Volume2",
            Row::Brightness => "Sun",
            Row::Meter => "Activity",
            Row::Profile => self.status.profile.map_or("Gauge", |p| p.icon()),
            Row::Switch(_) => "Gamepad2",
            Row::Home => "LayoutGrid",
            Row::CloseGame => "X",
            Row::Power(power) => power.icon(),
            Row::Desktop => "LogOut",
            Row::Screen => "Gamepad2",
            Row::Others => if self.dark { "Moon" } else { "Monitor" },
        }
    }

    fn paint_panel(&mut self, p: &mut P, (w, h): (f32, f32), u: f32, dt: f32) -> bool {
        let seen = self.look.shown;
        // Oscurece más del lado del panel; el juego se sigue viendo.
        let width = p.c.width as f32;
        crate::paint::rows(&mut p.c.data, width as usize, |_, row| {
            for (x, px) in row.iter_mut().enumerate() {
                px[3] = (0.62 - 0.4 * (x as f32 / width)) * seen;
            }
        });
        self.look.hits.push((Rect::new(0., 0., w, h), Hit::Out));
        let edge = 18. * u;
        let r = Rect::new(edge - (1. - seen) * 60. * u, edge, (PANEL_W * u).min(w - 2. * edge), h - 2. * edge);
        p.c.fill_rounded(r, 26. * u, Color::hex(NIGHT).with_alpha(0.93 * seen));
        p.c.stroke_rounded(r, 26. * u, 1., Color::WHITE.with_alpha(0.1 * seen));
        let pad = 20. * u;
        let front = self.front_open().cloned();
        let game = front.as_ref().map(|o| o.game.as_ref().and_then(|id| self.game(id)).cloned().unwrap_or_else(|| stranger(o)));
        let mut y = r.y + pad;
        if let Some(game) = &game {
            let cover = Rect::new(r.x + pad, y, 60. * u, 90. * u);
            match front.as_ref().and_then(|o| o.app.as_ref()) {
                Some((id, name)) => {
                    let side = 64. * u;
                    crate::desktop_render::draw_app_icon(p.c, Rect::new(cover.x - 2. * u, cover.y + 8. * u, side, side), id, name, p.t);
                }
                None => self.paint_cover(p, game, (cover.w, cover.h), cover, u * 0.7, seen),
            }
            let x = cover.x + cover.w + 18. * u;
            let room = r.x + r.w - pad - x;
            let title = lines(p.t, &game.name, room, 21. * u, 700., 2);
            let mut line = y + if title.len() > 1 { 26. } else { 38. } * u;
            for l in &title {
                p.text(x, line, l, 21. * u, 700., Color::WHITE.with_alpha(seen));
                line += 25. * u;
            }
            if let Some(played) = self.played.filter(|_| !self.front_app()) {
                let facts = match played.fps {
                    0 => trf("Llevas {}", &[&spent(played.minutes)]),
                    fps => trf("Llevas {} · {} FPS de media", &[&spent(played.minutes), &fps]),
                };
                let facts = ellipsis(p.t, &facts, room, 13.5 * u, 500.);
                p.text(x, line, &facts, 13.5 * u, 500., Color::WHITE.with_alpha(0.7 * seen));
            }
            y += 90. * u + 18. * u;
        }
        let rows = self.rows();
        let foot = 96. * u;
        let row_h = ((r.y + r.h - foot - y) / rows.len() as f32).min(56. * u);
        let moving = self.paint_rows(p, Rect::new(r.x + 12. * u, y, r.w - 24. * u, row_h), u, dt, &rows);
        // Abajo: la hora, la batería y qué botón hace qué.
        let line = r.y + r.h - 58. * u;
        p.c.fill_rect(Rect::new(r.x + pad, line - 24. * u, r.w - 2. * pad, 1.), Color::WHITE.with_alpha(0.1 * seen));
        p.text(r.x + pad, line + 6. * u, &self.time(), 17. * u, 700., Color::WHITE.with_alpha(seen));
        self.paint_battery(p, r.x + r.w - pad, line, u);
        let mut x = r.x + pad;
        for (button, label) in [(Button::A, tr("Elegir")), (Button::B, self.back_label())] {
            x += glyph(p, self.by, button, (x, line + 32. * u), u * 0.86, seen) + 9. * u;
            x = p.text(x, line + 36.6 * u, label, 13. * u, 500., Color::WHITE.with_alpha(0.75 * seen)) + 18. * u;
        }
        moving
    }

    fn back_label(&self) -> &'static str {
        if self.front_app() { tr("Volver") } else { tr("Volver al juego") }
    }

    // ── Lo abierto ──────────────────────────────────────────────────────

    /// Una tarjeta por ventana, en el centro, sobre lo que haya.
    fn paint_cards(&mut self, p: &mut P, (w, h): (f32, f32), u: f32, dt: f32) -> bool {
        let seen = self.look.shown;
        p.c.data.fill([0., 0., 0., 0.72 * seen]);
        self.look.hits.push((Rect::new(0., 0., w, h), Hit::Out));
        let (wide, tall, gap) = ((188. * u).round(), (282. * u).round(), 26. * u);
        let count = self.cards.len() as f32;
        let whole = count * (wide + gap) - gap;
        let x = SIDE * u;
        let room = w - 2. * x;
        // Las que caben, centradas; si no, se corren para que se vea la elegida.
        let at = self.card as f32 * (wide + gap);
        let last = (whole - room).max(0.);
        let goal = (at - room + wide + gap).clamp(0., last).max(self.look.along.min(at).min(last));
        let moving = step(&mut self.look.along, goal, dt, 14.);
        let left = if whole <= room { (w - whole) / 2. } else { x - self.look.along };
        let top = (h - tall) / 2. - 18. * u + (1. - seen) * 24. * u;
        p.text_c(w / 2., top - 46. * u, tr("Abierto ahora"), 24. * u, 700., Color::WHITE.with_alpha(seen));
        for n in 0..self.cards.len() {
            let open = self.cards[n].clone();
            let r = Rect::new(left + n as f32 * (wide + gap), top, wide, tall);
            if r.x > w || r.x + r.w < 0. {
                continue;
            }
            let on = n == self.card;
            let dim = seen * if on { 1. } else { 0.7 };
            match &open.app {
                Some((id, name)) => {
                    p.c.fill_rounded(r, 14. * u, Color::hex(0x23273f).with_alpha(dim));
                    let side = 92. * u;
                    crate::desktop_render::draw_app_icon(p.c, Rect::new(r.x + (r.w - side) / 2., r.y + (r.h - side) / 2., side, side), id, name, p.t);
                }
                None => {
                    let game = open.game.as_ref().and_then(|id| self.game(id)).cloned().unwrap_or_else(|| stranger(&open));
                    self.paint_cover(p, &game, (wide, tall), r, u, dim);
                }
            }
            if Some(open.window) == self.front {
                badge(p, r, u, tr("En pantalla"));
            }
            if on {
                ring(p, r, 14. * u, u, seen);
            }
            let label = ellipsis(p.t, &self.name_of(&open), wide, 15. * u, 600.);
            p.text_c(r.x + r.w / 2., r.y + r.h + 32. * u, &label, 15. * u, 600., Color::WHITE.with_alpha(dim));
            self.look.hits.push((clip(r, w, h), Hit::Card(n)));
        }
        let close = self.confirm.is_some() || self.chosen_window().is_some_and(|w| self.deaf(w));
        let close = if close { self.row_label(Row::CloseGame) } else { tr("Cerrar").to_string() };
        hints(p, self.by, &[(Button::A, tr("Elegir")), (Button::Y, &close), (Button::B, tr("Volver"))], (w, h), u, seen);
        moving
    }

    // ── Franjas ─────────────────────────────────────────────────────────

    fn time(&self) -> String {
        crate::clock::time(crate::clock::local_time(), self.look.clock_24h)
    }

    /// Batería terminada en `right`; devuelve dónde empieza.
    fn paint_battery(&self, p: &mut P, right: f32, middle: f32, u: f32) -> f32 {
        let Some(b) = self.status.battery else { return right };
        let text = format!("{} %", b.percent);
        let ink = if b.percent <= 15 && !b.charging && !b.full { Color::hex(0xff9b9b) } else { Color::WHITE.with_alpha(0.9) };
        let wide = p.t.measure(&text, style(15. * u, 600., ink));
        p.text(right - wide, middle + 5.4 * u, &text, 15. * u, 600., ink);
        let name = if b.charging { "BatteryCharging" } else if b.percent > 70 { "BatteryFull" } else if b.percent > 25 { "BatteryMedium" } else { "BatteryLow" };
        let s = 21. * u;
        let x = right - wide - 8. * u - s;
        icon::draw(p.c, name, Rect::new(x, middle - s / 2., s, s), 1.9 * u.min(1.6), ink);
        x
    }

    fn paint_head(&mut self, p: &mut P, w: f32, u: f32) {
        let middle = 44. * u;
        let mark = 26. * u;
        crate::topbar::draw_cairn_mark(p.c, Rect::new(SIDE * u, middle - mark / 2., mark, mark), 1.);
        let mut x = SIDE * u + mark + 26. * u;
        x += glyph(p, self.by, Button::Lb, (x, middle), u, 0.8) + 26. * u;
        for tab in Tab::ALL {
            let on = tab == self.tab;
            let wide = p.t.measure(tab.label(), style(17. * u, 700., Color::WHITE));
            p.text(x, middle + 6. * u, tab.label(), 17. * u, 700., Color::WHITE.with_alpha(if on { 1. } else { 0.56 }));
            if on {
                p.c.fill_rounded(Rect::new(x + wide / 2. - 11. * u, middle + 15. * u, 22. * u, 3. * u), 1.5 * u, p.k.accent);
            }
            self.look.hits.push((Rect::new(x - 12. * u, middle - 22. * u, wide + 24. * u, 46. * u), Hit::Tab(tab)));
            x += wide + 30. * u;
        }
        glyph(p, self.by, Button::Rb, (x - 4. * u, middle), u, 0.8);
        let right = w - SIDE * u;
        let time = self.time();
        let wide = p.t.measure(&time, style(18. * u, 700., Color::WHITE));
        p.text(right - wide, middle + 6.4 * u, &time, 18. * u, 700., Color::WHITE);
        self.paint_battery(p, right - wide - 24. * u, middle, u);
    }

    fn paint_hints(&mut self, p: &mut P, size: (f32, f32), u: f32) {
        let mut list = vec![(Button::A, tr("Elegir"))];
        if self.tab != Tab::Now {
            list.push((Button::B, tr("Atrás")));
        }
        if !self.open.is_empty() {
            list.push((Button::Guide, tr("Volver al juego")));
        }
        hints(p, self.by, &list, size, u, 1.);
    }

    fn paint_toast(&mut self, p: &mut P, (w, h): (f32, f32), u: f32) {
        let Some((text, _)) = &self.toast else { return };
        let text = ellipsis(p.t, text, w * 0.7, 16. * u, 600.);
        let wide = p.t.measure(&text, style(16. * u, 600., Color::WHITE)) + 48. * u;
        let r = Rect::new((w - wide) / 2., h - 132. * u, wide, 48. * u);
        p.c.fill_rounded(r, 24. * u, Color::hex(0x23273f));
        p.c.stroke_rounded(r, 24. * u, 1., Color::WHITE.with_alpha(0.14));
        p.text_c(w / 2., r.y + 30. * u, &text, 16. * u, 600., Color::WHITE);
    }
}

/// Centro del aro de la espera.
fn ring_place(w: f32, h: f32) -> (f32, f32) {
    ((w / 2.).round(), (h * 0.68).round())
}

/// Un juego abierto que la biblioteca no conoce, para pintarlo como los demás.
fn stranger(open: &Open) -> Game {
    Game {
        id: open.title.clone(),
        name: open.title.clone(),
        source: Source::App,
        exec: Vec::new(),
        dir: None,
        windows: Vec::new(),
        last_played: 0,
        size: 0,
        art: Art::default(),
        hidden: false,
    }
}

/// Un paso hacia `goal`; con velocidad infinita, llega.
fn step(value: &mut f32, goal: f32, dt: f32, speed: f32) -> bool {
    if (dt * speed).is_nan() || (dt * speed).is_infinite() {
        *value = goal;
        return false;
    }
    approach(value, goal, dt, speed)
}

fn clip(r: Rect, w: f32, h: f32) -> Rect {
    let (x, y) = (r.x.max(0.), r.y.max(0.));
    Rect::new(x, y, (r.x + r.w).min(w) - x, (r.y + r.h).min(h) - y)
}

/// Borde de lo elegido.
fn ring(p: &mut P, r: Rect, radius: f32, u: f32, seen: f32) {
    if seen > 0.02 {
        let o = 4. * u;
        p.c.stroke_rounded(Rect::new(r.x - o, r.y - o, r.w + 2. * o, r.h + 2. * o), radius + o, 3. * u, Color::WHITE.with_alpha(seen));
    }
}

fn badge(p: &mut P, cover: Rect, u: f32, text: &str) {
    let wide = p.t.measure(text, style(12. * u, 700., Color::WHITE)) + 30. * u;
    let r = Rect::new(cover.x + 9. * u, cover.y + 9. * u, wide, 24. * u);
    p.c.fill_rounded(r, 12. * u, Color::hex(NIGHT).with_alpha(0.86));
    p.c.fill_circle(r.x + 13. * u, r.y + 12. * u, 3.5 * u, Color::hex(0x7ee0a1));
    p.text(r.x + 21. * u, r.y + 16.3 * u, text, 12. * u, 700., Color::WHITE);
}

/// Las ayudas de abajo, de derecha a izquierda.
fn hints(p: &mut P, by: By, list: &[(Button, &str)], (w, h): (f32, f32), u: f32, seen: f32) {
    let middle = h - 28. * u;
    let mut x = w - SIDE * u;
    for (button, label) in list.iter().rev() {
        x -= p.t.measure(label, style(15. * u, 600., Color::WHITE));
        p.text(x, middle + 5.4 * u, label, 15. * u, 600., Color::WHITE.with_alpha(0.85 * seen));
        x -= 9. * u + glyph_width(p, by, *button, u);
        glyph(p, by, *button, (x, middle), u, seen);
        x -= 26. * u;
    }
}

fn key_name(button: Button) -> &'static str {
    match button {
        Button::A => tr("Intro"),
        Button::B => "Esc",
        Button::X => "X",
        Button::Y => tr("Supr"),
        Button::Lb => tr("Re Pág"),
        Button::Rb => tr("Av Pág"),
        Button::Guide => "Super + G",
        _ => "",
    }
}

fn glyph_width(p: &mut P, by: By, button: Button, u: f32) -> f32 {
    match (by, button) {
        (By::Keys, _) => p.t.measure(key_name(button), style(12.5 * u, 700., Color::WHITE)) + 16. * u,
        (By::Pad, Button::Lb | Button::Rb) => 34. * u,
        _ => 25. * u,
    }
}

/// El dibujo de un botón desde `left`, centrado en `y`; devuelve su ancho.
fn glyph(p: &mut P, by: By, button: Button, (left, y): (f32, f32), u: f32, seen: f32) -> f32 {
    let wide = glyph_width(p, by, button, u);
    let x = left + wide / 2.;
    let ink = Color::WHITE.with_alpha(seen);
    if by == By::Keys {
        let r = Rect::new(left, y - 12. * u, wide, 24. * u);
        p.c.fill_rounded(r, 6. * u, Color::hex(0x2c3150).with_alpha(seen));
        p.c.stroke_rounded(r, 6. * u, 1., Color::WHITE.with_alpha(0.25 * seen));
        p.text_c(x, y + 4.5 * u, key_name(button), 12.5 * u, 700., ink);
        return wide;
    }
    let letter = |p: &mut P, text: &str, color: u32| {
        p.c.fill_circle(x, y, 12.5 * u, Color::hex(0x141726).with_alpha(seen));
        p.c.stroke_rounded(Rect::new(x - 12. * u, y - 12. * u, 24. * u, 24. * u), 12. * u, 1.4 * u, Color::hex(color).with_alpha(0.55 * seen));
        p.text_c(x, y + 5. * u, text, 14. * u, 800., Color::hex(color).with_alpha(seen));
    };
    match button {
        Button::A => letter(p, "A", 0x8be08b),
        Button::B => letter(p, "B", 0xff8b8b),
        Button::X => letter(p, "X", 0x86b8ff),
        Button::Y => letter(p, "Y", 0xffd479),
        Button::Lb | Button::Rb => {
            let r = Rect::new(x - wide / 2., y - 11. * u, wide, 22. * u);
            p.c.fill_rounded(r, 7. * u, Color::hex(0x141726).with_alpha(0.8 * seen));
            p.c.stroke_rounded(r, 7. * u, 1.2 * u, Color::WHITE.with_alpha(0.4 * seen));
            p.text_c(x, y + 4.3 * u, if button == Button::Lb { "LB" } else { "RB" }, 12. * u, 700., ink);
        }
        _ => {
            p.c.fill_circle(x, y, 12.5 * u, Color::hex(0x141726).with_alpha(seen));
            p.c.stroke_rounded(Rect::new(x - 12. * u, y - 12. * u, 24. * u, 24. * u), 12. * u, 1.4 * u, shade(Color::WHITE, 0.45 * seen));
            let s = 13. * u;
            icon::draw(p.c, "Gamepad2", Rect::new(x - s / 2., y - s / 2., s, s), 1.9 * u.min(1.6), ink);
        }
    }
    wide
}
