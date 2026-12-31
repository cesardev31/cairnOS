//! Captura con `ext-image-copy-capture-v1` y envío del resultado.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use cairn_screencast::pod::{Pod, VIDEO_BGRA, VIDEO_BGRX};
use cairn_screencast::pw::{Direction, State as StreamState, Stream};
use memmap2::MmapMut;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self as toplevel, ExtForeignToplevelHandleV1 as Toplevel},
    ext_foreign_toplevel_list_v1::{self as toplevel_list, ExtForeignToplevelListV1 as ToplevelList},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as WindowSources,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source,
    ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as OutputSources,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Manager, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1 as Session},
};

/// Como mucho 30 cuadros por segundo.
const INTERVAL: Duration = Duration::from_millis(33);
/// Las ventanas del propio portal no se ofrecen.
const DIALOG_APP_ID: &str = "org.cairnos.Dialog";

#[derive(Default)]
struct Window {
    handle: Option<Toplevel>,
    identifier: String,
    app_id: String,
    title: String,
}

/// Una pantalla. La primera que anuncia el compositor es la principal.
#[derive(Default)]
struct Screen {
    output: Option<wl_output::WlOutput>,
    name: String,
    model: String,
    corner: (i32, i32),
    size: (i32, i32),
}

/// Las que se pueden compartir: la principal y las que amplían el escritorio. Las que la
/// repiten empiezan donde ella.
fn shared(screens: &[Screen]) -> impl Iterator<Item = (&Screen, String)> {
    screens.iter().enumerate().filter(|(i, s)| *i == 0 || s.corner != screens[0].corner).map(|(i, s)| {
        let size = format!("{} × {}", s.size.0, s.size.1);
        (s, if i == 0 { size } else { format!("{} · {size}", s.model) })
    })
}

#[derive(Default, PartialEq, Eq, Clone, Copy, Debug)]
enum Shot {
    #[default]
    Idle,
    Pending,
    Ready,
    /// La fuente cambió de tamaño.
    Resized,
    Failed,
}

#[derive(Default)]
struct Client {
    windows: Vec<Window>,
    screens: Vec<Screen>,
    size: [u32; 2],
    /// La sesión ya anunció su tamaño.
    ready: bool,
    stopped: bool,
    shot: Shot,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Client {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(Client: ignore wl_shm::WlShm);
delegate_noop!(Client: wl_shm_pool::WlShmPool);
delegate_noop!(Client: ignore wl_buffer::WlBuffer);
delegate_noop!(Client: WindowSources);
delegate_noop!(Client: OutputSources);
delegate_noop!(Client: Source);
delegate_noop!(Client: Manager);

impl Dispatch<wl_output::WlOutput, usize> for Client {
    fn event(c: &mut Self, _: &wl_output::WlOutput, event: wl_output::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let screen = &mut c.screens[*index];
        match event {
            wl_output::Event::Name { name } => screen.name = name,
            wl_output::Event::Geometry { x, y, model, .. } => (screen.corner, screen.model) = ((x, y), model),
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. } if flags.contains(wl_output::Mode::Current) => {
                screen.size = (width, height);
            }
            _ => {}
        }
    }
}

impl Dispatch<ToplevelList, ()> for Client {
    fn event(c: &mut Self, _: &ToplevelList, event: toplevel_list::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let toplevel_list::Event::Toplevel { toplevel } = event {
            c.windows.push(Window { handle: Some(toplevel), ..Default::default() });
        }
    }
    event_created_child!(Client, ToplevelList, [toplevel_list::EVT_TOPLEVEL_OPCODE => (Toplevel, ())]);
}

impl Dispatch<Toplevel, ()> for Client {
    fn event(c: &mut Self, handle: &Toplevel, event: toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if matches!(event, toplevel::Event::Closed) {
            c.windows.retain(|w| w.handle.as_ref() != Some(handle));
            return;
        }
        let Some(w) = c.windows.iter_mut().find(|w| w.handle.as_ref() == Some(handle)) else { return };
        match event {
            toplevel::Event::Identifier { identifier } => w.identifier = identifier,
            toplevel::Event::AppId { app_id } => w.app_id = app_id,
            toplevel::Event::Title { title } => w.title = title,
            _ => {}
        }
    }
}

impl Dispatch<Session, ()> for Client {
    fn event(c: &mut Self, _: &Session, event: session::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            session::Event::BufferSize { width, height } => c.size = [width, height],
            session::Event::Done => c.ready = true,
            session::Event::Stopped => c.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<Frame, ()> for Client {
    fn event(c: &mut Self, f: &Frame, event: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        c.shot = match event {
            frame::Event::Ready => Shot::Ready,
            frame::Event::Failed { reason: WEnum::Value(frame::FailureReason::BufferConstraints) } => Shot::Resized,
            frame::Event::Failed { reason: WEnum::Value(frame::FailureReason::Stopped) } => {
                c.stopped = true;
                Shot::Failed
            }
            frame::Event::Failed { .. } => Shot::Failed,
            _ => return,
        };
        f.destroy();
    }
}

struct Wayland {
    connection: Connection,
    queue: EventQueue<Client>,
    client: Client,
    shm: wl_shm::WlShm,
    manager: Manager,
    windows: WindowSources,
    outputs: OutputSources,
}

/// Sesión de captura con su búfer compartido.
struct Grab {
    session: Session,
    buffer: wl_buffer::WlBuffer,
    map: MmapMut,
    size: [u32; 2],
}

impl Drop for Grab {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.session.destroy();
    }
}

impl Wayland {
    fn connect() -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, queue) = registry_queue_init::<Client>(&connection).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let missing = |e: wayland_client::globals::BindError| format!("el compositor no ofrece la captura: {e}");
        let _list: ToplevelList = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let mut this = Self {
            shm: globals.bind(&qh, 1..=1, ()).map_err(missing)?,
            manager: globals.bind(&qh, 1..=1, ()).map_err(missing)?,
            windows: globals.bind(&qh, 1..=1, ()).map_err(missing)?,
            outputs: globals.bind(&qh, 1..=1, ()).map_err(missing)?,
            connection,
            queue,
            client: Client::default(),
        };
        let screens = globals.contents().with_list(|list| list.iter().filter(|g| g.interface == "wl_output" && g.version >= 4).map(|g| g.name).collect::<Vec<_>>());
        for (index, id) in screens.into_iter().enumerate() {
            let output = Some(globals.registry().bind(id, 4, &qh, index));
            this.client.screens.push(Screen { output, ..Default::default() });
        }
        // La segunda vuelta trae los datos de cada ventana.
        this.roundtrip()?;
        this.roundtrip()?;
        Ok(this)
    }

    fn roundtrip(&mut self) -> Result<(), String> {
        self.queue.roundtrip(&mut self.client).map(drop).map_err(|e| e.to_string())
    }

    fn source(&self, name: &str) -> Result<Source, String> {
        let qh = self.queue.handle();
        match name.split_once(':') {
            Some(("output", id)) => self
                .client
                .screens
                .iter()
                .find(|s| s.name == id)
                .and_then(|s| s.output.as_ref())
                .map(|output| self.outputs.create_source(output, &qh, ()))
                .ok_or_else(|| "esa pantalla ya no está".into()),
            Some(("window", id)) => self
                .client
                .windows
                .iter()
                .find(|w| w.identifier == id)
                .and_then(|w| w.handle.as_ref())
                .map(|h| self.windows.create_source(h, &qh, ()))
                .ok_or_else(|| "esa ventana ya no existe".into()),
            _ => Err(format!("fuente desconocida: {name}")),
        }
    }

    /// Abre una sesión; `None` si la fuente se cerró.
    fn grab(&mut self, source: &Source, cursor: bool) -> Result<Option<Grab>, String> {
        let qh = self.queue.handle();
        let options = if cursor { Options::PaintCursors } else { Options::empty() };
        (self.client.ready, self.client.stopped) = (false, false);
        let session = self.manager.create_session(source, options, &qh, ());
        while !self.client.ready && !self.client.stopped {
            self.queue.blocking_dispatch(&mut self.client).map_err(|e| e.to_string())?;
        }
        if self.client.stopped {
            session.destroy();
            return Ok(None);
        }
        let size = self.client.size;
        let bytes = size[0] as usize * size[1] as usize * 4;
        let file: File = memfd_create("cairn-screencast", MemfdFlags::CLOEXEC).map_err(|e| e.to_string())?.into();
        ftruncate(&file, bytes as u64).map_err(|e| e.to_string())?;
        let map = unsafe { MmapMut::map_mut(&file) }.map_err(|e| e.to_string())?;
        let pool = self.shm.create_pool(file.as_fd(), bytes as i32, &qh, ());
        // Sin alfa: lo transparente de una ventana queda sobre negro.
        let buffer = pool.create_buffer(0, size[0] as i32, size[1] as i32, size[0] as i32 * 4, wl_shm::Format::Xrgb8888, &qh, ());
        pool.destroy();
        Ok(Some(Grab { session, buffer, map, size }))
    }

    fn request(&mut self, grab: &Grab) {
        let frame = grab.session.create_frame(&self.queue.handle(), ());
        frame.attach_buffer(&grab.buffer);
        frame.damage_buffer(0, 0, grab.size[0] as i32, grab.size[1] as i32);
        frame.capture();
        self.client.shot = Shot::Pending;
    }
}

/// «Todavía no» no es un fallo en una conexión sin bloqueo.
fn ready(result: Result<(), WaylandError>) -> Result<(), String> {
    match result {
        Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
        other => other.map_err(|e| e.to_string()),
    }
}

/// Los títulos los escribe cada app: fuera saltos, tabuladores y controles.
fn clean(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

pub fn list() -> Result<(), String> {
    let w = Wayland::connect()?;
    for (screen, label) in shared(&w.client.screens) {
        println!("output:{}\t\t{}", screen.name, clean(&label));
    }
    for window in w.client.windows.iter().filter(|w| w.app_id != DIALOG_APP_ID && !w.identifier.is_empty()) {
        println!("window:{}\t{}\t{}", window.identifier, clean(&window.app_id), clean(&window.title));
    }
    Ok(())
}

pub fn shot(path: &str) -> Result<(), String> {
    let mut w = Wayland::connect()?;
    let source = w.source(&format!("output:{}", w.client.screens.first().map_or("", |s| &s.name)))?;
    let grab = w.grab(&source, false)?.ok_or("la pantalla no está disponible")?;
    w.request(&grab);
    while w.client.shot == Shot::Pending {
        w.queue.blocking_dispatch(&mut w.client).map_err(|e| e.to_string())?;
    }
    if w.client.shot != Shot::Ready {
        return Err("la captura falló".into());
    }
    let rgb: Vec<u8> = grab.map.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    let file = File::create_new(path).map_err(|e| format!("{path}: {e}"))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), grab.size[0], grab.size[1]);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut w| w.write_image_data(&rgb)).map_err(|e| format!("{path}: {e}"))
}

fn format(size: [u32; 2]) -> Pod {
    Pod::video(vec![VIDEO_BGRX, VIDEO_BGRA], size)
}

pub fn cast(name: &str, cursor: bool) -> Result<(), String> {
    let mut w = Wayland::connect()?;
    let source = w.source(name)?;
    let Some(mut grab) = w.grab(&source, cursor)? else { return Err("la fuente ya no existe".into()) };
    let properties = "{ media.class = Video/Source media.type = Video media.category = Capture media.role = Screen node.name = cairn-screencast node.description = \"Pantalla compartida\" }";
    let mut stream = Stream::new("cairn-screencast", properties, None, Direction::Source, format(grab.size))?;
    let stdin = std::io::stdin();
    let (mut announced, mut streaming) = (false, false);
    // Hay una imagen completa en `grab`, y si falta entregarla.
    let (mut filled, mut unsent) = (false, false);
    let mut last = Instant::now() - INTERVAL;
    loop {
        stream.clear_wake();
        let status = stream.status();
        if status.state == StreamState::Closed {
            return Err(status.error.unwrap_or_else(|| "PipeWire cerró el flujo".into()));
        }
        if let (false, Some(node)) = (announced, status.node) {
            println!("{node} {} {}", grab.size[0], grab.size[1]);
            std::io::stdout().flush().map_err(|e| e.to_string())?;
            announced = true;
        }
        // Quien acaba de conectarse recibe enseguida la última imagen,
        // aunque la pantalla esté quieta.
        let now_streaming = status.state == StreamState::Streaming;
        if now_streaming && !streaming {
            unsent = filled;
        }
        streaming = now_streaming;

        match w.client.shot {
            Shot::Ready => {
                (filled, unsent) = (true, true);
                w.client.shot = Shot::Idle;
            }
            Shot::Resized => {
                drop(grab);
                grab = match w.grab(&source, cursor)? {
                    Some(g) => g,
                    None => return Ok(()),
                };
                stream.set_format(&format(grab.size));
                (filled, unsent) = (false, false);
                w.client.shot = Shot::Idle;
            }
            Shot::Failed => w.client.shot = Shot::Idle,
            Shot::Idle | Shot::Pending => {}
        }
        if w.client.stopped {
            return Ok(());
        }
        if streaming && unsent {
            unsent = !stream.push(&grab.map, grab.size);
        }
        // Se espera lo que falte para el siguiente cuadro, o sin límite.
        let mut wait = None;
        if streaming && w.client.shot == Shot::Idle {
            let elapsed = last.elapsed();
            if elapsed >= INTERVAL && !unsent {
                w.request(&grab);
                last = Instant::now();
            } else {
                wait = Some(INTERVAL.saturating_sub(elapsed).max(Duration::from_millis(5)));
            }
        } else if streaming && unsent {
            wait = Some(Duration::from_millis(5));
        }

        // Si el compositor va atrasado, lo pendiente sale en la próxima vuelta.
        ready(w.connection.flush())?;
        if w.queue.dispatch_pending(&mut w.client).map_err(|e| e.to_string())? > 0 {
            continue;
        }
        let Some(guard) = w.queue.prepare_read() else { continue };
        let fd = guard.connection_fd();
        let mut fds = [
            PollFd::new(&fd, PollFlags::IN),
            PollFd::from_borrowed_fd(stream.wake_fd(), PollFlags::IN),
            PollFd::new(&stdin, PollFlags::IN),
        ];
        let timeout = wait.map(|d| rustix::time::Timespec { tv_sec: 0, tv_nsec: d.as_nanos() as _ });
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.to_string()),
        }
        let (wayland, closed) = (!fds[0].revents().is_empty(), fds[2].revents().intersects(PollFlags::HUP | PollFlags::ERR));
        if closed {
            return Ok(());
        }
        if wayland {
            ready(guard.read().map(drop))?;
            w.queue.dispatch_pending(&mut w.client).map_err(|e| e.to_string())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pantallas_que_se_pueden_compartir() {
        let screen = |model: &str, corner| Screen { model: model.into(), corner, size: (1920, 1080), ..Default::default() };
        let labels = |screens: &[Screen]| shared(screens).map(|(_, label)| label).collect::<Vec<_>>();
        assert_eq!(labels(&[screen("Panel", (0, 0)), screen("DELL", (1920, 0))]), ["1920 × 1080", "DELL · 1920 × 1080"]);
        assert_eq!(labels(&[screen("Panel", (0, 0)), screen("TV", (0, 0))]), ["1920 × 1080"], "la que repite la principal no sale");
    }
}
