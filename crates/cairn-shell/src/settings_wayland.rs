//! Ventana xdg-shell de Ajustes.
use crate::{
    desktop_render::TextPainter,
    settings::{Action, Effect, Settings, System},
};
use std::{os::fd::AsFd, time::SystemTime};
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
    ui: Settings,
    /// Control pulsado con el botón aún abajo (para arrastrar la transparencia).
    pressed: Option<Action>,
    /// Medida del disco hecha en otro hilo.
    disk: Option<std::sync::mpsc::Receiver<crate::settings::Disk>>,
    wifi: crate::wifi::Client,
    bluetooth: crate::bluetooth::Client,
    /// La sección de Bluetooth está a la vista: solo entonces se buscan equipos.
    pairing: bool,
    updater: crate::settings::update::Runner,
    /// La sección de red está a la vista: solo entonces se buscan redes.
    networking: bool,
    close: bool,
    stamp: Option<SystemTime>,
    text: Box<dyn TextPainter>,
    surface: Option<wl_surface::WlSurface>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    width: u32,
    height: u32,
    configured: bool,
    picker: Option<std::thread::JoinHandle<Option<bool>>>,
    dirty: bool,
    pending: bool,
    generation: u64,
    buffers: Vec<Buffer>,
    pointer: (f64, f64),
    shapes: Option<WpCursorShapeManagerV1>,
    cursor: Option<WpCursorShapeDeviceV1>,
    enter_serial: u32,
    keyboard: Option<xkb::State>,
    top: Option<xdg_toplevel::XdgToplevel>,
    /// Minuto dibujado: la hora del mapa avanza sola.
    minute: i64,
}
impl App {
    fn action(&mut self, a: Action) {
        let at = (self.pointer.0 as f32, self.pointer.1 as f32);
        let effect = self.ui.activate(a, at);
        self.apply(effect);
    }
    fn apply(&mut self, effect: Effect) {
        if effect == Effect::ChooseImage {
            if self.picker.is_none() {
                self.picker = Some(std::thread::spawn(crate::wallpaper::choose));
            }
        } else if let Effect::Wifi(order) = effect {
            self.wifi.send(order);
        } else if let Effect::Bluetooth(order) = effect {
            self.bluetooth.send(order);
        } else if let Effect::Update(order) = effect {
            eprintln!("{{\"settings\":\"update\",\"order\":\"{order:?}\"}}");
            self.updater.send(order);
        } else if let Effect::Power(action) = effect {
            crate::controls::act(action);
        } else if effect == Effect::Save {
            let p = &self.ui.prefs;
            match crate::preferences::save(p) {
                Ok(()) => {
                    self.stamp = crate::preferences::stamp();
                    println!(
                        "{{\"settings\":\"saved\",\"mode\":\"{}\",\"accent\":\"{}\",\"wallpaper\":\"{}\",\"transparency\":{},\"dock\":\"{}\",\"reduced_motion\":{},\"keyboard\":\"{}\",\"language\":\"{}\",\"region\":\"{}\",\"clock_24h\":{}}}",
                        p.mode.id(), p.accent, p.wallpaper, p.transparency, p.dock, p.reduced_motion, p.keyboard, p.language, p.region, p.clock_24h
                    );
                }
                Err(e) => eprintln!("cairn-settings: no se pudo guardar: {e}"),
            }
            if let Some(top) = &self.top {
                top.set_title(crate::i18n::tr("Ajustes").into());
            }
        }
        self.dirty = true;
    }
    /// Recarga si otro proceso cambió el archivo de preferencias.
    fn reload(&mut self) {
        let stamp = crate::preferences::stamp();
        if stamp != self.stamp {
            self.stamp = stamp;
            if let Some(p) = crate::preferences::load()
                && p != self.ui.prefs
            {
                self.ui.prefs = p;
                self.dirty = true;
            }
        }
    }
    fn paint(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
        if !self.configured || !self.dirty || self.pending {
            return Ok(());
        }
        if self.buffers.is_empty() {
            let bytes = (self.width * self.height * 4) as usize;
            for index in 0..2 {
                let fd =
                    rustix::fs::memfd_create("cairn-settings", rustix::fs::MemfdFlags::CLOEXEC)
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
                    wl_shm::Format::Argb8888,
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
            println!("{{\"settings\":\"ready\"}}");
        }
        Ok(())
    }
    fn pointer(&mut self) {
        if self.ui.point(self.pointer.0, self.pointer.1) {
            self.dirty = true;
        }
        let hover = self.ui.hover;
        if let Some(cursor) = &self.cursor {
            let shape = if hover.is_some() {
                Shape::Pointer
            } else {
                Shape::Default
            };
            cursor.set_shape(self.enter_serial, shape);
        }
    }
}
pub fn run() -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut app = App {
        ui: {
            let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
            Settings::new(crate::preferences::load().unwrap_or_default(), System::read(&home), home)
        },
        pressed: None,
        disk: None,
        wifi: crate::wifi::Client::spawn(),
        bluetooth: crate::bluetooth::Client::spawn(),
        pairing: false,
        updater: crate::settings::update::Runner::new("/usr/bin/cairn"),
        networking: false,
        close: false,
        stamp: crate::preferences::stamp(),
        text: Box::new(crate::text::FontText::new()?),
        surface: None,
        compositor: None,
        shm: None,
        wm: None,
        width: 980,
        height: 660,
        configured: false,
        picker: None,
        dirty: true,
        pending: false,
        generation: 0,
        buffers: Vec::new(),
        pointer: (0., 0.),
        shapes: None,
        cursor: None,
        enter_serial: 0,
        keyboard: None,
        top: None,
        minute: 0,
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
    top.set_title(crate::i18n::tr("Ajustes").into());
    app.top = Some(top.clone());
    top.set_app_id("org.cairnos.Settings".into());
    top.set_min_size(720, 480);
    app.surface = Some(surface.clone());
    surface.commit();
    {
        let (tx, rx) = std::sync::mpsc::channel();
        let home = app.ui.home.clone();
        let system = app.ui.sys.disk.system;
        std::thread::spawn(move || {
            let _ = tx.send(crate::settings::measure_disk(&home, system));
        });
        app.disk = Some(rx);
    }
    while !app.close {
        app.reload();
        if app.picker.as_ref().is_some_and(|p| p.is_finished())
            && let Some(ok) = app.picker.take().unwrap().join().unwrap_or(Some(false))
        {
            app.ui.image_error = !ok;
            app.dirty = true;
            if ok {
                app.ui.thumbs.clear();
                app.action(Action::Wallpaper("custom-cover"));
            }
        }
        let minute = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64 / 60);
        if minute != app.minute {
            app.minute = minute;
            app.dirty |= app.ui.section == crate::settings::Section::Language;
        }
        if let Some(d) = app.disk.as_ref().and_then(|rx| rx.try_recv().ok()) {
            app.ui.sys.disk = d;
            app.disk = None;
            app.dirty = true;
        }
        if let Some(section) = crate::settings::requested_section() {
            app.ui.activate(Action::Section(section), (0., 0.));
            app.dirty = true;
        }
        app.dirty |= app.ui.poll_apps();
        app.dirty |= app.ui.poll_account();
        let networking = app.ui.section == crate::settings::Section::Network;
        if networking != app.networking {
            app.networking = networking;
            app.wifi.send(crate::wifi::Command::Watch(networking));
        }
        let pairing = app.ui.section == crate::settings::Section::Bluetooth;
        if pairing != app.pairing {
            app.pairing = pairing;
            app.bluetooth.send(crate::bluetooth::Command::Watch(pairing));
        }
        while let Ok(update) = app.bluetooth.updates.try_recv() {
            if app.ui.bluetooth.report.devices.len() != match &update { crate::bluetooth::Update::Report(r) => r.devices.len(), _ => 0 } {
                eprintln!("{{\"settings\":\"bluetooth\",\"update\":{:?}}}", format!("{update:?}"));
            }
            app.ui.bluetooth.receive(update);
            app.dirty = true;
        }
        while let Ok(update) = app.wifi.updates.try_recv() {
            app.ui.wifi.receive(update);
            app.ui.sys.interfaces = crate::settings::interfaces();
            app.dirty = true;
        }
        // Al abrir Actualizaciones se mira una vez si hay versión nueva.
        if app.ui.section == crate::settings::Section::Updates {
            // Lo que ya vio el servicio del sistema; si aún no ha mirado, se busca aquí.
            app.ui.update.preload();
        }
        if app.ui.section == crate::settings::Section::Updates && app.ui.update.state == crate::settings::update::State::Unknown {
            app.action(Action::Update(crate::settings::update::Press::Check));
        }
        while let Ok(event) = app.updater.events.try_recv() {
            if let crate::settings::update::Event::Line(line) = &event {
                eprintln!("{{\"settings\":\"update\",\"line\":{line:?}}}");
            }
            app.ui.update.receive(event);
            if matches!(app.ui.update.state, crate::settings::update::State::Done(_)) {
                app.ui.sys.packages = crate::settings::packages(std::path::Path::new("/var/lib/pacman/local"));
            }
            if app.ui.update.password.is_some() {
                app.ui.focus = Some(crate::settings::Field::UpdatePassword);
            } else if app.ui.focus == Some(crate::settings::Field::UpdatePassword) {
                app.ui.focus = None;
            }
            app.dirty = true;
        }
        // La barra sin cifras se mueve mientras pacman trabaja.
        if app.ui.section == crate::settings::Section::Updates
            && matches!(app.ui.update.state, crate::settings::update::State::Working { .. })
            && app.ui.update.fraction().is_none()
            && app.ui.update.password.is_none()
        {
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
                tv_nsec: if app.ui.apps_animating() { 32_000_000 } else { 100_000_000 },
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
    Ok(())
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
            xdg_toplevel::Event::Close => a.close = true,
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
                if let Some(drag) = a.pressed.clone().filter(Action::drags) {
                    a.action(drag);
                }
            }
            wl_pointer::Event::Button {
                button: 0x110,
                state: WEnum::Value(state),
                ..
            } => {
                if state == wl_pointer::ButtonState::Released {
                    a.pressed = None;
                    return;
                }
                match a.ui.hit(a.pointer.0, a.pointer.1) {
                    Some(i) => {
                        let action = a.ui.widgets[i].1.clone();
                        a.pressed = Some(action.clone());
                        a.action(action);
                    }
                    None => {
                        // Clic en vacío: cierra el menú y suelta el foco.
                        a.ui.close_menus();
                        a.ui.focus = None;
                        a.dirty = true;
                    }
                }
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => {
                a.ui.scroll_by(value as f32 * 3.);
                a.ui.hover = None;
                a.dirty = true;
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
                match key {
                    1 if a.ui.update.password.is_some() => {
                        a.action(Action::Update(crate::settings::update::Press::Cancel));
                    }
                    1 => {
                        if a.ui.escape() {
                            a.close = true;
                        }
                        a.dirty = true;
                    }
                    14 => {
                        let e = a.ui.backspace();
                        a.apply(e);
                    }
                    // Flechas: con un campo de texto activo no cambian de sección.
                    103 | 108 if a.ui.focus.is_none() || a.ui.focus == Some(crate::settings::Field::Search) => {
                        a.ui.step_section(if key == 103 { -1 } else { 1 });
                        a.dirty = true;
                    }
                    104 => {
                        a.ui.scroll_by(-300.);
                        a.dirty = true;
                    }
                    109 => {
                        a.ui.scroll_by(300.);
                        a.dirty = true;
                    }
                    28 => {
                        let e = a.ui.enter();
                        a.apply(e);
                    }
                    15 if a.ui.account_tab() => a.dirty = true,
                    15 => {
                        a.ui.close_menus();
                        a.ui.focus = None;
                        a.dirty = true;
                    }
                    _ => {
                        let text = a
                            .keyboard
                            .as_ref()
                            .map(|s| s.key_get_utf8((key + 8).into()))
                            .unwrap_or_default();
                        let e = a.ui.input(&text);
                        a.apply(e);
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
