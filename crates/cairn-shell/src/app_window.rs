//! Ventana xdg-shell de una app propia: búferes, puntero, teclado con
//! repetición y cursor. La app solo implementa [`AppUi`] y se dibuja en CPU.

use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source,
        wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
    },
};
use wayland_protocols::{
    wp::cursor_shape::v1::client::{
        wp_cursor_shape_device_v1::{self, Shape, WpCursorShapeDeviceV1},
        wp_cursor_shape_manager_v1::{self, WpCursorShapeManagerV1},
    },
    xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};
use xkbcommon::xkb;

use crate::desktop_render::TextPainter;
use crate::paint::Canvas;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    Default,
    Pointer,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Escape,
    Enter,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// Letra con Ctrl.
    Ctrl(char),
    CtrlTab,
    AltLeft,
    AltRight,
    AltUp,
    /// F1 a F12.
    F(u8),
    Text(String),
}

pub trait AppUi {
    fn title(&self) -> String;
    fn app_id(&self) -> &str;
    fn size(&self) -> (u32, u32);
    fn min_size(&self) -> (u32, u32);
    fn paint(&mut self, w: u32, h: u32, text: &mut dyn TextPainter) -> Canvas;
    /// Mueve el puntero y devuelve el cursor que corresponde.
    fn pointer(&mut self, x: f32, y: f32) -> Cursor;
    /// `double`: segundo clic seguido; `ctrl`: con Ctrl pulsado.
    fn press(&mut self, x: f32, y: f32, double: bool, ctrl: bool);
    fn release(&mut self) {}
    fn scroll(&mut self, dy: f32);
    fn key(&mut self, key: Key);
    /// Cada ~100 ms: trabajo de fondo.
    fn tick(&mut self) {}
    fn animating(&self) -> bool { false }
    /// ¿Hay algo nuevo que dibujar? Se consulta una vez y se limpia.
    fn take_dirty(&mut self) -> bool;
    fn finished(&self) -> bool;
    /// El usuario cerró la ventana.
    fn close(&mut self);
    /// Texto pegado con Ctrl+V (puede traer saltos de línea).
    fn paste(&mut self, text: String) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if !text.is_empty() {
            self.key(Key::Text(text));
        }
    }
    /// Mayúsculas pulsada o suelta: para seleccionar con las flechas.
    fn shift(&mut self, _held: bool) {}
    /// Clic derecho: menú contextual.
    fn context(&mut self, _x: f32, _y: f32) {}
    /// Archivos copiados o cortados (`true`) en cualquier app.
    fn paste_files(&mut self, _files: Vec<std::path::PathBuf>, _cut: bool) {}
    /// Imagen copiada, en PNG.
    fn paste_image(&mut self, _png: Vec<u8>) {}
    /// ¿Entiende archivos e imágenes al pegar?
    fn wants_files(&self) -> bool {
        false
    }
    /// Archivos que la app acaba de copiar o cortar: se consulta y se limpia.
    fn take_copied_files(&mut self) -> Option<(Vec<std::path::PathBuf>, bool)> {
        None
    }
    /// El puntero se mueve con el botón pulsado. Devolver archivos los arrastra.
    fn drag(&mut self, _x: f32, _y: f32) -> Option<Vec<std::path::PathBuf>> {
        None
    }
    /// Archivos sobre la ventana: ¿se pueden soltar aquí?
    fn drag_over(&mut self, _x: f32, _y: f32, _ctrl: bool) -> bool {
        false
    }
    fn drag_leave(&mut self) {}
    fn drop_files(&mut self, _x: f32, _y: f32, _files: Vec<std::path::PathBuf>, _ctrl: bool) {}
    /// Clic con la rueda, y botones laterales de atrás y adelante.
    fn middle(&mut self, _x: f32, _y: f32) {}
    fn navigate(&mut self, _forward: bool) {}
    /// La app pidió pegar (desde un menú): se consulta tras cada clic y se limpia.
    fn take_paste_request(&mut self) -> bool {
        false
    }
}

/// Tipos de texto que se aceptan al pegar, por preferencia.
const TEXT_TYPES: [&str; 4] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT"];

struct Buffer {
    buffer: wl_buffer::WlBuffer,
    map: memmap2::MmapMut,
    busy: bool,
}

struct Window<U: AppUi + 'static> {
    ui: U,
    text: Box<dyn TextPainter>,
    surface: Option<wl_surface::WlSurface>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    width: u32,
    height: u32,
    configured: bool,
    dirty: bool,
    pending: bool,
    generation: u64,
    buffers: Vec<Buffer>,
    pointer: (f64, f64),
    last_click: Option<(Instant, f64, f64)>,
    shapes: Option<WpCursorShapeManagerV1>,
    cursor: Option<WpCursorShapeDeviceV1>,
    enter_serial: u32,
    keyboard: Option<xkb::State>,
    /// Pulsaciones por segundo y espera antes de repetir.
    repeat: (u32, Duration),
    held: Option<(u32, Instant)>,
    /// Tecla por la que se pregunta al compositor antes de repetirla.
    asking: Option<u32>,
    /// Teclas muertas (´ + e = é) según la tabla de composición del idioma.
    compose: Option<xkb::compose::State>,
    shift: bool,
    conn: Connection,
    seat: Option<wl_seat::WlSeat>,
    data_manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    data_device: Option<wl_data_device::WlDataDevice>,
    /// Tipos de la oferta que se está anunciando y la selección actual.
    offering: Vec<String>,
    selection: Option<(wl_data_offer::WlDataOffer, Vec<String>)>,
    /// Último pulsado, que autoriza a copiar o arrastrar.
    serial: u32,
    pressed: bool,
    /// Lo que esta ventana tiene en el portapapeles y lo que arrastra.
    copied: Option<(wl_data_source::WlDataSource, Files)>,
    dragged: Option<(wl_data_source::WlDataSource, Files)>,
    /// Lo que pasa por encima y si trae archivos.
    over: Option<(wl_data_offer::WlDataOffer, bool)>,
    /// El otro lado aceptó una acción: sin ella no se puede dar por terminado.
    over_agreed: bool,
    over_serial: u32,
    title: String,
}

type Files = (Vec<std::path::PathBuf>, bool);

const URI_LIST: &str = "text/uri-list";
/// Como lo escriben los demás exploradores: «copy» o «cut» y las URI.
const FILES_TYPE: &str = "x-special/gnome-copied-files";

fn uris(files: &Files, mime: &str) -> Vec<u8> {
    let list = files.0.iter().map(|f| crate::launch::uri(f));
    match mime {
        URI_LIST => list.map(|u| u + "\r\n").collect::<String>(),
        FILES_TYPE => std::iter::once(String::from(if files.1 { "cut" } else { "copy" })).chain(list).collect::<Vec<_>>().join("\n"),
        _ => files.0.iter().map(|f| f.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n"),
    }
    .into_bytes()
}

fn parse_uris(data: &[u8]) -> Files {
    let text = String::from_utf8_lossy(data);
    (text.lines().filter_map(|l| crate::thumbnails::uri_path(l.trim())).collect(), text.lines().next() == Some("cut"))
}

impl<U: AppUi + 'static> Window<U> {
    fn paint(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
        if !self.configured || !self.dirty || self.pending {
            return Ok(());
        }
        if self.buffers.is_empty() {
            let bytes = (self.width * self.height * 4) as usize;
            let shm = self.shm.as_ref().ok_or("Falta wl_shm")?;
            for index in 0..2 {
                let fd = rustix::fs::memfd_create("cairn-app", rustix::fs::MemfdFlags::CLOEXEC)
                    .map_err(|e| e.to_string())?;
                rustix::fs::ftruncate(&fd, bytes as u64).map_err(|e| e.to_string())?;
                // SAFETY: el memfd es privado y mide `bytes`.
                let map = unsafe {
                    memmap2::MmapOptions::new().len(bytes).map_mut(&fd).map_err(|e| e.to_string())?
                };
                let pool = shm.create_pool(fd.as_fd(), bytes as i32, qh, ());
                let buffer = pool.create_buffer(
                    0,
                    self.width as i32,
                    self.height as i32,
                    self.width as i32 * 4,
                    wl_shm::Format::Argb8888,
                    qh,
                    (self.generation, index),
                );
                pool.destroy();
                self.buffers.push(Buffer { buffer, map, busy: false });
            }
        }
        let Some(index) = self.buffers.iter().position(|b| !b.busy) else {
            return Ok(());
        };
        let canvas = self.ui.paint(self.width, self.height, self.text.as_mut());
        canvas.write_argb8888(&mut self.buffers[index].map);
        self.buffers[index].busy = true;
        let surface = self.surface.as_ref().ok_or("Falta la superficie")?;
        surface.attach(Some(&self.buffers[index].buffer), 0, 0);
        surface.damage_buffer(0, 0, self.width as i32, self.height as i32);
        surface.frame(qh, ());
        surface.commit();
        self.pending = true;
        self.dirty = false;
        Ok(())
    }

    fn moved(&mut self) {
        let shape = match self.ui.pointer(self.pointer.0 as f32, self.pointer.1 as f32) {
            Cursor::Default => Shape::Default,
            Cursor::Pointer => Shape::Pointer,
            Cursor::Text => Shape::Text,
        };
        if let Some(cursor) = &self.cursor {
            cursor.set_shape(self.enter_serial, shape);
        }
    }

    fn ctrl(&self) -> bool {
        self.keyboard
            .as_ref()
            .is_some_and(|s| s.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE))
    }

    /// Lee el portapapeles: lo pide al compositor y espera hasta un segundo.
    fn paste(&mut self) {
        // Lo propio no pasa por el compositor: esta misma ventana tendría que contestar.
        if let Some((_, files)) = self.copied.clone()
            && self.ui.wants_files()
        {
            self.ui.paste_files(files.0, files.1);
            // Lo cortado se pega una vez.
            if files.1
                && let Some((source, _)) = self.copied.take()
            {
                source.destroy();
            }
            return;
        }
        let Some((offer, types)) = self.selection.clone() else { return };
        let has = |t: &&str| types.iter().any(|o| o == t);
        if self.ui.wants_files() {
            if let Some(mime) = [FILES_TYPE, URI_LIST].into_iter().find(|t| has(&t)) {
                let (files, cut) = parse_uris(&self.receive(&offer, mime, 4 << 20));
                if !files.is_empty() {
                    self.ui.paste_files(files, cut);
                }
                return;
            }
            if has(&"image/png") {
                let png = self.receive(&offer, "image/png", 64 << 20);
                if !png.is_empty() {
                    self.ui.paste_image(png);
                }
                return;
            }
        }
        let Some(mime) = TEXT_TYPES.into_iter().find(|t| has(&t)) else { return };
        let data = self.receive(&offer, mime, 4 << 20);
        let text = String::from_utf8_lossy(&data).replace("\r\n", "\n");
        if !text.is_empty() {
            self.ui.paste(text);
        }
    }

    /// Contenido de una oferta en el tipo `mime`, con un segundo de plazo.
    fn receive(&self, offer: &wl_data_offer::WlDataOffer, mime: &str, limit: usize) -> Vec<u8> {
        let mut data = Vec::new();
        let Ok((mut reader, writer)) = std::io::pipe() else { return data };
        offer.receive(mime.into(), writer.as_fd());
        drop(writer);
        if self.conn.flush().is_err() {
            return data;
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut chunk = [0u8; 65536];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let mut fds = [rustix::event::PollFd::new(&reader, rustix::event::PollFlags::IN)];
            let timeout = rustix::event::Timespec { tv_sec: 0, tv_nsec: i64::from(left.subsec_nanos()) };
            if !matches!(rustix::event::poll(&mut fds, Some(&timeout)), Ok(n) if n > 0) {
                break;
            }
            match std::io::Read::read(&mut reader, &mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => data.extend_from_slice(&chunk[..n]),
            }
            if data.len() > limit {
                break;
            }
        }
        data
    }

    fn source(&self, qh: &QueueHandle<Self>, drag: bool) -> Option<wl_data_source::WlDataSource> {
        let source = self.data_manager.as_ref()?.create_data_source(qh, ());
        for mime in [FILES_TYPE, URI_LIST, "text/plain;charset=utf-8"] {
            source.offer(mime.into());
        }
        if drag && source.version() >= 3 {
            source.set_actions(wl_data_device_manager::DndAction::Copy | wl_data_device_manager::DndAction::Move);
        }
        Some(source)
    }

    /// Pone en el portapapeles los archivos que la app acaba de copiar.
    fn publish(&mut self, qh: &QueueHandle<Self>) {
        let Some(files) = self.ui.take_copied_files() else { return };
        let (Some(source), Some(device)) = (self.source(qh, false), &self.data_device) else { return };
        device.set_selection(Some(&source), self.serial);
        self.copied = Some((source, files));
    }

    fn send_key(&mut self, key: u32) {
        let Some(state) = &self.keyboard else { return };
        let code = xkb::Keycode::new(key + 8);
        let sym = state.key_get_one_sym(code);
        let ctrl = self.ctrl();
        let alt = state.mod_name_is_active(xkb::MOD_NAME_ALT, xkb::STATE_MODS_EFFECTIVE);
        if (ctrl && sym.key_char().is_some_and(|c| c.eq_ignore_ascii_case(&'v'))) || (self.shift && sym == xkb::Keysym::Insert) {
            self.paste();
            return;
        }
        // Teclas muertas: se acumulan hasta formar un carácter.
        let mut composed = None;
        if let Some(compose) = &mut self.compose
            && !ctrl
            && compose.feed(sym) == xkb::compose::FeedResult::Accepted
        {
            match compose.status() {
                xkb::compose::Status::Composing => return,
                xkb::compose::Status::Composed => {
                    composed = compose.utf8();
                    compose.reset();
                }
                xkb::compose::Status::Cancelled => {
                    compose.reset();
                    return;
                }
                xkb::compose::Status::Nothing => {}
            }
        }
        if let Some(text) = composed.filter(|t| !t.is_empty()) {
            self.ui.key(Key::Text(text));
            return;
        }
        let key = match sym {
            xkb::Keysym::Escape => Key::Escape,
            xkb::Keysym::Return | xkb::Keysym::KP_Enter => Key::Enter,
            xkb::Keysym::Tab if ctrl => Key::CtrlTab,
            xkb::Keysym::Tab => Key::Tab,
            xkb::Keysym::BackSpace => Key::Backspace,
            xkb::Keysym::Delete => Key::Delete,
            xkb::Keysym::Up if alt => Key::AltUp,
            xkb::Keysym::Left if alt => Key::AltLeft,
            xkb::Keysym::Right if alt => Key::AltRight,
            xkb::Keysym::Up => Key::Up,
            xkb::Keysym::Down => Key::Down,
            xkb::Keysym::Left => Key::Left,
            xkb::Keysym::Right => Key::Right,
            xkb::Keysym::Home => Key::Home,
            xkb::Keysym::End => Key::End,
            xkb::Keysym::Page_Up => Key::PageUp,
            xkb::Keysym::Page_Down => Key::PageDown,
            sym if (xkb::Keysym::F1..=xkb::Keysym::F12).contains(&sym) => Key::F((sym.raw() - xkb::Keysym::F1.raw() + 1) as u8),
            sym if ctrl => match sym.key_char() {
                Some(c) => Key::Ctrl(c.to_ascii_lowercase()),
                None => return,
            },
            _ => {
                let text: String =
                    state.key_get_utf8(code).chars().filter(|c| !c.is_control()).collect();
                if text.is_empty() {
                    return;
                }
                Key::Text(text)
            }
        };
        self.ui.key(key);
    }

    /// Al cumplirse el plazo no se repite aún: primero responde el compositor. Si va
    /// con retraso, antes llega que la tecla ya se soltó y no salen letras de más.
    fn repeat_key(&mut self, conn: &Connection, qh: &QueueHandle<Self>) {
        if let Some((key, at)) = self.held
            && self.repeat.0 > 0
            && self.asking.is_none()
            && Instant::now() >= at
        {
            self.asking = Some(key);
            conn.display().sync(qh, Repeat { last: false });
        }
    }

    fn repeated(&mut self) {
        let asked = self.asking.take();
        if let Some((key, _)) = self.held.filter(|(key, _)| Some(*key) == asked) {
            self.held = Some((key, Instant::now() + Duration::from_millis(1000 / u64::from(self.repeat.0.max(1)))));
            self.send_key(key);
        }
    }
}

/// Pregunta al compositor que precede a cada repetición. Son dos: puede contestar a la
/// primera antes de leer el teclado, pero no a la segunda.
struct Repeat {
    last: bool,
}

/// Abre la ventana y la atiende hasta que la app termine; devuelve su estado final.
pub fn run<U: AppUi + 'static>(ui: U) -> Result<U, String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let (width, height) = ui.size();
    let (title, app_id, min) = (ui.title(), ui.app_id().to_string(), ui.min_size());
    let mut app = Window {
        ui,
        text: Box::new(crate::text::FontText::new()?),
        surface: None,
        compositor: None,
        shm: None,
        wm: None,
        width,
        height,
        configured: false,
        dirty: true,
        pending: false,
        generation: 0,
        buffers: Vec::new(),
        pointer: (0., 0.),
        last_click: None,
        shapes: None,
        cursor: None,
        enter_serial: 0,
        keyboard: None,
        repeat: (25, Duration::from_millis(500)),
        held: None,
        asking: None,
        compose: None,
        shift: false,
        conn: conn.clone(),
        seat: None,
        data_manager: None,
        data_device: None,
        offering: Vec::new(),
        selection: None,
        serial: 0,
        pressed: false,
        copied: None,
        dragged: None,
        over: None,
        over_agreed: false,
        over_serial: 0,
        title: title.clone(),
    };
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    if let (Some(manager), Some(seat)) = (&app.data_manager, &app.seat) {
        app.data_device = Some(manager.get_data_device(seat, &qh, ()));
    }
    let surface = app.compositor.as_ref().ok_or("Falta wl_compositor")?.create_surface(&qh, ());
    let xdg = app.wm.as_ref().ok_or("Falta xdg-shell")?.get_xdg_surface(&surface, &qh, ());
    let top = xdg.get_toplevel(&qh, ());
    top.set_title(title);
    top.set_app_id(app_id);
    top.set_min_size(min.0 as i32, min.1 as i32);
    app.surface = Some(surface.clone());
    surface.commit();
    while !app.ui.finished() {
        app.ui.tick();
        app.publish(&qh);
        app.dirty |= app.ui.take_dirty();
        let title = app.ui.title();
        if title != app.title {
            top.set_title(title.clone());
            app.title = title;
        }
        app.paint(&qh)?;
        crate::wayland::retry_later(queue.flush())?;
        if let Some(guard) = queue.prepare_read() {
            let wait = app.held.filter(|_| app.repeat.0 > 0 && app.asking.is_none()).map_or(Duration::from_millis(100), |(_, at)| {
                at.saturating_duration_since(Instant::now()).min(Duration::from_millis(100))
            });
            let wait = if app.ui.animating() { wait.min(Duration::from_millis(32)) } else { wait };
            let fd = guard.connection_fd();
            let mut fds = [rustix::event::PollFd::new(&fd, rustix::event::PollFlags::IN)];
            let timeout = rustix::event::Timespec { tv_sec: 0, tv_nsec: i64::from(wait.subsec_nanos()) };
            if rustix::event::poll(&mut fds, Some(&timeout)).map_err(|e| e.to_string())? > 0 {
                crate::wayland::retry_later(guard.read())?;
            }
        }
        // Primero lo recibido: si la tecla ya se soltó mientras se pintaba, no se repite.
        if queue.dispatch_pending(&mut app).map_err(|e| e.to_string())? == 0 {
            app.repeat_key(&conn, &qh);
        }
    }
    top.destroy();
    xdg.destroy();
    surface.destroy();
    conn.flush().map_err(|e| e.to_string())?;
    Ok(app.ui)
}

impl<U: AppUi + 'static> Dispatch<wl_registry::WlRegistry, ()> for Window<U> {
    fn event(app: &mut Self, r: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => app.compositor = Some(r.bind(name, version.min(4), qh, ())),
                "wl_shm" => app.shm = Some(r.bind(name, 1, qh, ())),
                "xdg_wm_base" => app.wm = Some(r.bind(name, version.min(2), qh, ())),
                "wp_cursor_shape_manager_v1" => app.shapes = Some(r.bind(name, 1, qh, ())),
                "wl_seat" => app.seat = Some(r.bind(name, version.min(7), qh, ())),
                "wl_data_device_manager" => app.data_manager = Some(r.bind(name, version.min(3), qh, ())),
                _ => {}
            }
        }
    }
}
impl<U: AppUi + 'static> Dispatch<xdg_wm_base::XdgWmBase, ()> for Window<U> {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}
impl<U: AppUi + 'static> Dispatch<xdg_surface::XdgSurface, ()> for Window<U> {
    fn event(a: &mut Self, s: &xdg_surface::XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = e {
            s.ack_configure(serial);
            a.configured = true;
            a.dirty = true;
        }
    }
}
impl<U: AppUi + 'static> Dispatch<xdg_toplevel::XdgToplevel, ()> for Window<U> {
    fn event(a: &mut Self, _: &xdg_toplevel::XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            xdg_toplevel::Event::Close => a.ui.close(),
            xdg_toplevel::Event::Configure { width, height, .. } => {
                let w = if width > 0 { width as u32 } else { a.width };
                let h = if height > 0 { height as u32 } else { a.height };
                if (w, h) != (a.width, a.height) {
                    (a.width, a.height) = (w, h);
                    a.generation += 1;
                    for b in a.buffers.drain(..) {
                        b.buffer.destroy();
                    }
                    a.dirty = true;
                }
            }
            _ => {}
        }
    }
}
impl<U: AppUi + 'static> Dispatch<wl_callback::WlCallback, ()> for Window<U> {
    fn event(a: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        a.pending = false;
    }
}
impl<U: AppUi + 'static> Dispatch<wl_buffer::WlBuffer, (u64, usize)> for Window<U> {
    fn event(a: &mut Self, _: &wl_buffer::WlBuffer, e: wl_buffer::Event, d: &(u64, usize), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = e
            && d.0 == a.generation
            && let Some(b) = a.buffers.get_mut(d.1)
        {
            b.busy = false;
        }
    }
}
impl<U: AppUi + 'static> Dispatch<wl_seat::WlSeat, ()> for Window<U> {
    fn event(a: &mut Self, s: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e {
            if c.contains(wl_seat::Capability::Pointer) {
                let p = s.get_pointer(qh, ());
                if let Some(m) = &a.shapes {
                    a.cursor = Some(m.get_pointer(&p, qh, ()));
                }
            }
            if c.contains(wl_seat::Capability::Keyboard) {
                s.get_keyboard(qh, ());
            }
        }
    }
}
impl<U: AppUi + 'static> Dispatch<wl_pointer::WlPointer, ()> for Window<U> {
    fn event(a: &mut Self, _: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                a.enter_serial = serial;
                a.pointer = (surface_x, surface_y);
                a.moved();
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                a.pointer = (surface_x, surface_y);
                if a.pressed
                    && let Some(files) = a.ui.drag(surface_x as f32, surface_y as f32)
                    && let (Some(source), Some(device), Some(surface)) = (a.source(qh, true), &a.data_device, &a.surface)
                {
                    // Desde aquí el puntero es del arrastre, también sobre esta ventana.
                    device.start_drag(Some(&source), surface, None, a.serial);
                    a.dragged = Some((source, (files, false)));
                    a.pressed = false;
                    return;
                }
                a.moved();
            }
            wl_pointer::Event::Button { button: 0x110, state: WEnum::Value(state), serial, .. } => {
                a.pressed = state == wl_pointer::ButtonState::Pressed;
                if state == wl_pointer::ButtonState::Released {
                    a.ui.release();
                    return;
                }
                a.serial = serial;
                let (x, y) = a.pointer;
                let double = a.last_click.is_some_and(|(at, lx, ly)| {
                    at.elapsed() < Duration::from_millis(400) && (lx - x).hypot(ly - y) < 6.
                });
                a.last_click = (!double).then(|| (Instant::now(), x, y));
                let ctrl = a.ctrl();
                a.ui.press(x as f32, y as f32, double, ctrl);
                if a.ui.take_paste_request() {
                    a.paste();
                }
                // Lo que hay bajo el puntero pudo cambiar.
                a.dirty = true;
            }
            wl_pointer::Event::Button { button: 0x112, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => {
                a.ui.middle(a.pointer.0 as f32, a.pointer.1 as f32);
                a.dirty = true;
            }
            wl_pointer::Event::Button { button: button @ (0x113 | 0x114), state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => {
                a.ui.navigate(button == 0x114);
                a.dirty = true;
            }
            wl_pointer::Event::Button { button: 0x111, state: WEnum::Value(wl_pointer::ButtonState::Pressed), serial, .. } => {
                a.serial = serial;
                a.ui.context(a.pointer.0 as f32, a.pointer.1 as f32);
                a.dirty = true;
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(wl_pointer::Axis::VerticalScroll), value, .. } => {
                a.ui.scroll(value as f32 * 3.);
            }
            _ => {}
        }
    }
}
impl<U: AppUi + 'static> Dispatch<wl_keyboard::WlKeyboard, ()> for Window<U> {
    fn event(a: &mut Self, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } => {
                let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                // SAFETY: el descriptor y el tamaño vienen del compositor.
                if let Ok(Some(map)) = unsafe {
                    xkb::Keymap::new_from_fd(&context, fd, size as usize, xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS)
                } {
                    a.keyboard = Some(xkb::State::new(&map));
                    // La tabla de composición sale del idioma; sin ella, las teclas muertas no hacen nada.
                    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
                        .iter()
                        .find_map(|v| std::env::var_os(v).filter(|l| !l.is_empty()))
                        .unwrap_or_else(|| "C".into());
                    a.compose = xkb::compose::Table::new_from_locale(&context, &locale, xkb::compose::COMPILE_NO_FLAGS)
                        .ok()
                        .map(|t| xkb::compose::State::new(&t, xkb::compose::STATE_NO_FLAGS));
                }
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                if let Some(s) = &mut a.keyboard {
                    s.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                    let shift = s.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE);
                    if shift != a.shift {
                        a.shift = shift;
                        a.ui.shift(shift);
                    }
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                a.repeat = (rate.clamp(0, 100) as u32, Duration::from_millis(delay.max(0) as u64));
            }
            wl_keyboard::Event::Leave { .. } => a.held = None,
            wl_keyboard::Event::Key { key, state: WEnum::Value(state), serial, .. } => {
                if state == wl_keyboard::KeyState::Pressed {
                    a.serial = serial;
                    a.held = Some((key, Instant::now() + a.repeat.1));
                    a.send_key(key);
                } else if a.held.is_some_and(|(k, _)| k == key) {
                    a.held = None;
                }
            }
            _ => {}
        }
    }
}
impl<U: AppUi + 'static> Dispatch<wayland_client::protocol::wl_callback::WlCallback, Repeat> for Window<U> {
    fn event(a: &mut Self, _: &wayland_client::protocol::wl_callback::WlCallback, _: wayland_client::protocol::wl_callback::Event, ask: &Repeat, conn: &Connection, qh: &QueueHandle<Self>) {
        if ask.last {
            a.repeated();
        } else {
            conn.display().sync(qh, Repeat { last: true });
        }
    }
}
impl<U: AppUi + 'static> Dispatch<wl_data_device::WlDataDevice, ()> for Window<U> {
    fn event(a: &mut Self, _: &wl_data_device::WlDataDevice, e: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_data_device::Event::DataOffer { .. } => a.offering.clear(),
            wl_data_device::Event::Selection { id } => {
                if let Some((old, _)) = a.selection.take() {
                    old.destroy();
                }
                a.selection = id.map(|id| (id, a.offering.clone()));
            }
            wl_data_device::Event::Enter { serial, x, y, id, .. } => {
                a.over_serial = serial;
                a.over = id.map(|id| {
                    let files = a.offering.iter().any(|o| o == URI_LIST);
                    (id, files)
                });
                a.hover_files(x, y);
            }
            wl_data_device::Event::Motion { x, y, .. } => a.hover_files(x, y),
            wl_data_device::Event::Leave => {
                if let Some((offer, _)) = a.over.take() {
                    offer.destroy();
                }
                a.ui.drag_leave();
                a.dirty = true;
            }
            wl_data_device::Event::Drop => {
                let Some((offer, files)) = a.over.take() else { return };
                let (x, y) = (a.pointer.0 as f32, a.pointer.1 as f32);
                let ctrl = a.ctrl();
                let list = match &a.dragged {
                    Some((_, (own, _))) => own.clone(),
                    None if files => parse_uris(&a.receive(&offer, URI_LIST, 4 << 20)).0,
                    None => Vec::new(),
                };
                let fits = a.ui.drag_over(x, y, ctrl) && !list.is_empty();
                if fits && a.over_agreed && offer.version() >= 3 {
                    offer.finish();
                }
                offer.destroy();
                a.ui.drag_leave();
                if fits {
                    a.ui.drop_files(x, y, list, ctrl);
                }
                a.dirty = true;
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(Window<U>, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}
impl<U: AppUi + 'static> Window<U> {
    fn hover_files(&mut self, x: f64, y: f64) {
        self.pointer = (x, y);
        let Some((offer, files)) = self.over.clone() else { return };
        let ctrl = self.ctrl();
        let fits = files && self.ui.drag_over(x as f32, y as f32, ctrl);
        offer.accept(self.over_serial, fits.then(|| URI_LIST.into()));
        if offer.version() >= 3 {
            use wl_data_device_manager::DndAction as A;
            // Quien recibe hace el trabajo: el origen nunca tiene que borrar nada.
            offer.set_actions(if fits { A::Copy } else { A::None }, if fits { A::Copy } else { A::None });
        }
        self.dirty = true;
    }
}
impl<U: AppUi + 'static> Dispatch<wl_data_source::WlDataSource, ()> for Window<U> {
    fn event(a: &mut Self, s: &wl_data_source::WlDataSource, e: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let own = |slot: &Option<(wl_data_source::WlDataSource, Files)>| slot.as_ref().filter(|(o, _)| o == s).map(|(_, f)| f.clone());
        match e {
            wl_data_source::Event::Send { mime_type, fd } => {
                if let Some(files) = own(&a.copied).or_else(|| own(&a.dragged)) {
                    // En otro hilo: quien lee puede tardar y la ventana no espera.
                    let data = uris(&files, &mime_type);
                    std::thread::spawn(move || {
                        let _ = std::io::Write::write_all(&mut std::fs::File::from(fd), &data);
                    });
                }
            }
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                for slot in [&mut a.copied, &mut a.dragged] {
                    if slot.as_ref().is_some_and(|(o, _)| o == s) {
                        *slot = None;
                    }
                }
                s.destroy();
                a.ui.release();
                a.dirty = true;
            }
            _ => {}
        }
    }
}
impl<U: AppUi + 'static> Dispatch<wl_data_offer::WlDataOffer, ()> for Window<U> {
    fn event(a: &mut Self, _: &wl_data_offer::WlDataOffer, e: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Action { dnd_action } = &e {
            a.over_agreed = dnd_action.into_result().is_ok_and(|x| !x.is_empty());
        }
        if let wl_data_offer::Event::Offer { mime_type } = e {
            a.offering.push(mime_type);
        }
    }
}
delegate_noop!(@<U: AppUi + 'static> Window<U>: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(@<U: AppUi + 'static> Window<U>: ignore wl_compositor::WlCompositor);
delegate_noop!(@<U: AppUi + 'static> Window<U>: ignore wl_shm::WlShm);
delegate_noop!(@<U: AppUi + 'static> Window<U>: ignore wl_shm_pool::WlShmPool);
delegate_noop!(@<U: AppUi + 'static> Window<U>: ignore wl_surface::WlSurface);
delegate_noop!(@<U: AppUi + 'static> Window<U>: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(@<U: AppUi + 'static> Window<U>: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archivos_en_el_portapapeles() {
        let files: Files = (vec!["/home/ana/año 1.txt".into(), "/b".into()], true);
        assert_eq!(uris(&files, FILES_TYPE), b"cut\nfile:///home/ana/a%C3%B1o%201.txt\nfile:///b");
        assert_eq!(parse_uris(&uris(&files, FILES_TYPE)), files);
        assert_eq!(parse_uris(&uris(&files, URI_LIST)), (files.0.clone(), false));
        assert_eq!(parse_uris(b"# comentario\r\nhttps://cairnos.org\r\n").0.len(), 0);
    }
}
