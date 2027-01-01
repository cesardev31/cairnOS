//! Se porta como un juego: `--game APP_ID [fullscreen] [maximized] [own-header] [clingy] [every=MS]`. Clic izquierdo retiene el ratón y
//! lo suelta; el derecho lo confina a la ventana; la tecla C esconde el cursor y lo vuelve a
//! sacar como Xwayland: solo si el compositor avisó de que el anterior ya se vio. Con `every`
//! entrega una imagen nueva cada tantos milisegundos; si no, solo la primera. Con `clingy`
//! pide volver delante en cuanto pierde el teclado, como hacen algunos juegos por el puente
//! de X11: con un permiso de activación propio y pidiendo otra vez la pantalla completa.
use std::os::fd::AsFd;

use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self as token, XdgActivationTokenV1},
    xdg_activation_v1::XdgActivationV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_confined_pointer_v1::{self as confined, ZwpConfinedPointerV1},
    zwp_locked_pointer_v1::{self as locked, ZwpLockedPointerV1},
    zwp_pointer_constraints_v1::{Lifetime, ZwpPointerConstraintsV1},
};
use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1,
    zwp_relative_pointer_v1::{self as relative, ZwpRelativePointerV1},
};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
    zxdg_toplevel_decoration_v1::{self as decoration, ZxdgToplevelDecorationV1},
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
const KEY_C: u32 = 46;

#[derive(Default)]
struct Game {
    compositor: Option<wl_compositor::WlCompositor>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    shm: Option<wl_shm::WlShm>,
    constraints: Option<ZwpPointerConstraintsV1>,
    relative: Option<ZwpRelativePointerManagerV1>,
    decoration: Option<ZxdgDecorationManagerV1>,
    pointer: Option<wl_pointer::WlPointer>,
    surface: Option<wl_surface::WlSurface>,
    cursor: Option<(wl_surface::WlSurface, wl_buffer::WlBuffer)>,
    window: Option<wl_buffer::WlBuffer>,
    size: (i32, i32),
    enter: u32,
    /// El cursor puesto espera a que el compositor diga que se vio.
    cursor_waits: bool,
    lock: Option<ZwpLockedPointerV1>,
    confine: Option<ZwpConfinedPointerV1>,
    done: bool,
    activation: Option<XdgActivationV1>,
    top: Option<xdg_toplevel::XdgToplevel>,
    clingy: bool,
    stubborn: bool,
}

impl Game {
    fn solid(&self, w: i32, h: i32, colour: u32, qh: &QueueHandle<Self>) -> wl_buffer::WlBuffer {
        let bytes = w * h * 4;
        let fd = rustix::fs::memfd_create("cairn-wayland-check", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        rustix::fs::ftruncate(&fd, bytes as u64).unwrap();
        // SAFETY: la memoria es de este proceso y nadie más la cambia de tamaño.
        let mut memory = unsafe { memmap2::MmapOptions::new().len(bytes as usize).map_mut(&fd).unwrap() };
        memory.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&colour.to_ne_bytes()));
        let pool = self.shm.as_ref().unwrap().create_pool(fd.as_fd(), bytes, qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, qh, ());
        pool.destroy();
        buffer
    }

    fn show_cursor(&mut self, qh: &QueueHandle<Self>) {
        if self.cursor_waits {
            println!("cursor blocked");
            return;
        }
        let (surface, buffer) = self.cursor.as_ref().unwrap();
        self.pointer.as_ref().unwrap().set_cursor(self.enter, Some(surface), 0, 0);
        surface.attach(Some(buffer), 0, 0);
        surface.damage(0, 0, 24, 24);
        surface.frame(qh, true);
        surface.commit();
        self.cursor_waits = true;
        println!("cursor set");
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for Game {
    fn event(s: &mut Self, r: &wl_registry::WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let wl_registry::Event::Global { name, interface, version } = e else { return };
        match interface.as_str() {
            "wl_compositor" => s.compositor = Some(r.bind(name, version.min(4), qh, ())),
            "xdg_wm_base" => s.wm = Some(r.bind(name, version.min(2), qh, ())),
            "wl_shm" => s.shm = Some(r.bind(name, 1, qh, ())),
            "wl_seat" => drop(r.bind::<wl_seat::WlSeat, _, _>(name, version.min(5), qh, ())),
            "zwp_pointer_constraints_v1" => s.constraints = Some(r.bind(name, 1, qh, ())),
            "zwp_relative_pointer_manager_v1" => s.relative = Some(r.bind(name, 1, qh, ())),
            "zxdg_decoration_manager_v1" => s.decoration = Some(r.bind(name, 1, qh, ())),
            "xdg_activation_v1" => s.activation = Some(r.bind(name, 1, qh, ())),
            _ => {}
        }
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for Game {
    fn event(s: &mut Self, asked: &XdgActivationTokenV1, e: token::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let token::Event::Done { token } = e else { return };
        if let (Some(activation), Some(surface), Some(top)) = (&s.activation, &s.surface, &s.top) {
            activation.activate(token, surface);
            top.unset_fullscreen();
            top.set_fullscreen(None);
            println!("asked to come back");
        }
        asked.destroy();
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Game {
    fn event(s: &mut Self, seat: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = e {
            if caps.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
            if caps.contains(wl_seat::Capability::Pointer) && s.pointer.is_none() {
                let pointer = seat.get_pointer(qh, ());
                if let Some(manager) = &s.relative {
                    manager.get_relative_pointer(&pointer, qh, ());
                }
                s.pointer = Some(pointer);
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Game {
    fn event(s: &mut Self, pointer: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            wl_pointer::Event::Enter { serial, .. } => {
                println!("pointer enter");
                s.enter = serial;
                s.cursor_waits = false;
                s.show_cursor(qh);
            }
            wl_pointer::Event::Leave { .. } => println!("pointer leave"),
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => println!("motion {surface_x:.0} {surface_y:.0}"),
            wl_pointer::Event::Button { button, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => {
                let (Some(constraints), Some(surface)) = (&s.constraints, &s.surface) else {
                    return println!("constraints missing");
                };
                if button == LEFT {
                    match s.lock.take() {
                        Some(lock) => lock.destroy(),
                        None => s.lock = Some(constraints.lock_pointer(surface, pointer, None, Lifetime::Persistent, qh, ())),
                    }
                } else if button == RIGHT {
                    match s.confine.take() {
                        Some(confine) => confine.destroy(),
                        None => s.confine = Some(constraints.confine_pointer(surface, pointer, None, Lifetime::Persistent, qh, ())),
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for Game {
    fn event(_: &mut Self, _: &ZwpRelativePointerV1, e: relative::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let relative::Event::RelativeMotion { dx, dy, .. } = e {
            println!("relative {dx:.0} {dy:.0}");
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, ()> for Game {
    fn event(_: &mut Self, _: &ZwpLockedPointerV1, e: locked::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        println!("{}", if let locked::Event::Locked = e { "locked" } else { "unlocked" });
    }
}

impl Dispatch<ZwpConfinedPointerV1, ()> for Game {
    fn event(_: &mut Self, _: &ZwpConfinedPointerV1, e: confined::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        println!("{}", if let confined::Event::Confined = e { "confined" } else { "unconfined" });
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Game {
    fn event(s: &mut Self, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            wl_keyboard::Event::Enter { .. } => println!("keyboard enter"),
            wl_keyboard::Event::Leave { .. } => {
                println!("keyboard leave");
                if let (true, Some(activation), Some(surface)) = (s.clingy, &s.activation, &s.surface) {
                    let token = activation.get_activation_token(qh, ());
                    token.set_surface(surface);
                    token.commit();
                }
            }
            wl_keyboard::Event::Key { key: KEY_C, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => {
                s.pointer.as_ref().unwrap().set_cursor(s.enter, None, 0, 0);
                s.show_cursor(qh);
            }
            _ => {}
        }
    }
}

/// `true`: el aviso es del cursor.
impl Dispatch<wl_callback::WlCallback, bool> for Game {
    fn event(s: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, cursor: &bool, _: &Connection, _: &QueueHandle<Self>) {
        if *cursor {
            s.cursor_waits = false;
            println!("cursor seen");
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Game {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Game {
    fn event(s: &mut Self, _: &xdg_toplevel::XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            xdg_toplevel::Event::Close => s.done = !s.stubborn,
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 && (width, height) != s.size => {
                s.size = (width, height);
                s.window = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Game {
    fn event(s: &mut Self, xdg: &xdg_surface::XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let xdg_surface::Event::Configure { serial } = e else { return };
        xdg.ack_configure(serial);
        if s.window.is_none() {
            s.window = Some(s.solid(s.size.0, s.size.1, 0xff0d0f26, qh));
        }
        let surface = s.surface.as_ref().unwrap();
        surface.attach(s.window.as_ref(), 0, 0);
        surface.damage(0, 0, s.size.0, s.size.1);
        surface.commit();
    }
}

delegate_noop!(Game: ignore wl_compositor::WlCompositor);
delegate_noop!(Game: ignore XdgActivationV1);
delegate_noop!(Game: ignore wl_shm::WlShm);
delegate_noop!(Game: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Game: ignore wl_buffer::WlBuffer);
delegate_noop!(Game: ignore wl_surface::WlSurface);
delegate_noop!(Game: ignore ZwpPointerConstraintsV1);
delegate_noop!(Game: ignore ZwpRelativePointerManagerV1);
delegate_noop!(Game: ignore ZxdgDecorationManagerV1);

impl Dispatch<ZxdgToplevelDecorationV1, ()> for Game {
    fn event(_: &mut Self, _: &ZxdgToplevelDecorationV1, e: decoration::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let decoration::Event::Configure { mode: WEnum::Value(mode) } = e {
            println!("header {}", if mode == decoration::Mode::ClientSide { "own" } else { "cairn" });
        }
    }
}

pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let app = args.first().ok_or("falta el app_id")?;
    let conn = Connection::connect_to_env()?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut game = Game { size: (640, 400), ..Default::default() };
    queue.roundtrip(&mut game)?;
    let compositor = game.compositor.clone().ok_or("falta wl_compositor")?;
    let surface = compositor.create_surface(&qh, ());
    let xdg = game.wm.as_ref().ok_or("falta xdg_wm_base")?.get_xdg_surface(&surface, &qh, ());
    let top = xdg.get_toplevel(&qh, ());
    top.set_title(app.clone());
    top.set_app_id(app.clone());
    if args.iter().any(|a| a == "fullscreen") {
        top.set_fullscreen(None);
    }
    if args.iter().any(|a| a == "maximized") {
        top.set_maximized();
    }
    // Un aviso de Windows: pequeño, de tamaño fijo y sin decir de qué programa es.
    if args.iter().any(|a| a == "notice") {
        game.size = (354, 140);
        top.set_title("Error".into());
        top.set_min_size(354, 140);
        top.set_max_size(354, 140);
    }
    if args.iter().any(|a| a == "own-header") {
        let manager = game.decoration.as_ref().ok_or("falta xdg-decoration")?;
        manager.get_toplevel_decoration(&top, &qh, ()).set_mode(decoration::Mode::ClientSide);
    }
    game.cursor = Some((compositor.create_surface(&qh, ()), game.solid(24, 24, 0xffff2020, &qh)));
    game.surface = Some(surface.clone());
    game.top = Some(top);
    // No hace caso cuando se le pide que se cierre, como un juego congelado.
    game.stubborn = args.iter().any(|a| a == "stubborn");
    game.clingy = args.iter().any(|a| a == "clingy");
    surface.commit();
    let every = args.iter().find_map(|a| a.strip_prefix("every=")?.parse().ok()).map(std::time::Duration::from_millis);
    let mut next = std::time::Instant::now();
    while !game.done {
        let Some(every) = every else {
            queue.blocking_dispatch(&mut game)?;
            continue;
        };
        let now = std::time::Instant::now();
        if now >= next && game.window.is_some() {
            surface.attach(game.window.as_ref(), 0, 0);
            surface.damage(0, 0, game.size.0, game.size.1);
            surface.commit();
            next = (next + every).max(now);
        }
        queue.flush()?;
        if let Some(guard) = queue.prepare_read() {
            let wait = next.saturating_duration_since(std::time::Instant::now());
            let wait = rustix::event::Timespec { tv_sec: 0, tv_nsec: wait.as_nanos().clamp(500_000, 999_000_000) as _ };
            let fd = guard.connection_fd();
            if rustix::event::poll(&mut [rustix::event::PollFd::new(&fd, rustix::event::PollFlags::IN)], Some(&wait))? > 0 {
                guard.read()?;
            }
        }
        queue.dispatch_pending(&mut game)?;
    }
    Ok(())
}
