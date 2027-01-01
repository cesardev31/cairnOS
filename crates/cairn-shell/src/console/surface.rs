//! La consola en la pantalla: una capa por encima de todo, con el teclado y los mandos para
//! ella sola mientras se ve.
//!
//! La arranca el escritorio al pulsar el botón central y le avisa por la entrada estándar
//! cada vez que se vuelve a pulsar. Mientras se juega sigue ahí sin enseñar nada: así el
//! panel sale al momento y, al cerrar un juego abierto desde ella, vuelve la portada.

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

use super::{Act, By, Console, Open, Played, View};
use crate::controls::{Command, Monitor};
use crate::gamepad::{Button, Gamepads, repeat};
use crate::games::{self, Places};
use crate::i18n::trf;
use crate::text::FontText;
use crate::wayland::{compositor_request, retry_later};

/// Un juego que se cierra puede estar cambiando de ventana: se espera antes de volver.
const GONE: Duration = Duration::from_secs(3);
/// Y el que se abría puede pasar antes por la ventana de su lanzador.
const COMING: Duration = super::OPENING;
/// Cada cuánto se avisa al compositor de que se usa el mando.
const AWAKE: Duration = Duration::from_secs(10);

struct Buffer {
    buffer: WlBuffer,
    map: memmap2::MmapMut,
    busy: bool,
}

/// Lo que hay en la pantalla mientras se ve.
struct Shown {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    size: (u32, u32),
    configured: bool,
    /// El compositor aún no enseñó el último dibujo.
    pending: bool,
    buffers: Vec<Buffer>,
    pads: Gamepads,
    controls: Option<Monitor>,
}

struct Top {
    number: u32,
    handle: Handle,
    app: String,
    title: String,
    active: bool,
    output: Option<WlOutput>,
}

struct Screen {
    output: WlOutput,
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

struct App {
    globals: Globals,
    screens: Vec<Screen>,
    tops: Vec<Top>,
    next: u32,
    /// Ventanas por orden de uso, la última primero.
    recent: Vec<u32>,
    places: Places,
    library: Vec<games::Game>,
    console: Console,
    shown: Option<Shown>,
    /// Distingue los búferes de una pantalla de los de la anterior.
    generation: u64,
    dirty: bool,
    done: bool,
    /// Se entró al juego desde la portada: al cerrarlo, se vuelve a ella.
    from_home: bool,
    /// El juego al que se entró ya tuvo su ventana.
    playing: bool,
    /// Desde cuándo no queda ningún juego abierto, o se está en otra cosa.
    idle: Option<Instant>,
    /// Ventanas que ya estaban cuando se pidió abrir un juego.
    before: u32,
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

impl App {
    fn window_kind(&self, top: &Top) -> games::Window {
        games::window(&self.library, &top.app, &top.title)
    }

    fn sync_open(&mut self) {
        let mut open: Vec<(usize, Open)> = Vec::new();
        for top in &self.tops {
            let game = match self.window_kind(top) {
                games::Window::Known(id) => Some(id),
                games::Window::Unknown => None,
                games::Window::Other => continue,
            };
            let order = self.recent.iter().position(|n| *n == top.number).unwrap_or(usize::MAX);
            open.push((order, Open { window: top.number, game, title: top.title.clone() }));
        }
        open.sort_by_key(|(order, _)| *order);
        // Un juego con varias ventanas es uno: cuenta la última usada.
        let mut list: Vec<Open> = Vec::new();
        for (_, o) in open {
            if o.game.is_none() || !list.iter().any(|l| l.game == o.game) {
                list.push(o);
            }
        }
        self.console.set_open(list);
        self.dirty = true;
    }

    fn reload(&mut self) {
        self.library = games::library(&self.places);
        self.console.set_games(self.library.clone());
        self.sync_open();
    }

    /// El juego que se está usando, si es eso lo que hay delante.
    fn front(&self) -> Option<&Top> {
        self.tops.iter().find(|t| t.active && self.window_kind(t) != games::Window::Other)
    }

    /// Pulsaron el botón central (o Super + G).
    fn called(&mut self, qh: &QueueHandle<Self>) {
        if self.shown.is_some() {
            return self.press(Button::Guide, By::Keys);
        }
        let view = if self.front().is_some() { View::Panel } else { View::Home };
        self.show(view, qh);
    }

    fn show(&mut self, view: View, qh: &QueueHandle<Self>) {
        self.idle = None;
        self.reload();
        let played = compositor_request("game").and_then(|a| Played::parse(&a)).filter(|_| !self.console.open().is_empty());
        self.console.set_played(played);
        self.console.show(view);
        self.dirty = true;
        self.asked = Some(Instant::now());
        eprintln!("{{\"console\":\"{}\"}}", if view == View::Panel { "panel" } else { "home" });
        if self.shown.is_some() {
            return;
        }
        // El panel, donde está el juego; la portada, donde está el puntero.
        let output = match view {
            View::Panel => self.front().and_then(|t| t.output.clone()),
            View::Home if self.screens.len() > 1 => compositor_request("pointer").and_then(|answer| {
                let (x, y) = answer.trim().split_once('\t')?;
                let (x, y) = (x.parse::<f32>().ok()? as i32, y.parse::<f32>().ok()? as i32);
                let inside = |s: &&Screen| x >= s.at.0 && y >= s.at.1 && x < s.at.0 + s.size.0 && y < s.at.1 + s.size.1;
                self.screens.iter().find(inside).map(|s| s.output.clone())
            }),
            View::Home => None,
        };
        let (Some(compositor), Some(layers)) = (&self.globals.compositor, &self.globals.layers) else { return };
        let surface = compositor.create_surface(qh, ());
        let layer = layers.get_layer_surface(&surface, output.as_ref(), Layer::Overlay, crate::CONSOLE_LAYER.into(), qh, ());
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        surface.commit();
        let mut pads = Gamepads::default();
        pads.keep(true);
        let controls = crate::controls::spawn().map_err(|e| eprintln!("cairn-console: {e}")).ok();
        if let Some(c) = &controls {
            c.send(Command::Watch(true));
        }
        self.generation += 1;
        self.shown = Some(Shown { surface, layer, size: (0, 0), configured: false, pending: false, buffers: Vec::new(), pads, controls });
    }

    /// Se quita de en medio y devuelve el mando al juego.
    fn hide(&mut self) {
        let Some(mut shown) = self.shown.take() else { return };
        shown.pads.keep(false);
        shown.layer.destroy();
        shown.surface.destroy();
        for b in shown.buffers {
            b.buffer.destroy();
        }
        self.console.rest();
        self.again = None;
        self.held = None;
        eprintln!("{{\"console\":\"hidden\"}}");
    }

    fn press(&mut self, button: Button, by: By) {
        let view = self.console.view();
        let acts = self.console.press(button, by, Instant::now());
        if self.console.view() != view {
            eprintln!("{{\"console\":\"home\"}}");
        }
        self.run(acts);
    }

    fn run(&mut self, acts: Vec<Act>) {
        self.dirty = true;
        for act in acts {
            self.act(act);
        }
    }

    fn act(&mut self, act: Act) {
        let send = |app: &Self, command| {
            if let Some(c) = app.shown.as_ref().and_then(|s| s.controls.as_ref()) {
                c.send(command);
            }
        };
        match act {
            Act::Launch(id) => self.launch(&id),
            Act::Activate(window) => {
                self.from_home |= self.console.view() == View::Home;
                self.enter(window);
            }
            Act::Close(window) => {
                let Some(top) = self.tops.iter().find(|t| t.number == window) else { return };
                top.handle.close();
                let name = self.console.open().iter().find(|o| o.window == window).map(|o| self.console.name_of(o)).unwrap_or_default();
                self.console.say(trf("Cerrando {}…", &[&name]), Instant::now());
            }
            Act::Hide => match self.console.open().first().map(|o| o.window) {
                Some(window) => self.enter(window),
                None => self.hide(),
            },
            Act::Leave => {
                // Al escritorio, no al juego que había detrás.
                for top in self.tops.iter().filter(|t| t.active && self.window_kind(t) != games::Window::Other) {
                    top.handle.set_minimized();
                }
                self.done = true;
            }
            Act::Volume(v) => send(self, Command::Volume(v)),
            Act::Mute => send(self, Command::ToggleMute),
            Act::Brightness(v) => send(self, Command::Brightness(v)),
            Act::Profile(p) => send(self, Command::Profile(p)),
            Act::Power(p) => send(self, Command::Power(p)),
            Act::Meter(id) => {
                let mut prefs = crate::preferences::load().unwrap_or_default();
                prefs.game_meter = id.into();
                if let Err(e) = crate::preferences::save(&prefs) {
                    eprintln!("cairn-console: {e}");
                }
            }
        }
    }

    /// Delante esa ventana, y la consola fuera. En ese orden: si la capa se fuera antes, el
    /// teclado pasaría un momento por otra.
    fn enter(&mut self, window: u32) {
        if let (Some(top), Some(seat)) = (self.tops.iter().find(|t| t.number == window), &self.globals.seat) {
            top.handle.activate(seat);
        }
        self.hide();
    }

    fn launch(&mut self, id: &str) {
        let Some(game) = self.library.iter().find(|g| g.id == id).cloned() else { return };
        let args: Vec<OsString> = game.exec.iter().map(OsString::from).collect();
        let now = Instant::now();
        match crate::launch::run_args(&game.id, &args) {
            Ok(_) => {
                games::note_played(&self.places, id);
                self.before = self.next;
                self.playing = false;
                self.catalog = crate::apps::catalog();
                self.from_home = true;
                self.console.launched(id, now);
                eprintln!("{{\"console\":\"launch\",\"game\":{id:?}}}");
            }
            Err(e) => {
                eprintln!("cairn-console: {e}");
                self.console.say(trf("No se pudo abrir {}", &[&game.name]), now);
            }
        }
    }

    /// Ya está aquí el juego que se abría: su ventana o una de un programa que nadie conoce.
    fn arrived(&self) -> Option<u32> {
        let id = self.console.opening()?;
        let new = || self.tops.iter().filter(|t| t.number > self.before && !t.app.is_empty());
        let it = new().find(|t| matches!(self.window_kind(t), games::Window::Known(known) if known == id));
        let game = || new().find(|t| self.window_kind(t) != games::Window::Other);
        let stranger = || new().find(|t| !self.catalog.iter().any(|a| a.id == crate::apps::dock_id_for(&t.app, &self.catalog)) && crate::launch::dock_app_id(&t.app).is_none() && t.app != crate::DIALOG_APP_ID);
        it.or_else(game).or_else(stranger).map(|t| t.number)
    }

    fn patience(&self) -> Duration {
        if self.playing { GONE } else { COMING }
    }

    /// Lo que pasa con las ventanas mientras no se ve nada.
    fn watch(&mut self, now: Instant, qh: &QueueHandle<Self>) {
        let gone = self.console.open().is_empty();
        self.playing |= !gone;
        let elsewhere = !gone && self.front().is_none() && self.tops.iter().any(|t| t.active);
        if !gone && !elsewhere {
            self.idle = None;
            return;
        }
        if now.duration_since(*self.idle.get_or_insert(now)) < self.patience() {
            return;
        }
        // Se cerró el juego: la portada, si se venía de ella. Está en otra cosa: nada.
        if gone && self.from_home && self.playing {
            self.from_home = false;
            self.show(View::Home, qh);
        } else {
            self.done = true;
        }
    }

    fn pads(&mut self, now: Instant) {
        let Some(shown) = &mut self.shown else { return };
        let pressed = shown.pads.poll(now);
        if pressed.is_empty() {
            return;
        }
        if self.told.is_none_or(|at| now.duration_since(at) >= AWAKE) {
            self.told = Some(now);
            compositor_request("pad");
        }
        self.show_pointer(false);
        for button in pressed {
            self.press(button, By::Pad);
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

    fn paint(&mut self, text: &mut FontText, qh: &QueueHandle<Self>) -> Result<(), String> {
        let Some(shown) = &mut self.shown else { return Ok(()) };
        if !shown.configured || shown.pending || !self.dirty {
            return Ok(());
        }
        let (w, h) = shown.size;
        if shown.buffers.is_empty() {
            let bytes = (w * h * 4) as usize;
            let shm = self.globals.shm.as_ref().ok_or("falta wl_shm")?;
            for index in 0..2 {
                let fd = rustix::fs::memfd_create("cairn-console", rustix::fs::MemfdFlags::CLOEXEC).map_err(|e| e.to_string())?;
                rustix::fs::ftruncate(&fd, bytes as u64).map_err(|e| e.to_string())?;
                // SAFETY: el memfd es privado y mide `bytes`.
                let map = unsafe { memmap2::MmapOptions::new().len(bytes).map_mut(&fd).map_err(|e| e.to_string())? };
                let pool = shm.create_pool(fd.as_fd(), bytes as i32, qh, ());
                let buffer = pool.create_buffer(0, w as i32, h as i32, w as i32 * 4, wl_shm::Format::Argb8888, qh, (self.generation, index));
                pool.destroy();
                shown.buffers.push(Buffer { buffer, map, busy: false });
            }
        }
        let Some(buffer) = shown.buffers.iter_mut().find(|b| !b.busy) else { return Ok(()) };
        let canvas = self.console.paint(w, h, text);
        canvas.write_argb8888(&mut buffer.map);
        self.console.recycle(canvas);
        buffer.busy = true;
        shown.surface.attach(Some(&buffer.buffer), 0, 0);
        shown.surface.damage_buffer(0, 0, w as i32, h as i32);
        shown.surface.frame(qh, self.generation);
        shown.surface.commit();
        shown.pending = true;
        if let Some(asked) = self.asked.take() {
            eprintln!("{{\"shown_ms\":{}}}", asked.elapsed().as_millis());
        }
        self.dirty = self.console.moving();
        Ok(())
    }

    /// Espera a que pase algo: una ventana, el mando, otra llamada o que toque dibujar.
    fn wait(&self, now: Instant) -> Duration {
        let Some(shown) = &self.shown else {
            return self.idle.map_or(Duration::from_secs(3600), |at| self.patience().saturating_sub(now.duration_since(at)));
        };
        if self.dirty && shown.configured && !shown.pending && shown.buffers.iter().any(|b| !b.busy) {
            return Duration::ZERO;
        }
        let again = self.again.map(|(_, at)| at.saturating_duration_since(now));
        again.into_iter().fold(shown.pads.wait(now).min(Duration::from_secs(1)), Duration::min)
    }
}

/// Abre la consola y la atiende hasta que se sale de ella. Sin argumentos pide al escritorio
/// que la abra, como el botón central.
/// ¿Espera una llamada del escritorio en la entrada? El cierre no cuenta.
fn waiting_call() -> bool {
    let calls = std::io::stdin();
    let mut fds = [PollFd::new(&calls, PollFlags::IN)];
    matches!(rustix::event::poll(&mut fds, Some(&Timespec { tv_sec: 0, tv_nsec: 0 })), Ok(n) if n > 0) && fds[0].revents().contains(PollFlags::IN)
}

pub fn run(args: Vec<OsString>) -> Result<(), String> {
    match args.first().and_then(|a| a.to_str()) {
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
    let mut app = App {
        globals: Globals::default(),
        screens: Vec::new(),
        tops: Vec::new(),
        next: 0,
        recent: Vec::new(),
        console: Console::new(Vec::new(), &prefs),
        library: Vec::new(),
        places,
        shown: None,
        generation: 0,
        dirty: false,
        done: false,
        from_home: false,
        playing: false,
        idle: None,
        before: 0,
        catalog: Vec::new(),
        pointer: None,
        pointer_at: (0., 0.),
        pointer_serial: 0,
        pointer_shown: true,
        held: None,
        again: None,
        told: None,
        asked: None,
    };
    for _ in 0..2 {
        queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    }
    let missing = [(app.globals.layers.is_none(), "wlr-layer-shell"), (app.globals.shm.is_none(), "wl_shm"), (app.globals.manager.is_none(), "la lista de ventanas")];
    if let Some((_, what)) = missing.iter().find(|(missing, _)| *missing) {
        return Err(format!("el compositor no ofrece {what}"));
    }
    app.reload();
    app.called(&qh);
    // La letra tarda en prepararse: mientras, el compositor coloca la capa.
    retry_later(conn.flush())?;
    let mut text = FontText::new()?;
    games::refresh(false);
    let mut calls = std::io::stdin();
    let mut listening = true;
    while !app.done {
        let now = Instant::now();
        app.pads(now);
        if let (Some(button), Some(_)) = (app.held.and_then(key_button), &app.shown) {
            let mut pressed = Vec::new();
            app.again = repeat(app.again, Some(button).filter(|b| matches!(b, Button::Up | Button::Down | Button::Left | Button::Right)), now, &mut pressed);
            for button in pressed {
                app.press(button, By::Keys);
            }
        }
        if let Some(controls) = app.shown.as_ref().and_then(|s| s.controls.as_ref()) {
            let _ = (&controls.wake).read(&mut [0; 64]);
            if let Some(status) = controls.updates.try_iter().last() {
                app.console.set_status(status);
                app.dirty = true;
            }
        }
        if let Some(window) = app.arrived() {
            app.enter(window);
        }
        if app.shown.is_some() {
            app.dirty |= app.console.tick(now) | app.console.poll();
            // Ya no hay juego detrás del panel.
            if app.console.view() == View::Panel && app.console.open().is_empty() {
                app.show(View::Home, &qh);
            }
        } else {
            app.watch(now, &qh);
        }
        if app.done {
            // Llamada justo al irse: se atiende. Después se cierra la entrada, para que
            // al escritorio le falle el aviso siguiente y abra otra.
            if listening && app.shown.is_none() && waiting_call() && matches!(calls.read(&mut [0; 64]), Ok(n) if n > 0) {
                app.done = false;
                app.called(&qh);
                continue;
            }
            break;
        }
        app.paint(&mut text, &qh)?;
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
        if let Some(shown) = &app.shown {
            fds.extend(shown.pads.files().map(|f| PollFd::from_borrowed_fd(f, PollFlags::IN)));
            fds.extend(shown.controls.as_ref().map(|c| PollFd::new(&c.wake, PollFlags::IN)));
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
                // El escritorio se cerró: con un juego abierto, la consola no pinta nada.
                Ok(0) | Err(_) => {
                    listening = false;
                    app.done = true;
                }
                Ok(_) => app.called(&qh),
            }
        }
    }
    if let Ok(nothing) = std::fs::File::open("/dev/null") {
        let _ = rustix::stdio::dup2_stdin(nothing);
    }
    app.hide();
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
                    app.screens.push(Screen { output, at: (0, 0), size: (0, 0) });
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
            wl_output::Event::Geometry { x, y, .. } => screen.at = (x, y),
            wl_output::Event::Mode { width, height, flags: WEnum::Value(f), .. } if f.contains(wl_output::Mode::Current) => screen.size = (width, height),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for App {
    fn event(app: &mut Self, layer: &ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(shown) = app.shown.as_mut().filter(|s| s.layer == *layer) else { return };
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                layer.ack_configure(serial);
                if (width, height) != shown.size && width > 0 && height > 0 {
                    shown.size = (width, height);
                    app.generation += 1;
                    for b in shown.buffers.drain(..) {
                        b.buffer.destroy();
                    }
                }
                shown.configured = true;
                app.dirty = true;
            }
            // Desconectaron esa pantalla.
            zwlr_layer_surface_v1::Event::Closed => app.done = true,
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, u64> for App {
    fn event(app: &mut Self, _: &WlCallback, event: wl_callback::Event, _: &u64, _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_callback::Event::Done { .. }, Some(shown)) = (event, &mut app.shown) {
            shown.pending = false;
        }
    }
}

impl Dispatch<WlBuffer, (u64, usize)> for App {
    fn event(app: &mut Self, buffer: &WlBuffer, event: wl_buffer::Event, _: &(u64, usize), _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_buffer::Event::Release, Some(shown)) = (event, &mut app.shown)
            && let Some(b) = shown.buffers.iter_mut().find(|b| b.buffer == *buffer)
        {
            b.busy = false;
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
    fn event(app: &mut Self, _: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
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
                app.run(acts);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for App {
    fn event(app: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => {
                app.held = Some(key);
                app.again = None;
                if let Some(button) = key_button(key) {
                    app.press(button, By::Keys);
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
            app.tops.push(Top { number: app.next, handle: toplevel, app: String::new(), title: String::new(), active: false, output: None });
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
                let active = state.chunks_exact(4).any(|b| b == 2u32.to_ne_bytes());
                if active && !top.active {
                    let number = top.number;
                    app.recent.retain(|n| *n != number);
                    app.recent.insert(0, number);
                }
                top.active = active;
            }
            handle::Event::OutputEnter { output } => top.output = Some(output),
            handle::Event::OutputLeave { output } => drop(top.output.take_if(|o| *o == output)),
            handle::Event::Done => app.sync_open(),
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
