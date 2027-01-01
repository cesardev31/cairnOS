//! El modo consola como modo del sistema. Mientras dura, una pantalla es suya (el escenario):
//! la portada de `cairn-console` ocupa el sitio del fondo, la barra y el dock no están, los
//! juegos van a pantalla completa y las demás ventanas, enteras y sin cabecera. Se ve una cosa
//! cada vez: lo de detrás no se dibuja ni recibe avisos de cuadro. Las demás pantallas siguen
//! siendo el escritorio.
//!
//! Empieza al aparecer la portada y termina cuando se va, también si la consola se cae: las
//! ventanas que había vuelven a su sitio.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::{LayerSurface, Window, layer_map_for_output};
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::SurfaceCachedState;

use super::CairnState;
use super::animation::{AnimationKind, frame_of, pace};
use super::focus::{app_of, is_game};

/// Capa de la portada.
pub const HOME: &str = cairn_shell::CONSOLE_HOME_LAYER;
/// Lo que tarda la portada en cubrir el escritorio y en dejarlo ver.
const ENTER: Duration = Duration::from_millis(320);
const LEAVE: Duration = Duration::from_millis(240);
/// Cuánto se acerca o se aleja al hacerlo.
const ZOOM: f64 = 0.05;
/// Cuánto se oscurece la portada detrás de un diálogo, y lo que tarda.
const VEIL: f32 = 0.6;
const VEILS: Duration = Duration::from_millis(180);
/// Lo que puede tardar en salir la ventana de un juego que se abrió desde la portada.
const EXPECTED: Duration = Duration::from_secs(90);
/// Lo abierto con el teclado o con el ratón se pidió hace poco.
const ASKED: Duration = Duration::from_secs(30);
/// Lo que se espera a que una ventana recién abierta tenga el tamaño del escenario. Hasta
/// entonces no se ve: no hay saltos de tamaño.
const ARRIVE: Duration = Duration::from_millis(400);
/// La barra tarda esto en esconderse sola cuando hay algo delante.
const BAR: Duration = Duration::from_millis(700);

pub struct Stage {
    output: Output,
    home: WlSurface,
    /// Entrando (`true`) o saliendo, y desde cuándo.
    motion: Option<(bool, Instant)>,
    /// Las ventanas de antes ya se apartaron.
    settled: bool,
    leaving: bool,
    /// Ventanas apartadas: vuelven al salir.
    aside: Vec<Window>,
    /// La consola abrió un juego y su ventana no ha llegado.
    expects: Option<Instant>,
    /// Recién abierta y aún sin el tamaño del escenario.
    arriving: Option<Window>,
    /// Desde cuándo está delante lo que se ve.
    shown: Option<Instant>,
    /// Las demás pantallas, en negro.
    dark: bool,
    /// Hay un diálogo sobre la portada, o lo había, y desde cuándo.
    veil: Option<(bool, Instant)>,
}

/// Cómo está una ventana en el escenario.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fit {
    /// Un juego, o lo que pidió la pantalla completa.
    Full,
    /// Las demás: enteras, sin cabecera.
    Whole,
    /// Diálogos y ventanas pequeñas, a su tamaño y en el centro.
    Center,
}

/// Cómo estaba antes.
#[derive(Clone, Copy)]
struct Before {
    full: bool,
    max: bool,
    rect: Rectangle<i32, Logical>,
}

#[derive(Clone, Copy)]
struct Mark {
    fit: Fit,
    game: bool,
    /// Vacío si nació en el escenario.
    before: Option<Before>,
}

#[derive(Default)]
struct Staged(RefCell<Option<Mark>>);

fn mark(window: &Window) -> Option<Mark> {
    window.user_data().get::<Staged>().and_then(|s| *s.0.borrow())
}

fn set_mark(window: &Window, mark: Option<Mark>) {
    window.user_data().insert_if_missing(Staged::default);
    window.user_data().get::<Staged>().expect("recién puesta").0.replace(mark);
}

pub fn staged(window: &Window) -> bool {
    mark(window).is_some()
}

/// Ocupa el escenario entero: no lleva cabecera ni marco.
pub fn bare(window: &Window) -> bool {
    mark(window).is_some_and(|m| m.fit != Fit::Center)
}

fn has_image(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false)
}

/// No cambia de tamaño, o es de otra ventana.
fn small(window: &Window, area: Rectangle<i32, Logical>) -> (bool, bool) {
    let Some(top) = window.toplevel() else { return (false, false) };
    let (min, max) = with_states(top.wl_surface(), |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let limits = cached.current();
        (limits.min_size, limits.max_size)
    });
    let fixed = min.w > 0 && min.h > 0 && min == max;
    let size = window.geometry().size;
    (fixed, size.w * size.h * 2 < area.size.w * area.size.h)
}

/// Un juego a pantalla completa, aunque su ventana sea fija (muchos la abren así); su
/// lanzador, que es pequeño, y los diálogos, a su tamaño.
fn fit(game: bool, full: bool, child: bool, fixed: bool, small: bool) -> Fit {
    match () {
        _ if child || (fixed && (small || !game)) => Fit::Center,
        _ if game || full => Fit::Full,
        _ => Fit::Whole,
    }
}

/// Sitio en `area` de algo de ese tamaño: en el centro, y sin salirse por arriba.
fn centered(area: Rectangle<i32, Logical>, (w, h): (i32, i32), header: i32) -> Point<i32, Logical> {
    let y = ((area.size.h - header - h) / 2).max(0) + header;
    (area.loc.x + ((area.size.w - w) / 2).max(0), area.loc.y + y).into()
}

impl CairnState {
    // ── Qué es del escenario ────────────────────────────────────────────

    /// El escenario, si el modo consola está puesto y no se está yendo.
    fn stage_on(&self) -> Option<&Stage> {
        self.stage.as_ref().filter(|s| !s.leaving)
    }

    pub fn stage_active(&self) -> bool {
        self.stage_on().is_some()
    }

    fn area_of_output(&self, output: &Output) -> Option<Rectangle<i32, Logical>> {
        if *output == self.output {
            return Some(self.primary_area());
        }
        self.extras.iter().find(|e| e.output == *output && !e.mirror).map(|e| e.area)
    }

    pub fn stage_area(&self) -> Option<Rectangle<i32, Logical>> {
        self.area_of_output(&self.stage_on()?.output)
    }

    /// La portada en la pantalla de `area`: superficie, opacidad y tamaño de este cuadro.
    pub fn stage_home(&self, area: Rectangle<i32, Logical>) -> Option<(&WlSurface, f32, f64)> {
        let stage = self.stage.as_ref()?;
        if self.area_of_output(&stage.output) != Some(area) {
            return None;
        }
        let (seen, near) = match stage.motion {
            None if stage.leaving => return None,
            None => (1., 1.),
            Some((entering, since)) => {
                let t = progress(entering, since);
                let out = 1. - (1. - t).powi(3);
                if entering { (out, 1. + ZOOM * (1. - out)) } else { (1. - out, 1. + ZOOM * out) }
            }
        };
        Some((&stage.home, seen as f32, near))
    }

    /// Entra o sale: el escritorio aún se ve detrás de la portada.
    pub fn stage_moving(&self) -> bool {
        self.stage.as_ref().is_some_and(|s| s.motion.is_some())
    }

    /// ¿Sobra esa capa? En el escenario no hay fondo, dock ni barra; la barra solo sale con
    /// una ventana delante, para enseñar el volumen en la isla. La portada se dibuja aparte.
    pub fn stage_hides(&self, output: &Output, layer: &LayerSurface) -> bool {
        let name = layer.namespace();
        if name == HOME {
            return true;
        }
        let Some(stage) = self.stage_on().filter(|s| s.output == *output && s.motion.is_none()) else { return false };
        match name {
            "cairn-wallpaper" | "cairn-dock" => true,
            "cairn-topbar" => {
                stage.shown.is_none_or(|at| at.elapsed() < BAR) || self.stage_area().is_none_or(|area| self.covering(area).is_none())
            }
            _ => false,
        }
    }

    /// La pantalla de `area` se queda en negro mientras dura el modo consola.
    pub fn stage_darkens(&self, area: Rectangle<i32, Logical>) -> bool {
        self.stage_on().is_some_and(|s| s.dark && s.motion.is_none() && self.area_of_output(&s.output) != Some(area))
    }

    /// Lo que no se ve no dibuja: la portada tapada por una ventana.
    pub fn stage_rests(&self, layer: &LayerSurface) -> bool {
        layer.namespace() == HOME
            && self.stage_on().is_some_and(|s| *layer.wl_surface() == s.home && s.motion.is_none())
            && self.stage_area().is_some_and(|area| self.covering(area).is_some())
    }

    /// La ventana que tapa `area` entera: de ahí para atrás no hace falta dibujar.
    pub fn covering(&self, area: Rectangle<i32, Logical>) -> Option<Window> {
        let now = Instant::now();
        self.space.elements().rev().find(|w| self.covers(w, area, now)).cloned()
    }

    pub fn covers(&self, window: &Window, area: Rectangle<i32, Logical>, now: Instant) -> bool {
        if self.animation_for(window, now).is_some() || self.stage_arriving(window) {
            return false;
        }
        let Some(content) = self.content_rect(window).filter(|c| c.size.w > 1 && c.size.h > 1) else { return false };
        if bare(window) {
            // Lo que le falte se ve negro.
            return area.overlaps(content) && self.area_of(window) == area;
        }
        if !super::decoration::is_fullscreen(window) || !content.contains_rect(area) {
            return false;
        }
        let seen = window.geometry();
        window.toplevel().is_some_and(|t| {
            with_renderer_surface_state(t.wl_surface(), |s| s.opaque_regions().is_some_and(|o| o.iter().any(|r| r.contains_rect(seen)))).unwrap_or(false)
        })
    }

    // ── Entrar y salir ──────────────────────────────────────────────────

    /// La portada tiene imagen: empieza el modo, o pasa a otra pantalla.
    pub fn stage_commit(&mut self, output: Output, surface: &WlSurface) {
        if !has_image(surface) {
            return;
        }
        if let Some(stage) = &self.stage {
            if stage.home == *surface || stage.leaving {
                return;
            }
            // Ya hay una: la consola se muda con lo que tenga abierto.
            let moved: Vec<Window> = self.space.elements().filter(|w| staged(w)).cloned().collect();
            self.bring_back();
            let stage = self.stage.as_mut().expect("recién mirada");
            (stage.output, stage.home) = (output, surface.clone());
            self.stage_settle();
            for window in moved {
                self.stage_fit(&window);
            }
        } else {
            let moves = self.animations_enabled();
            self.stage = Some(Stage {
                output,
                home: surface.clone(),
                motion: moves.then(|| (true, Instant::now())),
                settled: false,
                leaving: false,
                aside: Vec::new(),
                expects: None,
                arriving: None,
                shown: None,
                dark: false,
                veil: None,
            });
            if !moves {
                self.stage_settle();
            }
        }
        let stage = self.stage.as_ref().expect("recién puesta");
        eprintln!("{{\"stage\":\"on\",\"output\":{:?}}}", stage.output.name());
        self.decorations.drag = None;
        self.resize = None;
        self.focus_home();
        self.wake();
    }

    /// Lo que había en esa pantalla se aparta; los juegos se quedan listos para volver a ellos.
    fn stage_settle(&mut self) {
        let Some(area) = self.stage_area() else { return };
        let windows: Vec<Window> = self.space.elements().filter(|w| !staged(w) && self.area_of(w) == area).cloned().collect();
        for window in windows {
            let game = self.window_is_game(&window);
            if game {
                self.stage_mark(&window, false);
            }
            self.put_away(&window);
            if !game && let Some(stage) = &mut self.stage {
                stage.aside.push(window);
            }
        }
        if let Some(stage) = &mut self.stage {
            stage.settled = true;
        }
    }

    /// Vuelven las ventanas apartadas, cada una a su sitio.
    fn bring_back(&mut self) {
        let Some(stage) = &mut self.stage else { return };
        for window in std::mem::take(&mut stage.aside) {
            let Some(at) = self.toplevels.minimized.iter().position(|(w, _)| *w == window) else { continue };
            let (window, location) = self.toplevels.minimized.remove(at);
            if window.alive() {
                self.space.map_element(window, location, false);
            }
        }
    }

    /// La persona vuelve al escritorio: las ventanas ya están en su sitio mientras la portada
    /// se va. Devuelve los milisegundos que tarda.
    pub fn stage_leave(&mut self) -> u64 {
        if self.stage_on().is_none() {
            return 0;
        }
        let moves = self.animations_enabled();
        self.undo_stage();
        let Some(stage) = &mut self.stage else { return 0 };
        stage.leaving = true;
        stage.motion = moves.then(|| (false, Instant::now()));
        self.focus_next();
        self.wake();
        if moves { (LEAVE.as_secs_f64() * 1000. / pace()) as u64 } else { 0 }
    }

    /// La portada ya no está.
    pub fn stage_gone(&mut self, surface: &WlSurface) {
        if self.stage.as_ref().is_some_and(|s| s.home == *surface) {
            self.stage_end();
        }
    }

    pub fn stage_end(&mut self) {
        let Some(stage) = &self.stage else { return };
        if !stage.leaving {
            self.undo_stage();
        }
        self.stage = None;
        eprintln!("{{\"stage\":\"off\"}}");
        self.focus_next();
        self.wake();
    }

    /// La pantalla del escenario se desconectó.
    pub fn stage_lost(&mut self) {
        if self.stage.as_ref().is_some_and(|s| self.area_of_output(&s.output).is_none()) {
            self.stage_end();
        }
    }

    fn undo_stage(&mut self) {
        let settled = self.stage.as_ref().is_some_and(|s| s.settled);
        let windows: Vec<Window> = self.workspace_windows.iter().map(|(_, w, _)| w.clone()).filter(staged).collect();
        for window in windows {
            let game = mark(&window).is_some_and(|m| m.game);
            // Al escritorio, no al juego: se queda en el dock.
            if game && settled {
                self.put_away(&window);
            }
            self.stage_unmark(&window);
        }
        self.bring_back();
    }

    /// Lo que se mueve; los dos backends lo llaman en cada vuelta.
    pub fn stage_tick(&mut self) {
        self.stage_veils();
        let Some(stage) = &mut self.stage else { return };
        let Some((entering, since)) = stage.motion else { return };
        if progress(entering, since) >= 1. {
            stage.motion = None;
            if entering {
                self.stage_settle();
            }
        }
        self.wake();
    }

    /// Un diálogo solo, sin la ventana de su programa, sale sobre la portada: se oscurece para
    /// que se vea que lo que toca es contestarlo.
    fn stage_veils(&mut self) {
        let Some(area) = self.stage_area() else { return };
        let on = self.covering(area).is_none() && self.space.elements().any(|w| mark(w).is_some_and(|m| m.fit == Fit::Center));
        let Some(stage) = &mut self.stage else { return };
        if on != stage.veil.is_some_and(|(on, _)| on) {
            stage.veil = Some((on, Instant::now()));
        }
        match stage.veil {
            Some((_, since)) if since.elapsed() < VEILS => self.wake(),
            Some((false, _)) => stage.veil = None,
            _ => {}
        }
    }

    /// Lo oscura que está la portada, de 0 a 1.
    pub fn stage_veil(&self) -> f32 {
        let Some((on, since)) = self.stage_on().and_then(|s| s.veil) else { return 0. };
        let t = if self.animations_enabled() { (since.elapsed().as_secs_f32() / VEILS.as_secs_f32()).min(1.) } else { 1. };
        VEIL * if on { t } else { 1. - t }
    }

    // ── Las ventanas ────────────────────────────────────────────────────

    /// Anota cómo va a estar `window` y se lo dice. `born`: se acaba de abrir aquí.
    fn stage_mark(&mut self, window: &Window, born: bool) {
        let (Some(area), Some(top)) = (self.stage_area(), window.toplevel().cloned()) else { return };
        let (full, max) = top.with_pending_state(|s| (s.states.contains(State::Fullscreen), s.states.contains(State::Maximized)));
        let game = self.window_is_game(window);
        let (fixed, small) = small(window, area);
        let hidden = self.toplevels.minimized.iter().find(|(w, _)| w == window).map(|(_, p)| Rectangle::new(*p, window.geometry().size));
        let rect = self.content_rect(window).or(hidden).unwrap_or(area);
        let before = (!born).then_some(Before { full, max, rect });
        set_mark(window, Some(Mark { fit: fit(game, full, top.parent().is_some(), fixed, small), game, before }));
        self.stage_fit(window);
    }

    /// Le da el tamaño y el sitio que le tocan.
    fn stage_fit(&mut self, window: &Window) {
        let (Some(area), Some(mark), Some(top)) = (self.stage_area(), mark(window), window.toplevel().cloned()) else { return };
        let rect = match mark.fit {
            Fit::Full => area,
            Fit::Whole => self.maximized_in(area, self.decoration_height(window)),
            Fit::Center => {
                let size = window.geometry().size;
                Rectangle::new(centered(area, (size.w, size.h), self.decoration_height(window)), size)
            }
        };
        top.with_pending_state(|s| {
            for (flag, on) in [(State::Fullscreen, mark.fit == Fit::Full), (State::Maximized, mark.fit == Fit::Whole)] {
                if on { s.states.set(flag) } else { s.states.unset(flag) };
            }
            s.size = (mark.fit != Fit::Center).then_some(rect.size);
        });
        if top.is_initial_configure_sent() {
            top.send_configure();
        }
        self.reposition(window, rect.loc);
    }

    /// Cambia de sitio sin cambiar el orden. La que no está a la vista lo recuerda.
    fn reposition(&mut self, window: &Window, at: Point<i32, Logical>) {
        for (_, saved) in self.toplevels.minimized.iter_mut().filter(|(w, _)| w == window) {
            *saved = at;
        }
        if self.space.element_location(window).is_none_or(|now| now == at) {
            return;
        }
        let above: Vec<Window> = self.space.elements().skip_while(|w| *w != window).skip(1).cloned().collect();
        self.space.map_element(window.clone(), at, false);
        for other in above {
            self.space.raise_element(&other, false);
        }
    }

    /// Nueva imagen de una ventana del escenario: si su tamaño no es el de la pantalla, va en
    /// el centro.
    pub fn stage_image(&mut self, window: &Window) {
        let (Some(mark), Some(area)) = (mark(window), self.stage_area()) else { return };
        let size = window.geometry().size;
        let header = if mark.fit == Fit::Full { 0 } else { self.decoration_height(window) };
        if size.w > 1 && size.h > 1 {
            self.reposition(window, centered(area, (size.w, size.h), header));
        }
        if size.w >= area.size.w && size.h + header >= area.size.h {
            self.stage_arrived(window);
        }
    }

    /// Ya está abierta, pero todavía no se enseña.
    pub fn stage_arriving(&self, window: &Window) -> bool {
        self.stage.as_ref().is_some_and(|s| s.arriving.as_ref() == Some(window))
    }

    /// Tiene su tamaño, o ya esperó bastante: se ve.
    fn stage_arrived(&mut self, window: &Window) {
        if !self.stage_arriving(window) {
            return;
        }
        if let Some(stage) = &mut self.stage {
            stage.arriving = None;
            stage.shown = Some(Instant::now());
        }
        self.animate_on_stage(window, AnimationKind::StageIn);
        self.wake();
    }

    /// Espera a que `window` tenga el tamaño que se le dio.
    fn stage_arrives(&mut self, window: &Window) {
        if let Some(stage) = &mut self.stage {
            stage.arriving = Some(window.clone());
        }
        let late = window.clone();
        let waits = self.timers.insert_source(Timer::from_duration(ARRIVE), move |_, _, state| {
            state.stage_arrived(&late);
            TimeoutAction::Drop
        });
        if waits.is_err() {
            self.stage_arrived(window);
        }
    }

    /// Una app del escenario pide otro estado: la pantalla completa la pone y la quita; lo
    /// demás no cambia nada. `false` si no es del escenario.
    pub fn stage_keeps(&mut self, window: Option<&Window>, full: Option<bool>) -> bool {
        let Some((window, mut now)) = window.and_then(|w| Some((w, mark(w)?))) else { return false };
        if let Some(full) = full
            && now.fit != Fit::Center
        {
            now.fit = if full || now.game { Fit::Full } else { Fit::Whole };
            set_mark(window, Some(now));
        }
        self.stage_fit(window);
        true
    }

    /// Vuelve a ser una ventana del escritorio.
    fn stage_unmark(&mut self, window: &Window) {
        let Some(old) = mark(window) else { return };
        let area = self.stage.as_ref().and_then(|s| self.area_of_output(&s.output)).unwrap_or_else(|| self.primary_area());
        set_mark(window, None);
        let Some(top) = window.toplevel().cloned() else { return };
        let before = old.before.unwrap_or_else(|| {
            let header = self.decoration_height(window);
            let size = match old.fit {
                Fit::Center => window.geometry().size,
                _ => (area.size.w * 7 / 10, area.size.h * 7 / 10).into(),
            };
            let full = old.fit == Fit::Full;
            let rect = if full { area } else { Rectangle::new(centered(area, (size.w, size.h), header), size) };
            Before { full, max: false, rect }
        });
        top.with_pending_state(|s| {
            for (flag, on) in [(State::Fullscreen, before.full), (State::Maximized, before.max)] {
                if on { s.states.set(flag) } else { s.states.unset(flag) };
            }
            s.size = (old.fit != Fit::Center).then_some(before.rect.size);
        });
        top.send_configure();
        self.reposition(window, before.rect.loc);
    }

    /// Fuera de la vista, sin animación.
    fn put_away(&mut self, window: &Window) {
        let Some(location) = self.space.element_location(window) else { return };
        if let Some(stage) = self.stage.as_mut().filter(|s| s.arriving.as_ref() == Some(window)) {
            stage.arriving = None;
        }
        self.space.unmap_elem(window);
        self.leave(window);
        if self.toplevels.minimized.iter().all(|(w, _)| w != window) {
            self.toplevels.minimized.push((window.clone(), location));
        }
    }

    /// Aparta una ventana del escenario. `false` si no es de él.
    pub fn stage_minimize(&mut self, window: &Window) -> bool {
        if !self.stage_active() || !staged(window) {
            return false;
        }
        self.animate_on_stage(window, AnimationKind::StageOut);
        self.put_away(window);
        self.focus_next();
        true
    }

    fn animate_on_stage(&mut self, window: &Window, kind: AnimationKind) {
        if let Some(content) = self.content_rect(window).filter(|c| c.size.w > 1 && c.size.h > 1) {
            let whole = frame_of(content, self.decoration_height(window));
            let far = Rectangle::new(
                (whole.loc.x + whole.size.w * 0.04, whole.loc.y + whole.size.h * 0.04).into(),
                whole.size.upscale(0.92),
            );
            let (from, to) = if kind == AnimationKind::StageIn { (far, whole) } else { (whole, far) };
            self.start_animation(window, kind, from, to, content);
            self.wake();
        }
    }

    /// A la portada: lo que se ve en el escenario se aparta.
    pub fn stage_go_home(&mut self) {
        let shown: Vec<Window> = self.space.elements().filter(|w| staged(w)).cloned().collect();
        let front = shown.last().cloned();
        for window in &shown {
            if Some(window) == front.as_ref() {
                self.animate_on_stage(window, AnimationKind::StageOut);
            }
            self.put_away(window);
        }
        self.focus_home();
        self.wake();
    }

    /// Pone `window` en el escenario, delante y sola.
    pub fn stage_show(&mut self, window: &Window) {
        let Some(stage) = self.stage.as_mut() else { return };
        stage.expects = None;
        stage.shown = Some(Instant::now());
        stage.aside.retain(|w| w != window);
        let active = self.workspaces.active.clone();
        if let Some(key) = self.workspace_windows.iter().find(|(_, w, _)| w == window).map(|(key, _, _)| *key)
            && self.workspaces.window_space(key) != Some(active.as_str())
        {
            self.workspaces.move_window(key, &active);
        }
        if !staged(window) {
            self.stage_mark(window, false);
        }
        let parent = window.toplevel().and_then(|t| t.parent());
        let others: Vec<Window> = self
            .space
            .elements()
            .filter(|w| *w != window && staged(w) && parent.as_ref() != w.toplevel().map(|t| t.wl_surface()))
            .cloned()
            .collect();
        // Un diálogo sale sobre lo que haya.
        if mark(window).is_some_and(|m| m.fit != Fit::Center) {
            others.iter().for_each(|w| self.put_away(w));
        }
        if let Some(at) = self.toplevels.minimized.iter().position(|(w, _)| w == window) {
            let (window, location) = self.toplevels.minimized.remove(at);
            self.space.map_element(window.clone(), location, false);
            self.animate_on_stage(&window, AnimationKind::StageIn);
        }
        self.stage_image(window);
        self.person_chose(window);
        self.focus_window(window, SERIAL_COUNTER.next_serial());
        self.wake();
    }

    /// ¿Va a salir en el escenario lo que se abra ahora? Hasta saber qué es, no quita el
    /// teclado a nadie.
    pub fn stage_awaits(&self) -> bool {
        let Some(stage) = self.stage_on() else { return false };
        stage.expects.is_some_and(|at| at.elapsed() < EXPECTED) || self.stage_area() == Some(self.area_at(self.pointer_location))
    }

    /// Primera imagen de una ventana. `true` si es del escenario. Los juegos y los diálogos
    /// salen a la vista; lo que nadie pidió (un aviso de una tienda) espera detrás.
    pub fn stage_new(&mut self, window: &Window) -> bool {
        let Some(area) = self.stage_area() else { return false };
        let expected = self.stage_on().and_then(|s| s.expects).is_some_and(|at| at.elapsed() < EXPECTED);
        let game = self.window_is_game(window);
        let parent = window.toplevel().and_then(|t| t.parent());
        let parent = parent.and_then(|p| self.space.elements().find(|w| w.toplevel().is_some_and(|t| *t.wl_surface() == p)).cloned());
        let child = parent.as_ref().is_some_and(staged);
        if !(game || child || expected || self.area_of(window) == area) {
            return false;
        }
        self.stage_mark(window, true);
        let app = app_of(window);
        let asked = self.desktop_used.is_some_and(|at| at.elapsed() < ASKED);
        let shown = game || child || app == cairn_shell::DIALOG_APP_ID || (asked && !expected);
        if shown {
            // Un diálogo ya tiene el suyo.
            if mark(window).is_some_and(|m| m.fit != Fit::Center) {
                self.stage_arrives(window);
            }
            self.stage_show(window);
            if !self.stage_arriving(window) && self.animation_for(window, Instant::now()).is_none() {
                self.animate_on_stage(window, AnimationKind::StageIn);
            }
        } else {
            self.put_away(window);
            if let Some(stage) = &mut self.stage {
                stage.aside.push(window.clone());
            }
        }
        eprintln!("{{\"stage\":\"window\",\"app_id\":{app:?},\"fit\":\"{:?}\",\"shown\":{shown}}}", mark(window).map_or(Fit::Center, |m| m.fit));
        true
    }

    /// Traer una ventana que está apartada: al escenario si se eligió en él; si se eligió en
    /// otra pantalla (el dock), se queda en esa. `false` si no hay nada especial que hacer.
    pub fn stage_restore(&mut self, window: &Window, by: Option<&Client>) -> bool {
        let Some(stage) = self.stage_on() else { return false };
        let console = by.is_some() && by.map(|c| c.id()) == stage.home.client().map(|c| c.id());
        let aside = stage.aside.contains(window);
        let elsewhere = stage.output != self.output;
        if console || staged(window) || (aside && !elsewhere) {
            self.stage_show(window);
            return true;
        }
        if aside {
            // El dock está en la principal: ahí se quiere.
            if let Some(stage) = &mut self.stage {
                stage.aside.retain(|w| w != window);
            }
            let work = self.work_area();
            let size = window.geometry().size;
            let at = centered(work, (size.w, size.h), self.decoration_height(window));
            self.reposition(window, at);
        }
        false
    }

    /// Un programa pide volver delante sin que nadie lo eligiera.
    pub fn stage_ignores(&self, window: &Window) -> bool {
        self.stage_active()
            && self.toplevels.minimized.iter().any(|(w, _)| w == window)
            && self.desktop_used.is_none_or(|at| at.elapsed() >= ASKED)
    }

    /// Super + Mayús + flecha: la ventana entra en el escenario o sale de él.
    pub fn stage_crossed(&mut self, window: &Window, to: Rectangle<i32, Logical>) {
        if self.stage_area() == Some(to) {
            self.stage_show(window);
        } else if let Some(old) = mark(window) {
            set_mark(window, None);
            if old.fit == Fit::Full {
                return;
            }
            let header = self.decoration_height(window);
            let size = (to.size.w * 7 / 10, to.size.h * 7 / 10);
            if let Some(top) = window.toplevel() {
                top.with_pending_state(|s| {
                    s.states.unset(State::Maximized);
                    s.size = (old.fit == Fit::Whole).then(|| size.into());
                });
                top.send_configure();
            }
            self.reposition(window, centered(to, size, header));
        }
    }

    // ── El teclado ──────────────────────────────────────────────────────

    /// El teclado, para la portada.
    pub fn focus_home(&mut self) {
        let Some(home) = self.stage_on().map(|s| s.home.clone()) else { return };
        self.layer_keyboard_restore = None;
        if self.lock.active || self.console_in_front() {
            return;
        }
        if let Some(keyboard) = self.seat.get_keyboard() {
            self.space.elements().for_each(|w| {
                w.set_activated(false);
                w.toplevel().map(|t| t.send_pending_configure());
            });
            keyboard.set_focus(self, Some(home), SERIAL_COUNTER.next_serial());
        }
    }

    /// Se fue la ventana que tenía el teclado: a quién le toca. En el escenario, a lo que se
    /// ve en él; si la persona está en otra pantalla, a lo que haya en esa.
    pub fn focus_next(&mut self) {
        let serial = SERIAL_COUNTER.next_serial();
        let area = self.stage_area();
        let away = area.is_some_and(|a| self.area_at(self.pointer_location) != a);
        let top = |on: bool| self.space.elements().rev().find(|w| staged(w) == on).cloned();
        let next = match area {
            None => self.space.elements().next_back().cloned(),
            Some(_) if away => top(false).or_else(|| top(true)),
            Some(_) => top(true),
        };
        match next {
            Some(window) => self.focus_window(&window, serial),
            None if area.is_some() => self.focus_home(),
            None => {
                if let Some(keyboard) = self.seat.get_keyboard() {
                    keyboard.set_focus(self, None, serial);
                }
            }
        }
    }

    // ── Lo que pide la consola ──────────────────────────────────────────

    /// `stage<TAB>orden` por el canal privado.
    pub fn stage_control(&mut self, order: &str) -> String {
        match order {
            "leave" => return format!("{}\n", self.stage_leave()),
            "screens" => return format!("{}\t{}\n", self.output.name(), self.connector),
            "home" => self.stage_go_home(),
            "expect" => {
                if let Some(stage) = &mut self.stage {
                    stage.expects = Some(Instant::now());
                }
            }
            "calm" => {
                if let Some(stage) = &mut self.stage {
                    stage.expects = None;
                }
            }
            "dark on" | "dark off" => {
                if let Some(stage) = &mut self.stage {
                    stage.dark = order == "dark on";
                }
                self.wake();
            }
            _ => return "error\n".into(),
        }
        "ok\n".into()
    }

    /// Pulsaron en la portada: el teclado es suyo.
    pub fn stage_clicked(&mut self) {
        if let Some(area) = self.stage_area()
            && area.to_f64().contains(self.pointer_location)
            && self.covering(area).is_none()
        {
            self.focus_home();
        }
    }

    /// Las capas de debajo de las ventanas en ese punto del escenario: la portada, o nada si
    /// la tapa una ventana más pequeña que la pantalla.
    pub fn stage_under(&self, point: Point<f64, Logical>) -> Option<Option<(WlSurface, Point<f64, Logical>)>> {
        let stage = self.stage_on()?;
        let area = self.stage_area().filter(|a| a.to_f64().contains(point))?;
        if self.covering(area).is_some() {
            return Some(None);
        }
        let map = layer_map_for_output(&stage.output);
        let at = map.layers().find(|l| *l.wl_surface() == stage.home).and_then(|l| map.layer_geometry(l))?;
        Some(Some((stage.home.clone(), (area.loc + at.loc).to_f64())))
    }

    /// La biblioteca manda; si no conoce la ventana, decide su nombre.
    pub fn window_is_game(&self, window: &Window) -> bool {
        let app = app_of(window);
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        home.and_then(|home| cairn_shell::game_meter::known_window(&home, &app)).unwrap_or_else(|| is_game(&app))
    }
}

fn progress(entering: bool, since: Instant) -> f64 {
    let whole = if entering { ENTER } else { LEAVE }.as_secs_f64() / pace();
    (since.elapsed().as_secs_f64() / whole).min(1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_ventana_como_le_toca() {
        assert_eq!(fit(true, false, false, false, false), Fit::Full, "un juego en ventana");
        assert_eq!(fit(true, false, false, true, false), Fit::Full, "aunque su ventana sea fija");
        assert_eq!(fit(true, false, false, true, true), Fit::Center, "su lanzador pequeño");
        assert_eq!(fit(false, true, false, false, false), Fit::Full, "un vídeo");
        assert_eq!(fit(false, false, false, false, false), Fit::Whole, "una app");
        assert_eq!(fit(false, false, false, true, false), Fit::Center, "una app de tamaño fijo");
        assert_eq!(fit(true, true, true, false, false), Fit::Center, "el diálogo de un juego");
    }

    #[test]
    fn lo_pequeno_va_en_el_centro_de_su_pantalla() {
        let area = Rectangle::new((1366, 0).into(), (1920, 1080).into());
        assert_eq!(centered(area, (1280, 720), 0), (1366 + 320, 180).into());
        assert_eq!(centered(area, (1920, 1080), 0), area.loc);
        assert_eq!(centered(area, (2560, 1440), 0), area.loc, "lo que no cabe empieza arriba a la izquierda");
        assert_eq!(centered(area, (400, 200), 40), (1366 + 760, 460).into());
    }
}
