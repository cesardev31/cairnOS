//! Ventana xdg-shell del asistente; el trabajo privilegiado vive en otro proceso.
use crate::{
    desktop_render::TextPainter,
    onboarding::{Action, Onboarding},
};
use std::{os::fd::AsFd, sync::mpsc};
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
    ui: Onboarding,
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
    shapes: Option<WpCursorShapeManagerV1>,
    cursor: Option<WpCursorShapeDeviceV1>,
    enter_serial: u32,
    keyboard: Option<xkb::State>,
    rx: mpsc::Receiver<cairn_installer::Reply>,
    tx: mpsc::Sender<cairn_installer::Reply>,
}
impl App {
    fn action(&mut self, a: Action) {
        let previous = self.ui.step;
        let confirmation = matches!(&a, Action::Confirm);
        let speaks = matches!(&a, Action::Language(_) | Action::Keyboard(_) | Action::Region(_));
        if let Some(request) = self.ui.activate(a) {
            let tx = self.tx.clone();
            let titles = self.ui.app_titles();
            std::thread::spawn(move || {
                let progress = tx.clone();
                // El instalador pide descargar las apps: se hace aquí, como la persona.
                let apps = |home: &str, ids: &[String], lang: &str| {
                    let n = ids.len().max(1) as u64;
                    let mut last = (usize::MAX, 0u8);
                    let done = cairn_installer::download_apps(home, ids, lang, |k, t| {
                        let title = titles.iter().find(|(id, _)| *id == ids[k]).map_or(ids[k].as_str(), |(_, t)| t.as_str());
                        let percent = 86 + ((k as u64 * 1000 + t) * 12 / (n * 1000)) as u8;
                        if last == (k, percent) {
                            return;
                        }
                        last = (k, percent);
                        let message = crate::i18n::trf("Descargando {} de Flathub ({} de {})", &[&title, &(k + 1), &n]);
                        let _ = progress.send(cairn_installer::Reply::Progress { percent, message });
                    });
                    for (id, why) in &done.results {
                        println!("CAIRN_APP_RESULT {id} {}", why.as_deref().unwrap_or("instalada"));
                    }
                    done
                };
                if let Err(message) = cairn_installer::exchange_with(&request, |r| {
                    let _ = tx.send(r);
                }, apps) {
                    let _ = tx.send(cairn_installer::Reply::Error { message });
                }
            });
        }
        if speaks {
            self.ui.adopt();
        }
        if previous != self.ui.step {
            println!("CAIRN_ONBOARDING_STEP={}", self.ui.step)
        }
        if confirmation {
            println!("CAIRN_ONBOARDING_CONFIRM={}", self.ui.accepted)
        }
        self.dirty = true;
    }
    fn focus_next(&mut self) {
        let start = self.ui.focus.map(|i| i + 1).unwrap_or(0);
        let n = self.ui.widgets.len();
        self.ui.focus = (0..n)
            .map(|i| (start + i) % n)
            .find(|i| self.ui.widgets[*i].enabled);
        self.dirty = true;
    }
    fn paint(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
        if !self.configured || !self.dirty || self.pending {
            return Ok(());
        }
        if self.buffers.is_empty() {
            let bytes = (self.width * self.height * 4) as usize;
            for index in 0..2 {
                let fd =
                    rustix::fs::memfd_create("cairn-onboarding", rustix::fs::MemfdFlags::CLOEXEC)
                        .map_err(|e| e.to_string())?;
                rustix::fs::ftruncate(&fd, bytes as u64).map_err(|e| e.to_string())?;
                let map = unsafe {
                    memmap2::MmapOptions::new()
                        .len(bytes)
                        .map_mut(&fd)
                        .map_err(|e| e.to_string())?
                };
                let pool = self
                    .shm
                    .as_ref()
                    .unwrap()
                    .create_pool(fd.as_fd(), bytes as i32, qh, ());
                let buffer = pool.create_buffer(
                    0,
                    self.width as i32,
                    self.height as i32,
                    self.width as i32 * 4,
                    wl_shm::Format::Xrgb8888,
                    qh,
                    (self.generation, index),
                );
                pool.destroy();
                self.buffers.push(Buffer {
                    buffer,
                    map,
                    busy: false,
                });
            }
        }
        let Some(index) = self.buffers.iter().position(|b| !b.busy) else {
            return Ok(());
        };
        let first = self.ui.widgets.is_empty();
        self.ui.clock = crate::wayland::local_clock();
        let c = self.ui.paint(self.width, self.height, self.text.as_mut());
        c.write_argb8888(&mut self.buffers[index].map);
        self.buffers[index].busy = true;
        let s = self.surface.as_ref().unwrap();
        s.attach(Some(&self.buffers[index].buffer), 0, 0);
        s.damage_buffer(0, 0, self.width as i32, self.height as i32);
        s.frame(qh, ());
        s.commit();
        self.pending = true;
        self.dirty = false;
        if first {
            println!("CAIRN_ONBOARDING_READY");
        }
        Ok(())
    }
    fn pointer(&mut self) {
        let hover = self.ui.hit(self.pointer.0, self.pointer.1);
        if self.ui.hover != hover {
            self.ui.hover = hover;
            self.dirty = true;
        }
        if let Some(cursor) = &self.cursor {
            let shape = if hover.is_some_and(|i| self.ui.widgets[i].field) {
                Shape::Text
            } else if hover.is_some() {
                Shape::Pointer
            } else {
                Shape::Default
            };
            cursor.set_shape(self.enter_serial, shape);
        }
    }
}
/// Devuelve `true` si la instalación terminó antes de cerrar el asistente.
pub fn run() -> Result<bool, String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let (tx, rx) = mpsc::channel();
    let mut app = App {
        ui: Onboarding::default(),
        text: Box::new(crate::text::FontText::new()?),
        surface: None,
        compositor: None,
        shm: None,
        wm: None,
        width: 1000,
        height: 640,
        configured: false,
        dirty: true,
        pending: false,
        generation: 0,
        buffers: Vec::new(),
        pointer: (0., 0.),
        shapes: None,
        cursor: None,
        enter_serial: 0,
        keyboard: None,
        rx,
        tx,
    };
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    let surface = app
        .compositor
        .as_ref()
        .ok_or("Falta compositor")?
        .create_surface(&qh, ());
    let xdg = app
        .wm
        .as_ref()
        .ok_or("Falta xdg-shell")?
        .get_xdg_surface(&surface, &qh, ());
    let top = xdg.get_toplevel(&qh, ());
    top.set_title("Instalar CairnOS".into());
    top.set_app_id("org.cairnos.Onboarding".into());
    top.set_min_size(900, 600);
    top.set_fullscreen(None);
    app.ui.start_in("en");
    app.surface = Some(surface.clone());
    surface.commit();
    app.ui.refresh();
    let mut looked = std::time::Instant::now();
    // Wi-Fi: el mismo servicio que usa Ajustes, en otro hilo.
    let wifi = crate::wifi::Client::spawn();
    let mut watching = false;
    // Iconos reales de las apps: se piden a Flathub al llegar al paso de
    // aplicaciones y, si faltan (sin red todavía), se reintenta cada 20 s.
    let (icon_tx, icon_rx) = mpsc::channel::<(String, Option<crate::paint::Canvas>)>();
    let mut icons_pending = 0usize;
    let mut icons_asked: Option<std::time::Instant> = None;
    while !app.ui.close {
        if app.ui.step == 6
            && icons_pending == 0
            && icons_asked.is_none_or(|t| t.elapsed().as_secs() >= 20)
        {
            let missing = app.ui.missing_icons();
            if !missing.is_empty() {
                icons_pending = missing.len();
                icons_asked = Some(std::time::Instant::now());
                fetch_icons(missing, icon_tx.clone());
            }
        }
        while let Ok((id, icon)) = icon_rx.try_recv() {
            icons_pending = icons_pending.saturating_sub(1);
            if let Some(icon) = icon {
                app.ui.set_icon(id, &icon);
                app.dirty = true;
            }
        }
        let want = app.ui.step == 5 && !app.ui.installing;
        if want != watching {
            wifi.send(crate::wifi::Command::Watch(want));
            watching = want;
        }
        for command in app.ui.wifi_out.drain(..) {
            wifi.send(command);
        }
        while let Ok(update) = wifi.updates.try_recv() {
            app.ui.wifi.receive(update);
            app.dirty = true;
        }
        // El paso de la red enseña su estado: cambia sin que nadie toque el asistente.
        if app.ui.step == 5 && looked.elapsed().as_secs() >= 2 {
            looked = std::time::Instant::now();
            app.dirty = true;
        }
        while let Ok(reply) = app.rx.try_recv() {
            if let cairn_installer::Reply::Progress { percent, message } = &reply {
                println!("CAIRN_INSTALL_PROGRESS={percent} {message}");
            }
            if let cairn_installer::Reply::Done { root_uuid } = &reply {
                println!("CAIRN_INSTALLATION_COMPLETE root_uuid={root_uuid}");
            }
            if let cairn_installer::Reply::Error { message } = &reply {
                println!("CAIRN_INSTALL_ERROR={message}");
            }
            app.ui.receive(reply);
            app.dirty = true;
        }
        app.paint(&qh)?;
        crate::wayland::retry_later(queue.flush())?;
        if let Some(guard) = queue.prepare_read() {
            let fd = guard.connection_fd();
            let mut fds = [rustix::event::PollFd::new(
                &fd,
                rustix::event::PollFlags::IN,
            )];
            let timeout = rustix::event::Timespec {
                tv_sec: 0,
                tv_nsec: 100_000_000,
            };
            let n = rustix::event::poll(&mut fds, Some(&timeout)).map_err(|e| e.to_string())?;
            if n > 0 {
                crate::wayland::retry_later(guard.read())?;
            }
        }
        queue
            .dispatch_pending(&mut app)
            .map_err(|e| e.to_string())?;
    }
    top.destroy();
    xdg.destroy();
    surface.destroy();
    conn.flush().map_err(|e| e.to_string())?;
    Ok(app.ui.done)
}
/// Descarga los iconos con cuatro hilos; cada resultado vuelve por `tx`.
fn fetch_icons(ids: Vec<String>, tx: mpsc::Sender<(String, Option<crate::paint::Canvas>)>) {
    let queue = std::sync::Arc::new(std::sync::Mutex::new(ids));
    for _ in 0..4 {
        let (queue, tx) = (queue.clone(), tx.clone());
        std::thread::spawn(move || {
            loop {
                let Some(id) = queue.lock().ok().and_then(|mut q| (!q.is_empty()).then(|| q.remove(0))) else { return };
                let icon = crate::store::flathub_icon(&id);
                if tx.send((id, icon)).is_err() {
                    return;
                }
            }
        });
    }
}
impl Dispatch<wl_registry::WlRegistry, ()> for App {
    fn event(
        app: &mut Self,
        r: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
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
    fn event(
        _: &mut Self,
        wm: &xdg_wm_base::XdgWmBase,
        e: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(
        a: &mut Self,
        s: &xdg_surface::XdgSurface,
        e: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = e {
            s.ack_configure(serial);
            a.configured = true;
            a.dirty = true;
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(
        a: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        e: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            xdg_toplevel::Event::Close => {
                if !a.ui.installing {
                    a.ui.close = true
                }
            }
            xdg_toplevel::Event::Configure { width, height, .. } => {
                let (w, h) = (
                    if width > 0 { width as u32 } else { a.width },
                    if height > 0 { height as u32 } else { a.height },
                );
                if (w, h) != (a.width, a.height) {
                    a.width = w;
                    a.height = h;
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
impl Dispatch<wl_callback::WlCallback, ()> for App {
    fn event(
        a: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        a.pending = false;
    }
}
impl Dispatch<wl_buffer::WlBuffer, (u64, usize)> for App {
    fn event(
        a: &mut Self,
        _: &wl_buffer::WlBuffer,
        e: wl_buffer::Event,
        d: &(u64, usize),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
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
    fn event(
        a: &mut Self,
        s: &wl_seat::WlSeat,
        e: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(c),
        } = e
        {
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
    fn event(
        a: &mut Self,
        _: &wl_pointer::WlPointer,
        e: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => {
                a.enter_serial = serial;
                a.pointer = (surface_x, surface_y);
                a.pointer();
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                a.pointer = (surface_x, surface_y);
                a.pointer();
            }
            wl_pointer::Event::Button {
                button: 0x110,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => {
                if let Some(i) = a.ui.hit(a.pointer.0, a.pointer.1) {
                    a.ui.focus = Some(i);
                    let action = a.ui.widgets[i].action.clone();
                    a.action(action);
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(
        a: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        e: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                if let Ok(Some(map)) = unsafe {
                    xkb::Keymap::new_from_fd(
                        &context,
                        fd,
                        size as usize,
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                } {
                    a.keyboard = Some(xkb::State::new(&map));
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(s) = &mut a.keyboard {
                    s.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                if a.ui.installing {
                    return;
                }
                match key {
                    15 => a.focus_next(),
                    14 => {
                        a.ui.backspace();
                        a.dirty = true;
                    }
                    1 => a.ui.close = true,
                    28 => {
                        if let Some(i) = a.ui.focus {
                            if a.ui.widgets.get(i).is_some_and(|w| matches!(w.action, Action::Field(5))) {
                                a.action(Action::WifiJoin)
                            } else if a.ui.widgets.get(i).is_some_and(|w| w.field) {
                                a.action(Action::Next)
                            } else if let Some(w) = a.ui.widgets.get(i) {
                                a.action(w.action.clone());
                            }
                        } else {
                            a.action(Action::Next);
                        }
                    }
                    _ => {
                        let text = a
                            .keyboard
                            .as_ref()
                            .map(|s| s.key_get_utf8((key + 8).into()))
                            .unwrap_or_default();
                        if text == " "
                            && a.ui
                                .focus
                                .and_then(|i| a.ui.widgets.get(i))
                                .is_some_and(|w| !w.field)
                        {
                            let action = a.ui.widgets[a.ui.focus.unwrap()].action.clone();
                            a.action(action)
                        } else {
                            a.ui.input(&text);
                            a.dirty = true;
                        }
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
