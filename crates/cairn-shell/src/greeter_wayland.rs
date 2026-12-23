//! Ventana a pantalla completa de la pantalla de inicio.
//!
//! Corre con la cuenta sin privilegios `cairn-greeter`. Las credenciales viajan
//! por el descriptor heredado `CAIRN_GREETER_FD` (un socket Unix) hasta
//! `cairn-login`, que es quien las verifica. Protocolo, una línea por mensaje:
//! - `portrait\t<usuario>` → longitud u32 en big endian y PNG, cero si falta.
//! - `auth\t<usuario>\t<contraseña en hexadecimal>` → `ok` o `fail`
//! - `poweroff` → sin respuesta; `cairn-login` termina y el equipo se apaga.
//! - `ready` (sin respuesta) cuando se muestra el primer cuadro.
use crate::{
    desktop_render::TextPainter,
    greeter::{Greeter, Request},
    paint::Canvas,
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::fd::{AsFd, FromRawFd},
    os::unix::net::UnixStream,
    sync::mpsc,
    time::Instant,
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat,
        wl_shm, wl_shm_pool, wl_surface,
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

struct Buffer {
    buffer: wl_buffer::WlBuffer,
    map: memmap2::MmapMut,
    busy: bool,
}

struct App {
    ui: Greeter,
    started: Instant,
    text: Box<dyn TextPainter>,
    canvas: Canvas,
    surface: Option<wl_surface::WlSurface>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    width: u32,
    height: u32,
    configured: bool,
    pending: bool,
    generation: u64,
    buffers: Vec<Buffer>,
    shown: Option<usize>,
    pointer: (f64, f64),
    shapes: Option<WpCursorShapeManagerV1>,
    cursor: Option<WpCursorShapeDeviceV1>,
    enter_serial: u32,
    keyboard: Option<xkb::State>,
    link: Option<UnixStream>,
    verdicts: mpsc::Sender<bool>,
    last_frame: f32,
    first: bool,
    /// Algo cambió por la entrada (tecla, ratón): dibujar ya, sin esperar al
    /// cuadro de cada medio segundo. Borrar no anima y se veía con retraso.
    dirty: bool,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl App {
    fn now(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }

    fn request(&mut self, request: Option<Request>) {
        let Some(request) = request else { return };
        let Some(link) = self.link.as_ref().and_then(|l| l.try_clone().ok()) else {
            // Sin proceso privilegiado (vista de prueba): rechazar siempre.
            let _ = self.verdicts.send(false);
            return;
        };
        let tx = self.verdicts.clone();
        std::thread::spawn(move || {
            let mut link = link;
            match request {
                Request::Authenticate { user, mut password } => {
                    let mut line = format!("auth\t{user}\t{}\n", hex(password.as_bytes()));
                    unsafe { password.as_bytes_mut().fill(0) };
                    let sent = link.write_all(line.as_bytes()).is_ok();
                    unsafe { line.as_bytes_mut().fill(0) };
                    let mut reply = String::new();
                    let ok = sent && BufReader::new(&link).read_line(&mut reply).is_ok() && reply.trim() == "ok";
                    let _ = tx.send(ok);
                }
                Request::PowerOff => {
                    let _ = link.write_all(b"poweroff\n");
                }
            }
        });
    }

    fn paint(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
        if !self.configured || self.pending {
            return Ok(());
        }
        let now = self.now();
        // Sin animación basta un cuadro cada medio segundo (cursor y reloj).
        if !self.first && !self.dirty && !self.ui.animating(now) && now - self.last_frame < 0.5 {
            return Ok(());
        }
        if self.buffers.is_empty() {
            let bytes = (self.width * self.height * 4) as usize;
            for index in 0..2 {
                let fd = rustix::fs::memfd_create("cairn-greeter", rustix::fs::MemfdFlags::CLOEXEC)
                    .map_err(|e| e.to_string())?;
                rustix::fs::ftruncate(&fd, bytes as u64).map_err(|e| e.to_string())?;
                let map = unsafe { memmap2::MmapOptions::new().len(bytes).map_mut(&fd).map_err(|e| e.to_string())? };
                let pool = self.shm.as_ref().unwrap().create_pool(fd.as_fd(), bytes as i32, qh, ());
                let buffer = pool.create_buffer(0, self.width as i32, self.height as i32, self.width as i32 * 4,
                    wl_shm::Format::Xrgb8888, qh, (self.generation, index));
                pool.destroy();
                self.buffers.push(Buffer { buffer, map, busy: false });
            }
            self.canvas = Canvas::new(self.width as usize, self.height as usize);
        }
        let Some(index) = self.buffers.iter().position(|b| !b.busy) else { return Ok(()) };
        self.ui.clock = crate::wayland::local_clock();
        self.ui.paint(&mut self.canvas, self.text.as_mut(), now);
        self.canvas.write_argb8888(&mut self.buffers[index].map);
        // Solo se anuncia lo que cambió: un cuadro completo por software en el
        // compositor cuesta cientos de ms y bloquea la entrada.
        let damage = match self.shown {
            Some(last) if last != index && last < self.buffers.len() => {
                crate::paint::changed_rects(
                    &self.buffers[last].map,
                    &self.buffers[index].map,
                    self.width as usize,
                )
            }
            _ => vec![[0, 0, self.width as i32, self.height as i32]],
        };
        self.shown = Some(index);
        self.buffers[index].busy = true;
        let s = self.surface.as_ref().unwrap();
        s.attach(Some(&self.buffers[index].buffer), 0, 0);
        for [x, y, w, h] in damage {
            s.damage_buffer(x, y, w, h);
        }
        s.frame(qh, ());
        s.commit();
        self.pending = true;
        self.dirty = false;
        self.last_frame = now;
        if self.first {
            println!("CAIRN_GREETER_READY users={}", self.ui.users.len());
            if let Some(mut link) = self.link.as_ref() {
                let _ = link.write_all(b"ready\n");
            }
            self.first = false;
        }
        Ok(())
    }

    fn pointer(&mut self) {
        let hover = self.ui.hit(self.width as f32, self.height as f32, self.pointer.0 as f32, self.pointer.1 as f32);
        self.dirty |= hover != self.ui.hover;
        self.ui.hover = hover;
        if let Some(cursor) = &self.cursor {
            let shape = match hover {
                Some(crate::greeter::Hit::Field) => Shape::Text,
                Some(_) => Shape::Pointer,
                None => Shape::Default,
            };
            cursor.set_shape(self.enter_serial, shape);
        }
    }
}

fn keyboard_label() -> String {
    // La distribución de teclado de la cuenta principal si es legible; si no, la del sistema.
    std::fs::read_to_string("/etc/cairn/keyboard")
        .ok()
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| "es".into())
}

// Antes de aceptar entradas, para no mezclar los datos con las respuestas de autenticación.
fn load_portraits(ui: &mut Greeter, mut link: &UnixStream) -> std::io::Result<()> {
    for user in ui.users.iter().take(32) {
        writeln!(link, "portrait\t{}", user.name)?;
        let mut size = [0; 4];
        link.read_exact(&mut size)?;
        let n = u32::from_be_bytes(size) as usize;
        if n == 0 { continue; }
        if n > 320 * 1024 { return Err(std::io::ErrorKind::InvalidData.into()); }
        let mut bytes = vec![0; n];
        link.read_exact(&mut bytes)?;
        if let Some(photo) = crate::settings::portrait::decode_png(&bytes) {
            ui.portraits.insert(user.name.clone(), photo);
        }
    }
    Ok(())
}

pub fn run() -> Result<(), String> {
    if let Ok(lang) = std::env::var("CAIRN_GREETER_LANG") {
        crate::i18n::set(&lang);
    }
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let shells = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    let host = std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_owned()).unwrap_or_else(|_| "cairn".into());
    let link = std::env::var("CAIRN_GREETER_FD")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
        .filter(|fd| *fd > 2)
        .map(|fd| unsafe { UnixStream::from_raw_fd(fd) });
    let mut ui = Greeter::new(crate::greeter::users(&passwd, &shells), host, keyboard_label());
    if let Some(socket) = &link && std::env::var_os("CAIRN_GREETER_PORTRAITS").is_some() {
        load_portraits(&mut ui, socket).map_err(|e| e.to_string())?;
    }
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let (verdicts, results) = mpsc::channel();
    let mut app = App {
        ui,
        started: Instant::now(),
        text: Box::new(crate::text::FontText::new()?),
        canvas: Canvas::new(1, 1),
        surface: None,
        compositor: None,
        shm: None,
        wm: None,
        width: 1280,
        height: 800,
        configured: false,
        pending: false,
        generation: 0,
        buffers: Vec::new(),
        shown: None,
        pointer: (0., 0.),
        shapes: None,
        cursor: None,
        enter_serial: 0,
        keyboard: None,
        link,
        verdicts,
        last_frame: 0.0,
        first: true,
        dirty: false,
    };
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    let surface = app.compositor.as_ref().ok_or("Falta compositor")?.create_surface(&qh, ());
    let xdg = app.wm.as_ref().ok_or("Falta xdg-shell")?.get_xdg_surface(&surface, &qh, ());
    let top = xdg.get_toplevel(&qh, ());
    top.set_title("Inicio de sesión".into());
    top.set_app_id("org.cairnos.Greeter".into());
    top.set_fullscreen(None);
    app.surface = Some(surface.clone());
    surface.commit();
    loop {
        let now = app.now();
        while let Ok(ok) = results.try_recv() {
            println!("CAIRN_GREETER_AUTH={}", if ok { "ok" } else { "fail" });
            app.ui.verdict(ok, now);
        }
        if app.ui.finished(now) {
            break;
        }
        app.paint(&qh)?;
        crate::wayland::retry_later(queue.flush())?;
        if let Some(guard) = queue.prepare_read() {
            let fd = guard.connection_fd();
            let mut fds = [rustix::event::PollFd::new(&fd, rustix::event::PollFlags::IN)];
            let wait = if app.ui.animating(now) { 8_000_000 } else { 100_000_000 };
            let timeout = rustix::event::Timespec { tv_sec: 0, tv_nsec: wait };
            if rustix::event::poll(&mut fds, Some(&timeout)).map_err(|e| e.to_string())? > 0 {
                crate::wayland::retry_later(guard.read())?;
            }
        }
        queue.dispatch_pending(&mut app).map_err(|e| e.to_string())?;
    }
    top.destroy();
    xdg.destroy();
    surface.destroy();
    conn.flush().map_err(|e| e.to_string())?;
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, ()> for App {
    fn event(app: &mut Self, r: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => app.compositor = Some(r.bind(name, version.min(4), qh, ())),
                "wl_shm" => app.shm = Some(r.bind(name, 1, qh, ())),
                "xdg_wm_base" => app.wm = Some(r.bind(name, version.min(2), qh, ())),
                "wp_cursor_shape_manager_v1" => app.shapes = Some(r.bind(name, 1, qh, ())),
                "wl_seat" => {
                    let _: wl_seat::WlSeat = r.bind(name, version.min(7), qh, ());
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(a: &mut Self, s: &xdg_surface::XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = e {
            s.ack_configure(serial);
            a.configured = true;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(a: &mut Self, _: &xdg_toplevel::XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel::Event::Configure { width, height, .. } = e {
            let (w, h) = (if width > 0 { width as u32 } else { a.width }, if height > 0 { height as u32 } else { a.height });
            if (w, h) != (a.width, a.height) {
                a.width = w;
                a.height = h;
                a.generation += 1;
                for b in a.buffers.drain(..) {
                    b.buffer.destroy();
                }
                a.shown = None;
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for App {
    fn event(a: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        a.pending = false;
    }
}

impl Dispatch<wl_buffer::WlBuffer, (u64, usize)> for App {
    fn event(a: &mut Self, _: &wl_buffer::WlBuffer, e: wl_buffer::Event, d: &(u64, usize), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = e {
            if d.0 == a.generation {
                if let Some(b) = a.buffers.get_mut(d.1) {
                    b.busy = false;
                }
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for App {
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

impl Dispatch<wl_pointer::WlPointer, ()> for App {
    fn event(a: &mut Self, _: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                a.enter_serial = serial;
                a.pointer = (surface_x, surface_y);
                a.pointer();
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                a.pointer = (surface_x, surface_y);
                a.pointer();
            }
            wl_pointer::Event::Button { button: 0x110, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => {
                let now = a.now();
                a.dirty = true;
                let hit = a.ui.hover;
                let request = a.ui.click(hit, now);
                a.request(request);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(a: &mut Self, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } => {
                let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                if let Ok(Some(map)) = unsafe {
                    xkb::Keymap::new_from_fd(&context, fd, size as usize, xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS)
                } {
                    a.keyboard = Some(xkb::State::new(&map));
                }
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                if let Some(s) = &mut a.keyboard {
                    s.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                    let caps = s.mod_name_is_active(xkb::MOD_NAME_CAPS, xkb::STATE_MODS_LOCKED);
                    a.dirty |= caps != a.ui.caps_lock;
                    a.ui.caps_lock = caps;
                }
            }
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => {
                let now = a.now();
                a.dirty = true;
                match key {
                    14 => a.ui.backspace(),
                    1 => a.ui.clear(),
                    28 | 96 => {
                        let request = a.ui.submit(now);
                        a.request(request);
                    }
                    105 => a.ui.cycle(-1, now),
                    106 | 15 => a.ui.cycle(1, now),
                    _ => {
                        let text = a.keyboard.as_ref().map(|s| s.key_get_utf8((key + 8).into())).unwrap_or_default();
                        a.ui.input(&text, now);
                    }
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(App:ignore wl_compositor::WlCompositor);
delegate_noop!(App:ignore wl_shm::WlShm);
delegate_noop!(App:ignore wl_shm_pool::WlShmPool);
delegate_noop!(App:ignore wl_surface::WlSurface);
delegate_noop!(App:ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(App:ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

#[test]
fn portraits_keep_account_order_and_auth_channel() {
    let (client, mut server) = UnixStream::pair().unwrap();
    let worker = std::thread::spawn(move || {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(256, 256, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut png, image::ImageFormat::Png).unwrap();
        let mut input = BufReader::new(server.try_clone().unwrap());
        for (user, data) in [("ana", &[][..]), ("luis", png.get_ref().as_slice()), ("bea", &b"bad"[..])] {
            let mut line = String::new();
            input.read_line(&mut line).unwrap();
            assert_eq!(line, format!("portrait\t{user}\n"));
            server.write_all(&(data.len() as u32).to_be_bytes()).unwrap();
            server.write_all(data).unwrap();
        }
        server.write_all(b"ok\n").unwrap();
    });
    let users = ["ana", "luis", "bea"].map(|name| crate::greeter::User { name: name.into(), display: name.into() });
    let mut ui = Greeter::new(users.into(), String::new(), String::new());
    load_portraits(&mut ui, &client).unwrap();
    assert_eq!(ui.portraits.len(), 1);
    let photo = &ui.portraits["luis"];
    assert_eq!(photo.data[0][3], 0.);
    assert_eq!(photo.data[128 * 256 + 128], [0., 0., 1., 1.]);
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    assert_eq!(line, "ok\n");
    worker.join().unwrap();
}
