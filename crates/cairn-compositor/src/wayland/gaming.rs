//! Modo juego: se activa solo mientras se usa un juego que ocupa la pantalla. Mide las imágenes que entrega, las enseña en una esquina y guarda el resumen de la partida.
//! El escritorio se entera por `hotkeys` y deja los avisos para después.

use std::path::Path;
use std::time::{Duration, Instant};

use cairn_shell::game_meter::{self, Frames, Load, REFRESH, Sensors, Session};
use cairn_shell::hotkeys::{self, Hotkey};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::glow::GlowRenderer;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point, Transform};
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, TraversalAction, with_surface_tree_downward};

use super::CairnState;
use super::decoration::with_text;

/// Un cambio rápido de ventana (Alt + Tab y vuelta) no apaga el modo.
const HOLD: Duration = Duration::from_secs(1);
/// Menos que esto no es una partida que valga la pena recordar.
const SHORTEST: f64 = 5.;
const MARGIN: i32 = 12;

/// La ventana con el teclado y si la biblioteca la tiene por juego.
struct Known {
    window: Window,
    app: String,
    /// Lo que dice la biblioteca; si no la conoce, decide el nombre de la ventana.
    library: Option<bool>,
}

impl Known {
    fn ask(window: &Window, app: String) -> Self {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let library = home.and_then(|home| game_meter::known_window(&home, &app));
        Self { window: window.clone(), app, library }
    }

    fn is_game(&self) -> bool {
        self.library.unwrap_or_else(|| super::focus::is_game(&self.app))
    }
}

/// Media de lo que se va leyendo.
#[derive(Default)]
struct Mean(f32, u32);

impl Mean {
    fn add(&mut self, value: Option<f32>) {
        if let Some(value) = value {
            *self = Self(self.0 + value, self.1 + 1);
        }
    }
    fn get(&self) -> Option<f32> {
        (self.1 > 0).then(|| self.0 / self.1 as f32)
    }
}

/// Un juego abierto, esté delante o no.
struct Play {
    window: Window,
    app: String,
    /// Los juegos de Nexus llegan todos como `steam_app_0`: los distingue el título.
    title: String,
    started: u64,
    since: Instant,
    /// La superficie en la que dibuja: la de la ventana o una de dentro.
    source: Option<WlSurface>,
    /// Imágenes nuevas de cada superficie desde el último repaso.
    counts: Vec<(WlSurface, u32)>,
    frames: Frames,
    cpu: Mean,
    gpu: Mean,
    hottest: Option<f32>,
}

#[derive(Default)]
pub struct Gaming {
    known: Option<Known>,
    plays: Vec<Play>,
    /// Última vez que un juego estuvo delante; vacío con el modo apagado.
    seen: Option<Instant>,
    /// La ventana del juego de delante ahora mismo.
    front: Option<Window>,
    /// El último que estuvo delante.
    last: Option<Window>,
    refreshed: Option<Instant>,
    sensors: Option<Sensors>,
    /// El escritorio ya sabe que se juega.
    told: bool,
    /// Lo pintado: píldora y su tamaño.
    meter: Option<MemoryRenderBuffer>,
}

impl Gaming {
    /// Hay un juego delante ahora mismo.
    pub fn playing(&self) -> bool {
        self.front.is_some()
    }

    /// Desde cuándo se juega en `window`, si es de un juego.
    pub fn played_since(&self, window: &Window) -> Option<Instant> {
        self.plays.iter().find(|p| p.window == *window).map(|p| p.since)
    }
}

fn new_images(surface: &WlSurface) -> Vec<WlSurface> {
    let mut found = Vec::new();
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |surface, states, _| {
            if matches!(states.cached_state.get::<SurfaceAttributes>().current().buffer, Some(BufferAssignment::NewBuffer(_))) {
                found.push(surface.clone());
            }
        },
        |_, _, _| true,
    );
    found
}

impl CairnState {
    /// Antes de aceptar un `commit`: si trae imágenes nuevas del juego de delante, se apuntan.
    pub fn game_commit(&mut self, surface: &WlSurface, root: &WlSurface) {
        let Some(front) = &self.gaming.front else { return };
        if front.toplevel().is_none_or(|t| t.wl_surface() != root) {
            return;
        }
        let Some(play) = self.gaming.plays.iter_mut().find(|p| p.window == *front) else { return };
        let now = Instant::now();
        for surface in new_images(surface) {
            if play.source.as_ref() == Some(&surface) {
                play.frames.push(now);
            }
            match play.counts.iter_mut().find(|(s, _)| *s == surface) {
                Some((_, n)) => *n += 1,
                None => play.counts.push((surface, 1)),
            }
        }
    }

    /// A pantalla completa, maximizada o de un tamaño parecido. La ventanita de un
    /// lanzador o de un instalador no es estar jugando.
    fn fills_the_screen(&self, window: &Window) -> bool {
        let (size, screen) = (window.geometry().size, self.output_size);
        size.w * size.h * 5 >= screen.w * screen.h * 3
    }

    /// El escritorio guarda los avisos para después: mientras se juega y en el modo consola.
    fn tell_desktop(&mut self) {
        let quiet = self.gaming.seen.is_some() || self.stage.is_some();
        if quiet != self.gaming.told {
            self.gaming.told = quiet;
            hotkeys::send(if quiet { Hotkey::GameStarted } else { Hotkey::GameLeft });
        }
    }

    pub fn gaming_tick(&mut self) {
        self.stage_tick();
        self.measure_game();
        self.tell_desktop();
    }

    fn measure_game(&mut self) {
        let window = if self.lock.active { None } else { self.window_in_use().filter(|w| self.fills_the_screen(w)) };
        if let Some(window) = &window {
            let app = super::focus::app_of(window);
            if self.gaming.known.as_ref().is_none_or(|k| k.window != *window || k.app != app) {
                self.gaming.known = Some(Known::ask(window, app));
            }
        }
        let now = Instant::now();
        // Con la consola encima el juego sigue ahí: el modo no se apaga ni salen los avisos.
        let covered = window.is_none() && !self.lock.active && self.console_in_front();
        let front = window.filter(|w| self.gaming.known.as_ref().is_some_and(|k| k.window == *w && k.is_game()));
        let gaming = &mut self.gaming;
        if front != gaming.front {
            // Lo que pase mientras no se mira no cuenta en la partida.
            gaming.plays.iter_mut().filter(|p| Some(&p.window) != front.as_ref()).for_each(|p| p.frames.pause());
            if let Some(window) = &front
                && !gaming.plays.iter().any(|p| p.window == *window)
            {
                let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                gaming.plays.push(Play {
                    window: window.clone(),
                    app: gaming.known.as_ref().map(|k| k.app.clone()).unwrap_or_default(),
                    title: super::focus::title_of(window),
                    started,
                    since: now,
                    source: None,
                    counts: Vec::new(),
                    frames: Frames::default(),
                    cpu: Mean::default(),
                    gpu: Mean::default(),
                    hottest: None,
                });
            }
            if front.is_some() {
                gaming.last = front.clone();
            }
            gaming.front = front;
            gaming.refreshed = None;
        }
        self.finish_plays(false);
        let gaming = &mut self.gaming;
        if gaming.front.is_some() {
            if gaming.seen.replace(now).is_none() {
                let app = gaming.known.as_ref().map(|k| k.app.as_str()).unwrap_or_default();
                eprintln!("{{\"game_mode\":\"on\",\"app_id\":{app:?}}}");
                gaming.sensors = Some(Sensors::find(Path::new("/")));
            }
        } else if covered {
            gaming.seen = gaming.seen.map(|_| now);
        } else if gaming.seen.is_some_and(|at| now.duration_since(at) > HOLD) {
            eprintln!("{{\"game_mode\":\"off\"}}");
            gaming.seen = None;
            gaming.sensors = None;
            if gaming.meter.take().is_some() {
                self.wake();
            }
            return;
        }
        if self.gaming.front.is_some() && self.gaming.refreshed.is_none_or(|at| now.duration_since(at) >= REFRESH) {
            self.refresh_meter(now);
        }
    }

    fn refresh_meter(&mut self, now: Instant) {
        let gaming = &mut self.gaming;
        let first = gaming.refreshed.replace(now).is_none();
        let Some(play) = gaming.plays.iter_mut().find(|p| Some(&p.window) == gaming.front.as_ref()) else { return };
        // Manda la superficie que más imágenes nuevas trae: algunos juegos dibujan en una
        // interior y la de la ventana se queda quieta.
        let busiest = play.counts.iter().max_by_key(|(_, n)| *n).map(|(s, _)| s.clone());
        if busiest.is_some() && busiest != play.source {
            play.source = busiest;
            play.frames.pause();
        }
        play.counts.clear();
        // Muchos juegos lo ponen después de abrir la ventana.
        let title = super::focus::title_of(&play.window);
        if !title.is_empty() {
            play.title = title;
        }
        let load = match gaming.sensors.as_mut() {
            Some(sensors) => {
                if first {
                    sensors.forget();
                }
                sensors.read(now)
            }
            None => Load::default(),
        };
        play.cpu.add(load.cpu);
        play.gpu.add(load.gpu);
        play.hottest = load.temp.into_iter().chain(play.hottest).reduce(f32::max);
        let kind = cairn_shell::preferences::cached().1.unwrap_or_default().game_meter;
        let meter = (kind != "no").then(|| {
            let full = (kind == "completo").then_some(load);
            let canvas = with_text(|text| game_meter::draw(play.frames.live(now), full, text));
            let mut bytes = vec![0u8; canvas.width * canvas.height * 4];
            canvas.write_argb8888(&mut bytes);
            let size = (canvas.width as i32, canvas.height as i32);
            MemoryRenderBuffer::from_slice(&bytes, Fourcc::Argb8888, size, 1, Transform::Normal, None)
        });
        if meter.is_some() || gaming.meter.is_some() {
            gaming.meter = meter;
            self.wake();
        }
    }

    /// Cómo va la última partida, para la consola: segundos, imágenes por segundo, las del
    /// 1 % peor, grados y el `app_id` y el título de su ventana. Vacío si no se juega.
    pub fn played_now(&self) -> String {
        let Some(play) = self.gaming.plays.iter().find(|p| Some(&p.window) == self.gaming.last.as_ref()) else { return "\n".into() };
        let total = play.frames.total();
        let clean = |v: &str| v.replace(['\t', '\n', '\r'], " ");
        let hottest = play.hottest.map(|t| format!("{t:.0}")).unwrap_or_default();
        format!("{:.0}\t{:.0}\t{:.0}\t{hottest}\t{}\t{}\n", play.since.elapsed().as_secs_f64(), total.fps, total.low, clean(&play.app), clean(&play.title))
    }

    /// Guarda las partidas de los juegos que se cerraron, o todas al terminar la sesión.
    pub fn finish_plays(&mut self, all: bool) {
        let gone = |p: &Play| all || !p.window.alive();
        if !self.gaming.plays.iter().any(gone) {
            return;
        }
        let (over, open) = std::mem::take(&mut self.gaming.plays).into_iter().partition(gone);
        self.gaming.plays = open;
        for play in over {
            let total = play.frames.total();
            if total.seconds < SHORTEST {
                continue;
            }
            let session = Session {
                app: play.app,
                title: play.title,
                started: play.started,
                total,
                size: (self.output_size.w, self.output_size.h),
                hottest: play.hottest,
                cpu: play.cpu.get(),
                gpu: play.gpu.get(),
            };
            eprintln!(
                "{{\"game_session\":{:?},\"seconds\":{:.1},\"fps\":{:.1},\"low\":{:.1}}}",
                session.app, total.seconds, total.fps, total.low
            );
            let save = move || {
                if let Some(path) = game_meter::sessions_path()
                    && let Err(e) = session.save(&path, Path::new("/"))
                {
                    eprintln!("cairn-compositor: {}: {e}", path.display());
                }
            };
            if all { save() } else { drop(std::thread::spawn(save)) }
        }
    }

    /// El medidor, en la esquina de la pantalla del juego. `origin` es la de la salida.
    pub fn meter_element(&self, renderer: &mut GlowRenderer, origin: Point<i32, Logical>) -> Option<MemoryRenderBufferRenderElement<GlowRenderer>> {
        let meter = self.gaming.meter.as_ref()?;
        let at = self.space.element_location(self.gaming.front.as_ref()?)? - origin + Point::from((MARGIN, MARGIN));
        MemoryRenderBufferRenderElement::from_buffer(renderer, at.to_f64().to_physical(1.), meter, None, None, None, Kind::Unspecified).ok()
    }
}
