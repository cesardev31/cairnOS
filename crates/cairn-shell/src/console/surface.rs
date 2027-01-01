//! La consola en la pantalla. La portada es una capa que ocupa el sitio del fondo: al verla, el
//! compositor le da la pantalla entera y pone encima los juegos (ver su módulo `stage`). El
//! panel y lo abierto son otra capa, por encima de todo, que solo está mientras se usa.
//!
//! La arranca el escritorio al pulsar el botón central y le avisa por la entrada estándar
//! cada vez que se vuelve a pulsar. Con un juego delante suelta el mando, no dibuja y se queda
//! solo con la imagen de la portada, que así ya está al salir de él.

use std::ffi::OsString;
use std::io::Read;
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_buffer::{self, WlBuffer}, wl_callback::{self, WlCallback}, wl_compositor::WlCompositor, wl_keyboard::{self, WlKeyboard},
        wl_output::{self, WlOutput}, wl_pointer::{self, WlPointer}, wl_registry::{self, WlRegistry}, wl_seat::{self, WlSeat},
        wl_shm::{self, WlShm}, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1}, wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1 as Handle},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1}, zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

use super::{Act, By, Console, Display, Open, Played, View};
use crate::controls::{Command, Monitor};
use crate::gamepad::{Button, Gamepads, repeat};
use crate::games::{self, Places};
use crate::i18n::trf;
use crate::text::FontText;
use crate::wayland::{compositor_request, retry_later};

/// Sin nada abierto ni a la vista, lo que se espera antes de terminar: un juego que se cierra
/// puede estar cambiando de ventana.
const GONE: Duration = Duration::from_secs(3);
/// Cada cuánto se avisa al compositor de que se usa el mando.
const AWAKE: Duration = Duration::from_secs(10);
/// El escenario aparta lo que había mientras entra la portada; si no lo hace, no lo hará.
const ENTERING: Duration = Duration::from_millis(900);
/// Cuándo se deja de dibujar detrás de un juego: ya terminó de aparecer.
const RESTING: Duration = Duration::from_millis(600);
/// Una ventana que se va tan pronto era la antesala del juego (un aviso, su lanzador).
const ANTEROOM: Duration = Duration::from_secs(20);
/// El aro de la espera: con treinta veces por segundo basta, y el equipo está abriendo un juego.
const SPIN: Duration = Duration::from_millis(33);

struct Buffer {
    buffer: WlBuffer,
    map: memmap2::MmapMut,
    busy: bool,
    /// Qué dibujo tiene: solo sobre el último se puede mover el aro.
    drawn: u64,
}

/// Una capa: la portada o lo que va encima.
struct Sheet {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    size: (u32, u32),
    configured: bool,
    /// El compositor aún no enseñó el último dibujo.
    pending: bool,
    buffers: Vec<Buffer>,
    /// Distingue sus búferes y avisos de los de otras.
    generation: u64,
    output: Option<WlOutput>,
    /// Cuándo se vio por primera vez.
    shown: Option<Instant>,
    /// Hay algo nuevo que dibujar.
    dirty: bool,
    drawn: u64,
    spun: Option<Instant>,
}

impl Sheet {
    fn destroy(self) {
        self.layer.destroy();
        self.surface.destroy();
        for b in self.buffers {
            b.buffer.destroy();
        }
    }

    fn can_draw(&self) -> bool {
        self.configured && !self.pending && (self.buffers.len() < 2 || self.buffers.iter().any(|b| !b.busy))
    }

    /// Un búfer libre; se crean según hacen falta.
    fn free(&mut self, shm: &WlShm, qh: &QueueHandle<App>) -> Result<Option<usize>, String> {
        if let Some(at) = self.buffers.iter().position(|b| !b.busy) {
            return Ok(Some(at));
        }
        if self.buffers.len() >= 2 {
            return Ok(None);
        }
        let (w, h) = self.size;
        let bytes = (w * h * 4) as usize;
        let fd = rustix::fs::memfd_create("cairn-console", rustix::fs::MemfdFlags::CLOEXEC).map_err(|e| e.to_string())?;
        rustix::fs::ftruncate(&fd, bytes as u64).map_err(|e| e.to_string())?;
        // SAFETY: el memfd es privado y mide `bytes`.
        let map = unsafe { memmap2::MmapOptions::new().len(bytes).map_mut(&fd).map_err(|e| e.to_string())? };
        let pool = shm.create_pool(fd.as_fd(), bytes as i32, qh, ());
        let buffer = pool.create_buffer(0, w as i32, h as i32, w as i32 * 4, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        self.buffers.push(Buffer { buffer, map, busy: false, drawn: 0 });
        Ok(Some(self.buffers.len() - 1))
    }

    /// Cambia un trozo de un búfer.
    fn patch(&mut self, at: usize, (left, top): (usize, usize), small: &crate::paint::Canvas) {
        let mut bytes = vec![0; small.width * small.height * 4];
        small.write_argb8888(&mut bytes);
        for (n, row) in bytes.chunks_exact(small.width * 4).enumerate() {
            let from = ((top + n) * self.size.0 as usize + left) * 4;
            self.buffers[at].map[from..from + row.len()].copy_from_slice(row);
        }
    }

    fn present(&mut self, at: usize, (x, y, w, h): (i32, i32, i32, i32), qh: &QueueHandle<App>) {
        self.buffers[at].busy = true;
        self.surface.attach(Some(&self.buffers[at].buffer), 0, 0);
        self.surface.damage_buffer(x, y, w, h);
        self.surface.frame(qh, self.generation);
        self.surface.commit();
        self.pending = true;
    }
}

/// Lo que solo hace falta mientras alguien mira la consola.
struct Live {
    pads: Gamepads,
    controls: Option<Monitor>,
}

struct Top {
    number: u32,
    handle: Handle,
    app: String,
    title: String,
    /// De qué juego es, si ella no lo dice.
    owner: Option<String>,
    active: bool,
    minimized: bool,
    output: Option<WlOutput>,
}

struct Screen {
    output: WlOutput,
    name: String,
    at: (i32, i32),
    size: (i32, i32),
}

#[derive(Default)]
struct Globals {
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    layers: Option<ZwlrLayerShellV1>,
    seat: Option<WlSeat>,
    shapes: Option<WpCursorShapeManagerV1>,
    manager: Option<Manager>,
}

/// El juego que se pidió abrir.
struct Launched {
    id: String,
    at: Instant,
    /// Ventanas que ya había.
    before: u32,
    /// La que se dio por suya y cuándo llegó.
    came: Option<(u32, Instant)>,
}

struct App {
    globals: Globals,
    screens: Vec<Screen>,
    /// Conector de cada pantalla, por el nombre que le da el compositor.
    connectors: Vec<(String, String)>,
    tops: Vec<Top>,
    next: u32,
    /// Ventanas por orden de uso, la última primero.
    recent: Vec<u32>,
    places: Places,
    library: Vec<games::Game>,
    console: Console,
    home: Option<Sheet>,
    /// La portada de antes, mientras se muda a otra pantalla.
    leaving: Option<Sheet>,
    /// El panel o lo abierto.
    over: Option<Sheet>,
    live: Option<Live>,
    generation: u64,
    /// La portada ya tuvo la pantalla para ella.
    entered: bool,
    covered: bool,
    /// Cuándo toca dejar lista la portada de detrás y soltar lo demás.
    rest: Option<Instant>,
    done: bool,
    launched: Option<Launched>,
    /// Desde cuándo no hay nada abierto ni a la vista.
    idle: Option<Instant>,
    catalog: Vec<crate::apps::AppEntry>,
    pointer: Option<(WlPointer, Option<WpCursorShapeDeviceV1>)>,
    pointer_at: (f32, f32),
    pointer_serial: u32,
    pointer_shown: bool,
    held: Option<u32>,
    again: Option<(Button, Instant)>,
    told: Option<Instant>,
    /// Cuándo se pidió lo que aún no se ha visto.
    asked: Option<Instant>,
    /// Minuto que enseña el reloj.
    minute: u64,
}

/// La tecla que hace de cada botón, por su sitio: no depende de la distribución.
fn key_button(key: u32) -> Option<Button> {
    Some(match key {
        103 => Button::Up,
        108 => Button::Down,
        105 => Button::Left,
        106 => Button::Right,
        28 | 96 | 57 => Button::A,
        1 | 14 => Button::B,
        111 => Button::Y,
        104 => Button::Lb,
        15 | 109 => Button::Rb,
        _ => return None,
    })
}

fn minute() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 60)
}

impl App {
    fn window_kind(&self, top: &Top) -> games::Window {
        match (games::window(&self.library, &top.app, &top.title), &top.owner) {
            (games::Window::Unknown, Some(id)) => games::Window::Known(id.clone()),
            (kind, _) => kind,
        }
    }

    /// Los procesos del juego de esa ventana.
    fn processes(&self, window: u32) -> Vec<games::closing::Process> {
        let Some(top) = self.tops.iter().find(|t| t.number == window) else { return Vec::new() };
        let game = match self.window_kind(top) {
            games::Window::Known(id) => self.library.iter().find(|g| g.id == id),
            games::Window::Unknown => None,
            games::Window::Other => return Vec::new(),
        };
        let ids: Vec<&str> = game.map(|g| g.id.as_str()).into_iter().chain([top.app.as_str()]).collect();
        games::closing::processes(std::path::Path::new("/proc"), &ids, game.and_then(|g| g.dir.as_deref()))
    }

    /// Averigua de qué juego es una ventana que no lo dice.
    fn claim(&mut self, index: usize) {
        let top = &self.tops[index];
        if top.owner.is_none() && self.window_kind(top) == games::Window::Unknown {
            self.tops[index].owner = games::running(std::path::Path::new("/proc"), &self.library);
        }
    }

    fn is_game(&self, top: &Top) -> bool {
        self.window_kind(top) != games::Window::Other
    }

    fn touch(&mut self) {
        for sheet in [&mut self.over, &mut self.home].into_iter().flatten() {
            sheet.dirty = true;
        }
    }

    fn sync_open(&mut self) {
        let order = |top: &Top| self.recent.iter().position(|n| *n == top.number).unwrap_or(usize::MAX);
        let (mut open, mut apps): (Vec<(usize, Open)>, Vec<(usize, Open)>) = (Vec::new(), Vec::new());
        for top in &self.tops {
            let one = |game, app| Open { window: top.number, game, title: top.title.clone(), app };
            match self.window_kind(top) {
                games::Window::Known(id) => open.push((order(top), one(Some(id), None))),
                games::Window::Unknown => open.push((order(top), one(None, None))),
                games::Window::Other if top.app.is_empty() || top.app == crate::DIALOG_APP_ID => {}
                games::Window::Other => {
                    let id = crate::apps::dock_id_for(&top.app, &self.catalog);
                    let name = self.catalog.iter().find(|a| a.id == id).map_or_else(|| top.title.clone(), |a| a.name.clone());
                    apps.push((order(top), one(None, Some((id, name)))));
                }
            }
        }
        open.sort_by_key(|(order, _)| *order);
        apps.sort_by_key(|(order, _)| *order);
        // Un juego con varias ventanas es uno: cuenta la última usada.
        let mut list: Vec<Open> = Vec::new();
        for (_, o) in open {
            if o.game.is_none() || !list.iter().any(|l| l.game == o.game) {
                list.push(o);
            }
        }
        let front = self.front().map(|t| t.number);
        self.console.set_open(list);
        self.console.set_apps(apps.into_iter().map(|(_, o)| o).collect(), front);
        self.console.set_behind(self.waiting_window().is_some());
        self.touch();
    }

    fn reload(&mut self) {
        self.library = games::library(&self.places);
        self.console.set_games(self.library.clone());
        self.sync_open();
    }

    /// Lo que se ve en la pantalla de la portada. Sin portada, el juego que se está usando.
    fn front(&self) -> Option<&Top> {
        let Some(home) = self.home.as_ref().filter(|_| self.entered) else {
            return self.tops.iter().find(|t| t.active && self.is_game(t));
        };
        let here = |t: &&Top| !t.minimized && t.output.is_some() && (t.output == home.output || self.screens.len() == 1);
        let used = |t: &&Top| self.recent.iter().position(|n| *n == t.number).unwrap_or(usize::MAX);
        self.tops.iter().filter(here).min_by_key(used)
    }

    /// Se ve la portada.
    fn at_home(&self) -> bool {
        self.home.is_some() && !self.covered
    }

    /// Pulsaron el botón central (o Super + G); `held`, lo mantienen.
    fn called(&mut self, held: bool, qh: &QueueHandle<Self>) {
        if held {
            if self.over.is_none() || self.console.view() != View::Switch {
                self.show_over(View::Switch, qh);
            }
        } else if self.over.is_some() {
            self.press(Button::Guide, By::Keys, qh);
        } else if self.at_home() {
            self.press(Button::Guide, By::Keys, qh);
        } else if self.front().is_some() {
            self.show_over(View::Panel, qh);
        } else {
            self.show_home(qh);
        }
    }

    fn sheet(&mut self, output: Option<WlOutput>, layer: Layer, name: &str, keys: KeyboardInteractivity, qh: &QueueHandle<Self>) -> Option<Sheet> {
        let (Some(compositor), Some(layers)) = (&self.globals.compositor, &self.globals.layers) else { return None };
        let surface = compositor.create_surface(qh, ());
        let layer = layers.get_layer_surface(&surface, output.as_ref(), layer, name.into(), qh, ());
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(keys);
        surface.commit();
        self.generation += 1;
        Some(Sheet {
            surface,
            layer,
            size: (0, 0),
            configured: false,
            pending: false,
            buffers: Vec::new(),
            generation: self.generation,
            output,
            shown: None,
            dirty: true,
            drawn: 0,
            spun: None,
        })
    }

    /// Empieza el modo consola: en la pantalla elegida, en la del juego o en la del puntero.
    fn show_home(&mut self, qh: &QueueHandle<Self>) {
        let chosen = crate::preferences::load().unwrap_or_default().console_screen;
        let chosen = self.screens.iter().find(|s| !chosen.is_empty() && self.connector(&s.name) == chosen);
        let output = chosen.map(|s| s.output.clone()).or_else(|| self.front().and_then(|t| t.output.clone())).or_else(|| self.under_pointer());
        self.reload();
        self.entered = false;
        self.covered = false;
        self.console.show(View::Home);
        self.home_on(output.or_else(|| self.screens.first().map(|s| s.output.clone())), qh);
        self.show_screens();
        self.asked = Some(Instant::now());
        eprintln!("{{\"console\":\"home\"}}");
    }

    fn home_on(&mut self, output: Option<WlOutput>, qh: &QueueHandle<Self>) {
        let sheet = self.sheet(output, Layer::Bottom, crate::CONSOLE_HOME_LAYER, KeyboardInteractivity::OnDemand, qh);
        if let Some(old) = std::mem::replace(&mut self.home, sheet) {
            if let Some(older) = self.leaving.replace(old) {
                older.destroy();
            }
        }
    }

    fn under_pointer(&self) -> Option<WlOutput> {
        if self.screens.len() < 2 {
            return None;
        }
        let answer = compositor_request("pointer")?;
        let (x, y) = answer.trim().split_once('\t')?;
        let (x, y) = (x.parse::<f32>().ok()? as i32, y.parse::<f32>().ok()? as i32);
        let inside = |s: &&Screen| x >= s.at.0 && y >= s.at.1 && x < s.at.0 + s.size.0 && y < s.at.1 + s.size.1;
        self.screens.iter().find(inside).map(|s| s.output.clone())
    }

    fn connector(&self, output: &str) -> String {
        self.connectors.iter().find(|(o, _)| o == output).map_or_else(|| output.to_string(), |(_, c)| c.clone())
    }

    /// Las pantallas que hay y en cuál está la portada.
    fn show_screens(&mut self) {
        let heads = crate::displays::read_published();
        let list = self.screens.iter().map(|s| {
            let id = self.connector(&s.name);
            let name = heads.iter().find(|h| h.connector == id).map_or_else(|| id.clone(), |h| h.label());
            Display { id, name }
        });
        let list: Vec<Display> = list.collect();
        let here = self.home.as_ref().and_then(|h| h.output.as_ref());
        let here = self.screens.iter().find(|s| Some(&s.output) == here).map(|s| self.connector(&s.name)).unwrap_or_default();
        self.console.set_displays(list, here);
    }

    /// El panel o lo abierto, encima de lo que haya.
    fn show_over(&mut self, view: View, qh: &QueueHandle<Self>) {
        self.reload();
        if view == View::Switch && self.console.open().is_empty() && !self.console.has_apps() {
            if !self.at_home() && self.home.is_none() {
                self.show_home(qh);
            }
            return;
        }
        let played = compositor_request("game").and_then(|a| Played::parse(&a)).filter(|_| !self.console.open().is_empty());
        self.console.set_played(played);
        self.console.show(view);
        self.rest = None;
        let output = match &self.home {
            Some(home) => home.output.clone(),
            None => self.front().and_then(|t| t.output.clone()),
        };
        if self.over.is_none() {
            self.asked = Some(Instant::now());
            self.over = self.sheet(output, Layer::Overlay, crate::CONSOLE_LAYER, KeyboardInteractivity::Exclusive, qh);
        }
        self.touch();
        eprintln!("{{\"console\":\"{}\"}}", if view == View::Panel { "panel" } else { "open" });
    }

    /// Quita lo de encima. El mando vuelve al juego si es lo que queda.
    fn close_over(&mut self) {
        let Some(over) = self.over.take() else { return };
        over.destroy();
        self.again = None;
        self.held = None;
        if self.at_home() {
            self.console.uncover();
            self.touch();
        } else {
            self.rest = Some(Instant::now());
            eprintln!("{{\"console\":\"hidden\"}}");
        }
    }

    /// Mando, volumen y batería, solo mientras hay alguien mirando.
    fn keep_live(&mut self) {
        let wanted = self.over.is_some() || self.at_home();
        if wanted == self.live.is_some() {
            return;
        }
        if let Some(mut live) = self.live.take() {
            live.pads.keep(false);
            self.again = None;
            self.held = None;
            return;
        }
        let mut pads = Gamepads::default();
        pads.keep(true);
        let controls = crate::controls::spawn().map_err(|e| eprintln!("cairn-console: {e}")).ok();
        if let Some(c) = &controls {
            c.send(Command::Watch(true));
        }
        self.live = Some(Live { pads, controls });
    }

    fn press(&mut self, button: Button, by: By, qh: &QueueHandle<Self>) {
        let waited = self.console.opening().is_some();
        let acts = self.console.press(button, by, Instant::now());
        if waited && self.console.opening().is_none() && acts.is_empty() {
            self.launched = None;
            compositor_request("stage\tcalm");
        }
        self.run(acts, qh);
    }

    fn run(&mut self, acts: Vec<Act>, qh: &QueueHandle<Self>) {
        self.touch();
        for act in acts {
            self.act(act, qh);
        }
    }

    fn act(&mut self, act: Act, qh: &QueueHandle<Self>) {
        let send = |app: &Self, command| {
            if let Some(c) = app.live.as_ref().and_then(|s| s.controls.as_ref()) {
                c.send(command);
            }
        };
        match act {
            Act::Launch(id) => self.launch(&id),
            Act::Activate(window) => {
                self.launched = None;
                self.enter(window);
            }
            Act::Close(window) => {
                let Some(top) = self.tops.iter().find(|t| t.number == window) else { return };
                top.handle.close();
                let name = self.console.name_of_window(window);
                self.console.say(trf("Cerrando {}…", &[&name]), Instant::now());
                if !self.processes(window).is_empty() {
                    self.console.asked_to_close(window, Instant::now());
                }
            }
            Act::Force(window) => {
                let list = self.processes(window);
                let name = self.console.name_of_window(window);
                eprintln!("{{\"console\":\"force\",\"processes\":{}}}", list.len());
                games::closing::force(list);
                self.console.say(trf("Cerrando {}…", &[&name]), Instant::now());
            }
            Act::Hide => self.close_over(),
            Act::Home => {
                if self.home.is_some() {
                    compositor_request("stage\thome");
                    // Ya no se ven: el aviso de cada una viene detrás.
                    let here = self.home.as_ref().and_then(|h| h.output.clone());
                    self.tops.iter_mut().filter(|t| t.output == here).for_each(|t| t.minimized = true);
                    self.covered = false;
                    self.close_over();
                    self.console.back(View::Home);
                    eprintln!("{{\"console\":\"home\"}}");
                } else {
                    self.show_home(qh);
                    if let Some(over) = self.over.take() {
                        over.destroy();
                    }
                }
            }
            Act::Peek => {
                let window = self.waiting_window().map(|t| t.number);
                self.launched = None;
                match window {
                    Some(window) => self.enter(window),
                    None => drop(compositor_request("stage\tcalm")),
                }
            }
            Act::Leave => {
                let wait = compositor_request("stage\tleave").and_then(|ms| ms.trim().parse().ok()).unwrap_or(0);
                std::thread::sleep(Duration::from_millis(wait));
                self.done = true;
            }
            Act::Screen(id) => {
                let output = self.screens.iter().find(|s| self.connector(&s.name) == id).map(|s| s.output.clone());
                if output.is_some() {
                    self.home_on(output, qh);
                    // Lo que había en esa pantalla aún se está apartando: no es un juego delante.
                    self.entered = false;
                    self.prefer(|p| p.console_screen = id);
                }
            }
            Act::Dark(dark) => {
                compositor_request(if dark { "stage\tdark on" } else { "stage\tdark off" });
                self.prefer(|p| p.console_dark = dark);
            }
            Act::Volume(v) => send(self, Command::Volume(v)),
            Act::Mute => send(self, Command::ToggleMute),
            Act::Brightness(v) => send(self, Command::Brightness(v)),
            Act::Profile(p) => send(self, Command::Profile(p)),
            Act::Power(p) => send(self, Command::Power(p)),
            Act::Meter(id) => self.prefer(|p| p.game_meter = id.into()),
        }
    }

    fn prefer(&self, change: impl FnOnce(&mut crate::preferences::Desktop)) {
        let mut prefs = crate::preferences::load().unwrap_or_default();
        change(&mut prefs);
        if let Err(e) = crate::preferences::save(&prefs) {
            eprintln!("cairn-console: {e}");
        }
    }

    /// Delante esa ventana, y lo de encima fuera. En ese orden: si la capa se fuera antes, el
    /// teclado pasaría un momento por otra.
    fn enter(&mut self, window: u32) {
        if let (Some(top), Some(seat)) = (self.tops.iter().find(|t| t.number == window), &self.globals.seat) {
            top.handle.activate(seat);
        }
        self.close_over();
    }

    fn launch(&mut self, id: &str) {
        let Some(game) = self.library.iter().find(|g| g.id == id).cloned() else { return };
        let args: Vec<OsString> = game.exec.iter().map(OsString::from).collect();
        let now = Instant::now();
        compositor_request("stage\texpect");
        match crate::launch::run_args(&game.id, &args) {
            Ok(_) => {
                games::note_played(&self.places, id);
                self.catalog = crate::apps::catalog();
                self.launched = Some(Launched { id: id.into(), at: now, before: self.next, came: None });
                self.console.launched(id, now);
                eprintln!("{{\"console\":\"launch\",\"game\":{id:?}}}");
            }
            Err(e) => {
                compositor_request("stage\tcalm");
                eprintln!("cairn-console: {e}");
                self.console.say(trf("No se pudo abrir {}", &[&game.name]), now);
            }
        }
    }

    /// Una ventana que se abrió mientras se espera al juego y no es él.
    fn waiting_window(&self) -> Option<&Top> {
        let before = self.launched.as_ref()?.before;
        self.tops.iter().rev().find(|t| t.number > before && !t.app.is_empty() && t.minimized)
    }

    /// Ya está aquí el juego que se abría: su ventana o una de un programa que nadie conoce.
    fn arrived(&self) -> Option<u32> {
        let id = self.console.opening()?;
        let before = self.launched.as_ref().filter(|l| l.came.is_none())?.before;
        let new = || self.tops.iter().filter(|t| t.number > before && !t.app.is_empty());
        let it = new().find(|t| matches!(self.window_kind(t), games::Window::Known(known) if known == id));
        let game = || new().find(|t| self.is_game(t));
        let stranger = || new().find(|t| !self.catalog.iter().any(|a| a.id == crate::apps::dock_id_for(&t.app, &self.catalog)) && crate::launch::dock_app_id(&t.app).is_none() && t.app != crate::DIALOG_APP_ID);
        it.or_else(game).or_else(stranger).map(|t| t.number)
    }

    /// Lo que cambia según qué ventana hay delante de la portada.
    fn follow(&mut self, now: Instant) {
        if let Some(window) = self.arrived() {
            // El compositor ya enseña los juegos; un programa que nadie conoce espera a esto.
            if let Some(top) = self.tops.iter().find(|t| t.number == window).filter(|t| t.minimized)
                && let Some(seat) = &self.globals.seat
            {
                top.handle.activate(seat);
            }
            self.launched.as_mut().expect("se está abriendo").came = Some((window, now));
        }
        let Some(home) = &self.home else { return };
        if !self.entered {
            let free = self.tops.iter().all(|t| t.minimized || t.output != home.output);
            self.entered = home.shown.is_some_and(|at| (free && at.elapsed() > Duration::from_millis(50)) || at.elapsed() > ENTERING);
            if !self.entered {
                return;
            }
            if self.console.dark() {
                compositor_request("stage\tdark on");
            }
        }
        let covered = self.front().is_some();
        if covered == self.covered {
            return;
        }
        self.covered = covered;
        if covered {
            self.rest = Some(now + RESTING);
            if self.over.is_none() {
                eprintln!("{{\"console\":\"hidden\"}}");
            }
            return;
        }
        self.rest = None;
        // Lo que se cerró enseguida era la antesala: el juego aún viene.
        let soon = self.launched.as_ref().filter(|l| l.came.is_some_and(|(w, at)| now.duration_since(at) < ANTEROOM && !self.tops.iter().any(|t| t.number == w)));
        let soon = soon.map(|l| (l.id.clone(), l.at));
        self.reload();
        if self.over.is_none() || self.console.view() == View::Panel {
            if let Some(over) = self.over.take() {
                over.destroy();
            }
            self.console.back(View::Home);
            if let Some((id, at)) = soon {
                self.console.launched(&id, at);
                if let Some(l) = &mut self.launched {
                    (l.before, l.came) = (self.next, None);
                }
                compositor_request("stage\texpect");
            } else {
                self.launched = None;
            }
            self.asked = Some(now);
            eprintln!("{{\"console\":\"home\"}}");
        }
        self.touch();
    }

    /// Con un juego delante: la portada se queda dibujada como se verá al salir de él, y se
    /// sueltan las imágenes y el segundo búfer.
    fn settle(&mut self, now: Instant, text: &mut FontText, qh: &QueueHandle<Self>) -> Result<(), String> {
        if self.over.is_some() || self.rest.is_none_or(|at| now < at) {
            return Ok(());
        }
        self.rest = None;
        if let (Some(home), true) = (&mut self.home, self.covered) {
            self.console.back(View::Home);
            if let Some(shm) = &self.globals.shm
                && let Some(at) = home.free(shm, qh)?
            {
                let (w, h) = home.size;
                let canvas = self.console.still(w, h, text);
                canvas.write_argb8888(&mut home.buffers[at].map);
                home.present(at, (0, 0, w as i32, h as i32), qh);
                home.dirty = false;
            }
        }
        self.console.rest();
        Ok(())
    }

    /// Sin portada ni panel, la consola solo sigue ahí por si se vuelve al juego.
    fn watch(&mut self, now: Instant) {
        if self.home.is_some() || self.over.is_some() || self.front().is_some() {
            self.idle = None;
        } else if now.duration_since(*self.idle.get_or_insert(now)) >= GONE {
            self.done = true;
        }
    }

    fn pads(&mut self, now: Instant, qh: &QueueHandle<Self>) {
        let Some(live) = &mut self.live else { return };
        let pressed = live.pads.poll(now);
        let held = live.pads.guide_held();
        if pressed.is_empty() && !held {
            return;
        }
        if self.told.is_none_or(|at| now.duration_since(at) >= AWAKE) {
            self.told = Some(now);
            compositor_request("pad");
        }
        self.show_pointer(false);
        for button in pressed {
            self.press(button, By::Pad, qh);
        }
        if held {
            self.called(true, qh);
        }
    }

    fn show_pointer(&mut self, on: bool) {
        let Some((pointer, shape)) = &self.pointer else { return };
        if on == self.pointer_shown {
            return;
        }
        self.pointer_shown = on;
        match shape {
            Some(shape) if on => shape.set_shape(self.pointer_serial, Shape::Default),
            _ if !on => pointer.set_cursor(self.pointer_serial, None, 0, 0),
            _ => {}
        }
    }

    /// La capa que se está dibujando: lo de encima manda.
    fn drawing(&mut self) -> Option<&mut Sheet> {
        let home = !self.covered;
        self.over.as_mut().or(self.home.as_mut().filter(|_| home))
    }

    fn paint(&mut self, now: Instant, text: &mut FontText, qh: &QueueHandle<Self>) -> Result<(), String> {
        // La portada de detrás de lo abierto no cambia: se queda como estaba.
        let home = !self.covered;
        let Some(sheet) = self.over.as_mut().or(self.home.as_mut().filter(|_| home)) else { return Ok(()) };
        if !sheet.can_draw() {
            return Ok(());
        }
        let shm = self.globals.shm.as_ref().ok_or("falta wl_shm")?;
        let (w, h) = sheet.size;
        if !sheet.dirty {
            if !self.console.spinning() || sheet.spun.is_some_and(|at| now.duration_since(at) < SPIN) {
                return Ok(());
            }
            let Some(at) = sheet.free(shm, qh)? else { return Ok(()) };
            if sheet.buffers[at].drawn == sheet.drawn
                && let Some(((left, top), small)) = self.console.spin(now, text)
            {
                sheet.spun = Some(now);
                sheet.patch(at, (left, top), &small);
                sheet.present(at, (left as i32, top as i32, small.width as i32, small.height as i32), qh);
                return Ok(());
            }
            // Este búfer no tiene la imagen: se dibuja entera una vez.
            sheet.drawn -= 1;
        }
        let Some(at) = sheet.free(shm, qh)? else { return Ok(()) };
        let canvas = self.console.paint(w, h, text);
        canvas.write_argb8888(&mut sheet.buffers[at].map);
        self.console.recycle(canvas);
        sheet.drawn += 1;
        sheet.buffers[at].drawn = sheet.drawn;
        // El aro, también en el dibujo entero: si no, parpadearía.
        if let Some((corner, small)) = self.console.spin(now, text) {
            sheet.patch(at, corner, &small);
            sheet.spun = Some(now);
        }
        sheet.present(at, (0, 0, w as i32, h as i32), qh);
        if let Some(asked) = self.asked.take() {
            eprintln!("{{\"shown_ms\":{}}}", asked.elapsed().as_millis());
        }
        sheet.dirty = self.console.moving();
        Ok(())
    }

    /// Espera a que pase algo: una ventana, el mando, otra llamada o que toque dibujar.
    fn wait(&mut self, now: Instant) -> Duration {
        let until = |at: Option<Instant>| at.map_or(Duration::from_secs(3600), |at| at.saturating_duration_since(now));
        let mut wait = until(self.rest).min(until(self.again.map(|(_, at)| at))).min(until(self.idle.map(|at| at + GONE)));
        if self.home.is_some() && !self.entered {
            wait = wait.min(Duration::from_millis(40));
        }
        let Some(live) = &self.live else { return wait };
        // El reloj, y lo que caduca.
        wait = wait.min(live.pads.wait(now)).min(Duration::from_secs(1));
        let spinning = self.console.spinning();
        if let Some(sheet) = self.drawing().filter(|s| s.can_draw()) {
            if sheet.dirty {
                return Duration::ZERO;
            }
            if spinning {
                wait = wait.min(until(sheet.spun.map(|at| at + SPIN).or(Some(now))));
            }
        }
        wait
    }
}

/// ¿Espera una llamada del escritorio en la entrada? El cierre no cuenta.
fn waiting_call() -> bool {
    let calls = std::io::stdin();
    let mut fds = [PollFd::new(&calls, PollFlags::IN)];
    matches!(rustix::event::poll(&mut fds, Some(&Timespec { tv_sec: 0, tv_nsec: 0 })), Ok(n) if n > 0) && fds[0].revents().contains(PollFlags::IN)
}

/// Abre la consola y la atiende hasta que se sale de ella. Sin argumentos pide al escritorio
/// que la abra, como el botón central. Con `--open`, `held` si el botón está mantenido.
pub fn run(args: Vec<OsString>) -> Result<(), String> {
    let word = |n: usize| args.get(n).and_then(|a| a.to_str());
    match word(0) {
        None => {
            let sent = crate::hotkeys::send(crate::hotkeys::Hotkey::Console);
            return if sent { Ok(()) } else { Err("no se pudo avisar al escritorio".into()) };
        }
        Some("--open") => {}
        Some(a) => return Err(format!("{a}: opción desconocida")),
    }
    let prefs = crate::preferences::load().unwrap_or_default();
    crate::i18n::set(&prefs.language);
    let places = Places::user().ok_or("falta HOME")?;
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let connectors = compositor_request("stage\tscreens").unwrap_or_default();
    let mut app = App {
        globals: Globals::default(),
        screens: Vec::new(),
        connectors: connectors.lines().filter_map(|l| l.split_once('\t')).map(|(o, c)| (o.into(), c.into())).collect(),
        tops: Vec::new(),
        next: 0,
        recent: Vec::new(),
        console: Console::new(Vec::new(), &prefs),
        library: Vec::new(),
        places,
        home: None,
        leaving: None,
        over: None,
        live: None,
        generation: 0,
        entered: false,
        covered: false,
        rest: None,
        done: false,
        launched: None,
        idle: None,
        catalog: crate::apps::catalog(),
        pointer: None,
        pointer_at: (0., 0.),
        pointer_serial: 0,
        pointer_shown: true,
        held: None,
        again: None,
        told: None,
        asked: None,
        minute: minute(),
    };
    for _ in 0..2 {
        queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    }
    let missing = [(app.globals.layers.is_none(), "wlr-layer-shell"), (app.globals.shm.is_none(), "wl_shm"), (app.globals.manager.is_none(), "la lista de ventanas")];
    if let Some((_, what)) = missing.iter().find(|(missing, _)| *missing) {
        return Err(format!("el compositor no ofrece {what}"));
    }
    app.reload();
    app.called(word(1) == Some("held"), &qh);
    // La letra tarda en prepararse: mientras, el compositor coloca la capa.
    retry_later(conn.flush())?;
    let mut text = FontText::new()?;
    games::refresh(false);
    let mut calls = std::io::stdin();
    let mut listening = true;
    loop {
        let now = Instant::now();
        app.follow(now);
        app.keep_live();
        app.pads(now, &qh);
        if let (Some(button), Some(_)) = (app.held.and_then(key_button), &app.live) {
            let mut pressed = Vec::new();
            app.again = repeat(app.again, Some(button).filter(|b| matches!(b, Button::Up | Button::Down | Button::Left | Button::Right)), now, &mut pressed);
            for button in pressed {
                app.press(button, By::Keys, &qh);
            }
        }
        if let Some(live) = &app.live {
            let mut changed = app.minute != minute();
            if let Some(controls) = &live.controls {
                let _ = (&controls.wake).read(&mut [0; 64]);
                if let Some(status) = controls.updates.try_iter().last() {
                    changed |= app.console.set_status(status);
                }
            }
            changed |= app.console.tick(now) | app.console.poll();
            if changed {
                app.minute = minute();
                app.touch();
            }
        }
        // Ya no hay nada detrás del panel, y se abrió desde el escritorio.
        if app.home.is_none() && app.over.is_some() && app.console.view() == View::Panel && app.front_gone() {
            app.show_home(&qh);
            if let Some(over) = app.over.take() {
                over.destroy();
            }
        }
        app.settle(now, &mut text, &qh)?;
        app.watch(now);
        if app.done {
            // Llamada justo al irse: se atiende. Después se cierra la entrada, para que
            // al escritorio le falle el aviso siguiente y abra otra.
            if listening && app.home.is_none() && app.over.is_none() && waiting_call() && matches!(calls.read(&mut [0; 64]), Ok(n) if n > 0) {
                app.done = false;
                app.called(false, &qh);
                continue;
            }
            break;
        }
        app.paint(now, &mut text, &qh)?;
        retry_later(queue.flush())?;
        let Some(guard) = queue.prepare_read() else {
            queue.dispatch_pending(&mut app).map_err(|e| e.to_string())?;
            continue;
        };
        let wait = app.wait(Instant::now());
        let fd = guard.connection_fd();
        let mut fds = vec![PollFd::new(&fd, PollFlags::IN)];
        if listening {
            fds.push(PollFd::new(&calls, PollFlags::IN));
        }
        if let Some(live) = &app.live {
            fds.extend(live.pads.files().map(|f| PollFd::from_borrowed_fd(f, PollFlags::IN)));
            fds.extend(live.controls.as_ref().map(|c| PollFd::new(&c.wake, PollFlags::IN)));
        }
        let timeout = Timespec { tv_sec: wait.as_secs() as i64, tv_nsec: wait.subsec_nanos().into() };
        match rustix::event::poll(&mut fds, Some(&timeout)) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.to_string()),
        }
        let called = listening && !fds[1].revents().is_empty();
        let wayland = !fds[0].revents().is_empty();
        drop(fds);
        if wayland {
            retry_later(guard.read())?;
        } else {
            drop(guard);
        }
        queue.dispatch_pending(&mut app).map_err(|e| e.to_string())?;
        if called {
            let mut lines = [0; 64];
            match calls.read(&mut lines) {
                // El escritorio se cerró: sin él nadie puede volver a llamarla.
                Ok(0) | Err(_) => {
                    listening = false;
                    app.done = true;
                }
                Ok(n) => app.called(lines[..n].starts_with(b"held"), &qh),
            }
        }
    }
    if let Ok(nothing) = std::fs::File::open("/dev/null") {
        let _ = rustix::stdio::dup2_stdin(nothing);
    }
    if let Some(mut live) = app.live.take() {
        live.pads.keep(false);
    }
    for sheet in [app.over.take(), app.leaving.take(), app.home.take()].into_iter().flatten() {
        sheet.destroy();
    }
    eprintln!("{{\"console\":\"off\"}}");
    retry_later(conn.flush())?;
    // Que el compositor lo vea antes de que se corte la conexión.
    queue.roundtrip(&mut app).map(drop).map_err(|e| e.to_string())
}

impl Dispatch<WlRegistry, ()> for App {
    fn event(app: &mut Self, r: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let g = &mut app.globals;
        match event {
            wl_registry::Event::Global { name, interface, version } => match interface.as_str() {
                "wl_compositor" => g.compositor = Some(r.bind(name, version.min(4), qh, ())),
                "wl_shm" => g.shm = Some(r.bind(name, 1, qh, ())),
                "zwlr_layer_shell_v1" => g.layers = Some(r.bind(name, version.min(4), qh, ())),
                "wl_seat" => g.seat = Some(r.bind(name, version.min(7), qh, ())),
                "wp_cursor_shape_manager_v1" => g.shapes = Some(r.bind(name, 1, qh, ())),
                "zwlr_foreign_toplevel_manager_v1" => g.manager = Some(r.bind(name, version.min(2), qh, ())),
                "wl_output" => {
                    let output = r.bind(name, version.min(4), qh, name);
                    app.screens.push(Screen { output, name: String::new(), at: (0, 0), size: (0, 0) });
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                use wayland_client::Proxy;
                app.screens.retain(|s| s.output.data::<u32>() != Some(&name));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for App {
    fn event(app: &mut Self, output: &WlOutput, event: wl_output::Event, _: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(screen) = app.screens.iter_mut().find(|s| s.output == *output) else { return };
        match event {
            wl_output::Event::Name { name } => screen.name = name,
            wl_output::Event::Geometry { x, y, .. } => screen.at = (x, y),
            wl_output::Event::Mode { width, height, flags: WEnum::Value(f), .. } if f.contains(wl_output::Mode::Current) => screen.size = (width, height),
            _ => {}
        }
    }
}

impl App {
    fn sheets(&mut self) -> impl Iterator<Item = &mut Sheet> {
        [&mut self.over, &mut self.home, &mut self.leaving].into_iter().flatten()
    }

    fn front_gone(&self) -> bool {
        self.front().is_none() && self.console.open().is_empty()
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for App {
    fn event(app: &mut Self, layer: &ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let Some(shown) = app.sheets().find(|s| s.layer == *layer) else { return };
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                layer.ack_configure(serial);
                if (width, height) != shown.size && width > 0 && height > 0 {
                    shown.size = (width, height);
                    shown.pending = false;
                    for b in shown.buffers.drain(..) {
                        b.buffer.destroy();
                    }
                }
                shown.configured = true;
                shown.dirty = true;
            }
            // Desconectaron esa pantalla: la consola sigue en la que quede.
            zwlr_layer_surface_v1::Event::Closed => {
                let home = app.home.as_ref().is_some_and(|s| s.layer == *layer);
                let gone = if home { app.home.take() } else { app.over.take_if(|s| s.layer == *layer) };
                let output = gone.as_ref().and_then(|g| g.output.clone());
                gone.into_iter().for_each(Sheet::destroy);
                app.screens.retain(|s| Some(&s.output) != output.as_ref());
                if home {
                    if let Some(over) = app.over.take() {
                        over.destroy();
                    }
                    app.show_home(qh);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, u64> for App {
    fn event(app: &mut Self, _: &WlCallback, event: wl_callback::Event, generation: &u64, _: &Connection, _: &QueueHandle<Self>) {
        let wl_callback::Event::Done { .. } = event else { return };
        let Some(sheet) = app.sheets().find(|s| s.generation == *generation) else { return };
        sheet.pending = false;
        sheet.shown.get_or_insert_with(Instant::now);
        // Ya se ve en la pantalla nueva: la de antes sobra.
        if app.home.as_ref().is_some_and(|h| h.generation == *generation)
            && let Some(old) = app.leaving.take()
        {
            old.destroy();
        }
    }
}

impl Dispatch<WlBuffer, ()> for App {
    fn event(app: &mut Self, buffer: &WlBuffer, event: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let wl_buffer::Event::Release = event else { return };
        // Con un juego delante basta con el que se ve al salir de él.
        let spare = app.covered && app.rest.is_none();
        for sheet in app.sheets() {
            let Some(at) = sheet.buffers.iter().position(|b| b.buffer == *buffer) else { continue };
            sheet.buffers[at].busy = false;
            if spare && sheet.buffers.len() > 1 {
                sheet.buffers.remove(at).buffer.destroy();
            }
            return;
        }
    }
}

impl Dispatch<WlSeat, ()> for App {
    fn event(app: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = event {
            if c.contains(wl_seat::Capability::Pointer) && app.pointer.is_none() {
                let pointer = seat.get_pointer(qh, ());
                let shape = app.globals.shapes.as_ref().map(|m| m.get_pointer(&pointer, qh, ()));
                app.pointer = Some((pointer, shape));
            }
            if c.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
        }
    }
}

impl Dispatch<WlPointer, ()> for App {
    fn event(app: &mut Self, _: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                app.pointer_serial = serial;
                app.pointer_at = (surface_x as f32, surface_y as f32);
                // No estorba hasta que se mueve.
                app.pointer_shown = true;
                app.show_pointer(false);
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                let at = (surface_x as f32, surface_y as f32);
                if at != app.pointer_at {
                    app.pointer_at = at;
                    app.show_pointer(true);
                }
            }
            wl_pointer::Event::Button { button: 0x110, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => {
                let (x, y) = app.pointer_at;
                let acts = app.console.click(x, y, Instant::now());
                app.run(acts, qh);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for App {
    fn event(app: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => {
                app.held = Some(key);
                app.again = None;
                if let Some(button) = key_button(key) {
                    app.press(button, By::Keys, qh);
                }
            }
            wl_keyboard::Event::Key { key, .. } if app.held == Some(key) => {
                app.held = None;
                app.again = None;
            }
            wl_keyboard::Event::Leave { .. } => {
                app.held = None;
                app.again = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<Manager, ()> for App {
    fn event(app: &mut Self, _: &Manager, event: manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let manager::Event::Toplevel { toplevel } = event {
            app.next += 1;
            app.tops.push(Top { number: app.next, handle: toplevel, app: String::new(), title: String::new(), owner: None, active: false, minimized: false, output: None });
        }
    }
    wayland_client::event_created_child!(App, Manager, [0 => (Handle, ())]);
}

impl Dispatch<Handle, ()> for App {
    fn event(app: &mut Self, handle: &Handle, event: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(index) = app.tops.iter().position(|t| t.handle == *handle) else { return };
        let top = &mut app.tops[index];
        match event {
            handle::Event::Title { title } => top.title = title,
            handle::Event::AppId { app_id } => top.app = app_id,
            handle::Event::State { state } => {
                // 2: la que tiene el teclado.
                let has = |flag: u32| state.chunks_exact(4).any(|b| b == flag.to_ne_bytes());
                let active = has(2);
                top.minimized = has(1);
                if active && !top.active {
                    let number = top.number;
                    app.recent.retain(|n| *n != number);
                    app.recent.insert(0, number);
                }
                top.active = active;
            }
            handle::Event::OutputEnter { output } => top.output = Some(output),
            handle::Event::OutputLeave { output } => drop(top.output.take_if(|o| *o == output)),
            handle::Event::Done => {
                app.claim(index);
                app.sync_open();
            }
            handle::Event::Closed => {
                let top = app.tops.remove(index);
                app.recent.retain(|n| *n != top.number);
                handle.destroy();
                app.sync_open();
            }
            _ => {}
        }
    }
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore ZwlrLayerShellV1);
delegate_noop!(App: ignore WpCursorShapeManagerV1);
delegate_noop!(App: ignore WpCursorShapeDeviceV1);
