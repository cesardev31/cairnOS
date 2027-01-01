//! Cliente de comprobación de xdg-shell, SHM, callbacks y entrada.
#[cfg(target_os = "linux")]
mod client {
    use std::os::fd::AsFd;
    use wayland_client::{
        Connection, Dispatch, QueueHandle, delegate_noop,
        protocol::{
            wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat,
            wl_shm, wl_shm_pool, wl_surface,
        },
    };
    use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
    #[derive(Default)]
    pub struct Check {
        compositor: Option<wl_compositor::WlCompositor>,
        wm: Option<xdg_wm_base::XdgWmBase>,
        shm: Option<wl_shm::WlShm>,
        surface: Option<wl_surface::WlSurface>,
        buffers: Vec<wl_buffer::WlBuffer>,
        size: (i32, i32),
        callback_pending: bool,
        frames: u32,
        limit: u32,
        done: bool,
    }
    impl Check {
        fn paint(&mut self, qh: &QueueHandle<Self>) {
            let surface = self.surface.as_ref().unwrap();
            surface.attach(Some(&self.buffers[self.frames as usize % 2]), 0, 0);
            surface.damage(0, 0, self.size.0, self.size.1);
            if !self.callback_pending {
                surface.frame(qh, ());
                self.callback_pending = true;
            }
            surface.commit();
        }

        fn resize_buffers(&mut self, width: i32, height: i32, qh: &QueueHandle<Self>) {
            let size = (
                if width > 0 { width } else { self.size.0 },
                if height > 0 { height } else { self.size.1 },
            );
            if size == self.size && !self.buffers.is_empty() {
                return;
            }
            let (w, h) = size;
            let bytes = w
                .checked_mul(h)
                .and_then(|n| n.checked_mul(4))
                .expect("tamaño SHM");
            let fd =
                rustix::fs::memfd_create("cairn-wayland-check", rustix::fs::MemfdFlags::CLOEXEC)
                    .unwrap();
            rustix::fs::ftruncate(&fd, bytes as u64 * 2).unwrap();
            let mut memory = unsafe {
                memmap2::MmapOptions::new()
                    .len(bytes as usize * 2)
                    .map_mut(&fd)
                    .unwrap()
            };
            for (i, pixel) in memory.chunks_exact_mut(4).enumerate() {
                let value: u32 = if ((i % w as usize) / 40 + (i / w as usize) / 40) % 2 == 0 {
                    0xff4275f5
                } else {
                    0xff0d0f26
                };
                pixel.copy_from_slice(&value.to_ne_bytes());
            }
            let pool = self
                .shm
                .as_ref()
                .unwrap()
                .create_pool(fd.as_fd(), bytes * 2, qh, ());
            let buffers = (0..2)
                .map(|i| {
                    pool.create_buffer(i * bytes, w, h, w * 4, wl_shm::Format::Xrgb8888, qh, ())
                })
                .collect();
            pool.destroy();
            for old in self.buffers.drain(..) {
                old.destroy();
            }
            self.buffers = buffers;
            self.size = size;
            println!("{{\"event\":\"resized\",\"w\":{w},\"h\":{h}}}");
        }
    }
    impl Dispatch<wl_registry::WlRegistry, ()> for Check {
        fn event(
            state: &mut Self,
            registry: &wl_registry::WlRegistry,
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
                    "wl_compositor" => {
                        state.compositor = Some(registry.bind(name, version.min(4), qh, ()))
                    }
                    "xdg_wm_base" => state.wm = Some(registry.bind(name, version.min(2), qh, ())),
                    "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                    "wl_seat" => {
                        let _: wl_seat::WlSeat = registry.bind(name, version.min(5), qh, ());
                    }
                    _ => {}
                }
            }
        }
    }
    impl Dispatch<wl_seat::WlSeat, ()> for Check {
        fn event(
            _: &mut Self,
            seat: &wl_seat::WlSeat,
            event: wl_seat::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_seat::Event::Capabilities {
                capabilities: wayland_client::WEnum::Value(caps),
            } = event
            {
                if caps.contains(wl_seat::Capability::Keyboard) {
                    seat.get_keyboard(qh, ());
                }
                if caps.contains(wl_seat::Capability::Pointer) {
                    seat.get_pointer(qh, ());
                }
            }
        }
    }
    impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Check {
        fn event(
            _: &mut Self,
            wm: &xdg_wm_base::XdgWmBase,
            event: xdg_wm_base::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let xdg_wm_base::Event::Ping { serial } = event {
                wm.pong(serial);
            }
        }
    }
    impl Dispatch<xdg_surface::XdgSurface, ()> for Check {
        fn event(
            state: &mut Self,
            surface: &xdg_surface::XdgSurface,
            event: xdg_surface::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let xdg_surface::Event::Configure { serial } = event {
                surface.ack_configure(serial);
                state.paint(qh);
                println!("{{\"event\":\"configured\"}}");
            }
        }
    }
    impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Check {
        fn event(
            state: &mut Self,
            _: &xdg_toplevel::XdgToplevel,
            event: xdg_toplevel::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            match event {
                xdg_toplevel::Event::Close => state.done = true,
                xdg_toplevel::Event::Configure { width, height, .. } => {
                    state.resize_buffers(width, height, qh)
                }
                _ => {}
            }
        }
    }
    impl Dispatch<wl_callback::WlCallback, ()> for Check {
        fn event(
            state: &mut Self,
            _: &wl_callback::WlCallback,
            event: wl_callback::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_callback::Event::Done { .. } = event {
                state.callback_pending = false;
                state.frames += 1;
                if state.frames >= state.limit {
                    state.done = true;
                } else {
                    state.paint(qh);
                }
            }
        }
    }
    impl Dispatch<wl_keyboard::WlKeyboard, ()> for Check {
        fn event(
            _: &mut Self,
            _: &wl_keyboard::WlKeyboard,
            event: wl_keyboard::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_keyboard::Event::Key { key, state, .. } = event {
                println!(
                    "{{\"event\":\"key\",\"code\":{key},\"state\":{}}}",
                    u32::from(state)
                );
            }
        }
    }
    impl Dispatch<wl_pointer::WlPointer, ()> for Check {
        fn event(
            _: &mut Self,
            _: &wl_pointer::WlPointer,
            event: wl_pointer::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_pointer::Event::Motion {
                    surface_x,
                    surface_y,
                    ..
                } => println!("{{\"event\":\"motion\",\"x\":{surface_x},\"y\":{surface_y}}}"),
                wl_pointer::Event::Button { button, state, .. } => println!(
                    "{{\"event\":\"button\",\"code\":{button},\"state\":{}}}",
                    u32::from(state)
                ),
                _ => {}
            }
        }
    }
    delegate_noop!(Check: ignore wl_compositor::WlCompositor);
    delegate_noop!(Check: ignore wl_shm::WlShm);
    delegate_noop!(Check: ignore wl_shm_pool::WlShmPool);
    delegate_noop!(Check: ignore wl_buffer::WlBuffer);
    delegate_noop!(Check: ignore wl_surface::WlSurface);
    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let conn = Connection::connect_to_env()?;
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        let mut state = Check {
            size: (640, 400),
            limit: std::env::args().nth(1).unwrap_or("600".into()).parse()?,
            ..Default::default()
        };
        if state.limit == 0 {
            return Err("el límite de cuadros debe ser positivo".into());
        }
        queue.roundtrip(&mut state)?;
        let surface = state
            .compositor
            .as_ref()
            .ok_or("falta wl_compositor")?
            .create_surface(&qh, ());
        let xdg = state
            .wm
            .as_ref()
            .ok_or("falta xdg_wm_base")?
            .get_xdg_surface(&surface, &qh, ());
        let top = xdg.get_toplevel(&qh, ());
        top.set_title("CairnOS Wayland check".into());
        top.set_app_id("org.cairnos.WaylandCheck".into());
        state.resize_buffers(640, 400, &qh);
        state.surface = Some(surface.clone());
        surface.commit();
        while !state.done {
            queue.blocking_dispatch(&mut state)?;
        }
        println!("{{\"event\":\"complete\",\"frames\":{}}}", state.frames);
        top.destroy();
        xdg.destroy();
        surface.destroy();
        conn.flush()?;
        Ok(())
    }
}
#[cfg(all(target_os = "linux", feature = "font-check"))]
mod fonts;
#[cfg(target_os = "linux")]
mod game;
#[cfg(target_os = "linux")]
mod pad;
fn main() {
    #[cfg(target_os = "linux")]
    if let Some(kind @ ("--pad" | "--touchpad" | "--xbox" | "--pad-log")) = std::env::args().nth(1).as_deref() {
        let args: Vec<String> = std::env::args().skip(2).collect();
        let done = match kind {
            "--pad" => pad::run(&args),
            "--touchpad" => pad::touchpad(&args),
            "--xbox" => pad::xbox(),
            _ => pad::log(args.first().map_or("", |a| a)),
        };
        if let Err(error) = done {
            eprintln!("cairn-wayland-check: {error}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some("--game") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        if let Err(error) = game::run(&args) {
            eprintln!("cairn-wayland-check: {error}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    if let Err(error) = {
        #[cfg(feature = "font-check")]
        if std::env::args().nth(1).as_deref() == Some("--fonts") {
            fonts::run()
        } else {
            client::run()
        }
        #[cfg(not(feature = "font-check"))]
        client::run()
    } {
        eprintln!("cairn-wayland-check: {error}");
        std::process::exit(1);
    }
    #[cfg(not(target_os = "linux"))]
    {
        eprintln!("El cliente requiere Linux");
        std::process::exit(1);
    }
}
