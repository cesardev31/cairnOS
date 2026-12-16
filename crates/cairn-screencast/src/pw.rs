//! Flujos de PipeWire: `Stream` sirve para emitir y para recibir.
//!
//! PipeWire llama a los eventos desde su propio hilo, siempre con el cerrojo
//! del bucle tomado. Aquí solo anotan lo ocurrido y despiertan al hilo principal.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::fd::{AsFd, BorrowedFd, IntoRawFd, OwnedFd};
use std::ptr::{null, null_mut};
use std::sync::Mutex;

use rustix::event::{EventfdFlags, eventfd};

use crate::pod::{self, Pod};

#[repr(C)]
struct Opaque {
    _private: [u8; 0],
}

#[repr(C)]
struct Chunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

#[repr(C)]
struct Data {
    kind: u32,
    flags: u32,
    fd: i64,
    map_offset: u32,
    max_size: u32,
    data: *mut u8,
    chunk: *mut Chunk,
}

#[repr(C)]
struct Meta {
    kind: u32,
    size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct SpaBuffer {
    n_metas: u32,
    n_datas: u32,
    metas: *mut Meta,
    datas: *mut Data,
}

/// Solo se lee el principio; PipeWire reserva la estructura completa.
#[repr(C)]
struct Buffer {
    buffer: *mut SpaBuffer,
}

#[repr(C)]
struct Header {
    flags: u32,
    offset: u32,
    pts: i64,
    dts_offset: i64,
    seq: u64,
}

type Unused = Option<unsafe extern "C" fn()>;

#[repr(C)]
struct Events {
    version: u32,
    destroy: Unused,
    state_changed: Option<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    control_info: Unused,
    io_changed: Unused,
    param_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *const u8)>,
    add_buffer: Unused,
    remove_buffer: Unused,
    process: Option<unsafe extern "C" fn(*mut c_void)>,
    drained: Unused,
    command: Unused,
    trigger_done: Unused,
}

#[link(name = "pipewire-0.3")]
unsafe extern "C" {
    fn pw_init(argc: *mut c_int, argv: *mut *mut *mut c_char);
    fn pw_thread_loop_new(name: *const c_char, props: *const c_void) -> *mut Opaque;
    fn pw_thread_loop_destroy(l: *mut Opaque);
    fn pw_thread_loop_start(l: *mut Opaque) -> c_int;
    fn pw_thread_loop_stop(l: *mut Opaque);
    fn pw_thread_loop_lock(l: *mut Opaque);
    fn pw_thread_loop_unlock(l: *mut Opaque);
    fn pw_thread_loop_get_loop(l: *mut Opaque) -> *mut Opaque;
    fn pw_context_new(l: *mut Opaque, props: *mut Opaque, extra: usize) -> *mut Opaque;
    fn pw_context_destroy(c: *mut Opaque);
    fn pw_context_connect(c: *mut Opaque, props: *mut Opaque, extra: usize) -> *mut Opaque;
    fn pw_context_connect_fd(c: *mut Opaque, fd: c_int, props: *mut Opaque, extra: usize) -> *mut Opaque;
    fn pw_core_disconnect(c: *mut Opaque) -> c_int;
    fn pw_properties_new_string(text: *const c_char) -> *mut Opaque;
    fn pw_stream_new(core: *mut Opaque, name: *const c_char, props: *mut Opaque) -> *mut Opaque;
    fn pw_stream_destroy(s: *mut Opaque);
    fn pw_stream_add_listener(s: *mut Opaque, hook: *mut [usize; 6], events: *const Events, data: *mut c_void);
    fn pw_stream_connect(s: *mut Opaque, direction: c_int, target: u32, flags: u32, params: *const *const u8, n: u32) -> c_int;
    fn pw_stream_update_params(s: *mut Opaque, params: *const *const u8, n: u32) -> c_int;
    fn pw_stream_get_node_id(s: *mut Opaque) -> u32;
    fn pw_stream_dequeue_buffer(s: *mut Opaque) -> *mut Buffer;
    fn pw_stream_queue_buffer(s: *mut Opaque, b: *mut Buffer) -> c_int;
}

const ID_ANY: u32 = u32::MAX;
const AUTOCONNECT: u32 = 1 << 0;
const MAP_BUFFERS: u32 = 1 << 2;
const DRIVER: u32 = 1 << 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Conectando o negociando.
    Waiting,
    /// Publicado, sin nadie recibiendo.
    Ready,
    Streaming,
    Closed,
}

/// Situación del flujo, tal y como la ve el hilo principal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    pub node: Option<u32>,
    /// Tamaño de vídeo negociado.
    pub size: Option<[u32; 2]>,
    pub error: Option<String>,
}

/// Recibe (datos, bytes por fila) o rellena el búfer y devuelve los bytes escritos.
type Process = Box<dyn FnMut(&mut [u8], usize) -> usize + Send>;

struct Shared {
    stream: *mut Opaque,
    output: bool,
    /// Los formatos de vídeo deben responder con sus búferes.
    video: bool,
    status: Mutex<Status>,
    wake: OwnedFd,
    process: Mutex<Option<Process>>,
}

impl Shared {
    fn update(&self, change: impl FnOnce(&mut Status)) {
        if let Ok(mut status) = self.status.lock() {
            change(&mut status);
        }
        let _ = rustix::io::write(&self.wake, &1u64.to_ne_bytes());
    }
}

unsafe extern "C" fn state_changed(data: *mut c_void, _: c_int, new: c_int, error: *const c_char) {
    let shared = unsafe { &*data.cast::<Shared>() };
    let state = match new {
        -1 | 0 => State::Closed,
        1 => State::Waiting,
        2 => State::Ready,
        _ => State::Streaming,
    };
    let node = (new >= 2).then(|| unsafe { pw_stream_get_node_id(shared.stream) }).filter(|n| *n != ID_ANY);
    let error = (!error.is_null()).then(|| unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned());
    shared.update(|s| {
        s.state = state;
        s.node = node.or(s.node);
        s.error = error;
    });
}

unsafe extern "C" fn param_changed(data: *mut c_void, id: u32, param: *const u8) {
    let shared = unsafe { &*data.cast::<Shared>() };
    if id != pod::PARAM_FORMAT || !shared.video || param.is_null() {
        return;
    }
    let Some(size) = (unsafe { pod::video_size(param) }) else { return };
    let (buffers, header) = (Pod::buffers(size[0] as i32 * 4, size[1] as i32), Pod::header());
    let params = [buffers.as_ptr(), header.as_ptr()];
    unsafe { pw_stream_update_params(shared.stream, params.as_ptr(), 2) };
    shared.update(|s| s.size = Some(size));
}

unsafe extern "C" fn process(data: *mut c_void) {
    let shared = unsafe { &*data.cast::<Shared>() };
    let Ok(mut guard) = shared.process.lock() else { return };
    let Some(handler) = guard.as_mut() else { return };
    unsafe {
        let buffer = pw_stream_dequeue_buffer(shared.stream);
        if buffer.is_null() {
            return;
        }
        if let Some((data, chunk)) = first_data(buffer) {
            if shared.output {
                let space = std::slice::from_raw_parts_mut(data.data, data.max_size as usize);
                let written = handler(space, 0);
                *chunk = Chunk { offset: 0, size: written as u32, stride: 8, flags: 0 };
            } else {
                let offset = (chunk.offset as usize).min(data.max_size as usize);
                let len = (chunk.size as usize).min(data.max_size as usize - offset);
                let received = std::slice::from_raw_parts_mut(data.data.add(offset), len);
                handler(received, chunk.stride.max(0) as usize);
            }
        }
        pw_stream_queue_buffer(shared.stream, buffer);
    }
}

/// Primer plano de datos accesible de un búfer.
unsafe fn first_data<'a>(buffer: *mut Buffer) -> Option<(&'a mut Data, &'a mut Chunk)> {
    unsafe {
        let spa = (*buffer).buffer.as_ref()?;
        if spa.n_datas == 0 {
            return None;
        }
        let data = spa.datas.as_mut()?;
        let chunk = data.chunk.as_mut()?;
        (!data.data.is_null()).then_some((data, chunk))
    }
}

static EVENTS: Events = Events {
    version: 2,
    destroy: None,
    state_changed: Some(state_changed),
    control_info: None,
    io_changed: None,
    param_changed: Some(param_changed),
    add_buffer: None,
    remove_buffer: None,
    process: Some(process),
    drained: None,
    command: None,
    trigger_done: None,
};

pub enum Direction {
    /// Fuente que marca su propio ritmo: cada `push` es un cuadro.
    Source,
    /// Reproduce lo que escriba la función.
    Playback(Process),
    /// Recibe del nodo indicado.
    Receive(u32, Process),
}

pub struct Stream {
    thread: *mut Opaque,
    context: *mut Opaque,
    core: *mut Opaque,
    stream: *mut Opaque,
    shared: Box<Shared>,
    _hook: Box<[usize; 6]>,
    sequence: u64,
}

impl Stream {
    /// `remote` es una conexión ya abierta (la que entrega el portal).
    pub fn new(name: &str, properties: &str, remote: Option<OwnedFd>, direction: Direction, format: Pod) -> Result<Self, String> {
        let text = |s: &str| CString::new(s).map_err(|_| "texto con un byte nulo".to_string());
        let (name, properties) = (text(name)?, text(properties)?);
        let wake = eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC).map_err(|e| e.to_string())?;
        let (output, video, target, flags, handler) = match direction {
            Direction::Source => (true, true, ID_ANY, DRIVER | MAP_BUFFERS, None),
            Direction::Playback(f) => (true, false, ID_ANY, AUTOCONNECT | MAP_BUFFERS, Some(f)),
            Direction::Receive(node, f) => (false, true, node, AUTOCONNECT | MAP_BUFFERS, Some(f)),
        };
        let shared = Box::new(Shared {
            stream: null_mut(),
            output,
            video,
            status: Mutex::new(Status { state: State::Waiting, node: None, size: None, error: None }),
            wake,
            process: Mutex::new(handler),
        });
        // `Drop` libera lo que se haya llegado a crear si algo falla.
        let mut this = Self {
            thread: null_mut(),
            context: null_mut(),
            core: null_mut(),
            stream: null_mut(),
            shared,
            _hook: Box::new([0; 6]),
            sequence: 0,
        };
        unsafe {
            pw_init(null_mut(), null_mut());
            this.thread = check(pw_thread_loop_new(name.as_ptr(), null()), "el bucle")?;
            this.context = check(pw_context_new(pw_thread_loop_get_loop(this.thread), null_mut(), 0), "el contexto")?;
            this.core = match remote {
                Some(fd) => pw_context_connect_fd(this.context, fd.into_raw_fd(), null_mut(), 0),
                None => pw_context_connect(this.context, null_mut(), 0),
            };
            check(this.core, "la conexión")?;
            let properties = pw_properties_new_string(properties.as_ptr());
            this.stream = check(pw_stream_new(this.core, name.as_ptr(), properties), "el flujo")?;
            this.shared.stream = this.stream;
            let data: *const Shared = &*this.shared;
            pw_stream_add_listener(this.stream, &mut *this._hook, &EVENTS, data.cast_mut().cast());
            let params = [format.as_ptr()];
            let result = pw_stream_connect(this.stream, c_int::from(output), target, flags, params.as_ptr(), 1);
            if result < 0 || pw_thread_loop_start(this.thread) < 0 {
                return Err("PipeWire rechazó el flujo".into());
            }
        }
        Ok(this)
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().expect("estado del flujo").clone()
    }

    /// Descriptor que avisa de los cambios de estado.
    pub fn wake_fd(&self) -> BorrowedFd<'_> {
        self.shared.wake.as_fd()
    }

    pub fn clear_wake(&self) {
        let _ = rustix::io::read(&self.shared.wake, &mut [0u8; 8]);
    }

    /// Anuncia otro tamaño de imagen; quien recibe vuelve a negociar.
    pub fn set_format(&self, format: &Pod) {
        let params = [format.as_ptr()];
        unsafe {
            pw_thread_loop_lock(self.thread);
            pw_stream_update_params(self.stream, params.as_ptr(), 1);
            pw_thread_loop_unlock(self.thread);
        }
    }

    /// Entrega un cuadro de 4 bytes por píxel. `false` si no hay sitio todavía.
    pub fn push(&mut self, frame: &[u8], size: [u32; 2]) -> bool {
        unsafe {
            pw_thread_loop_lock(self.thread);
            let sent = self.push_locked(frame, size);
            pw_thread_loop_unlock(self.thread);
            sent
        }
    }

    unsafe fn push_locked(&mut self, frame: &[u8], size: [u32; 2]) -> bool {
        let status = self.status();
        if status.state != State::Streaming || status.size != Some(size) {
            return false;
        }
        unsafe {
            let buffer = pw_stream_dequeue_buffer(self.stream);
            if buffer.is_null() {
                return false;
            }
            let mut sent = false;
            if let Some((data, chunk)) = first_data(buffer) {
                // Tras renegociar puede quedar algún búfer del tamaño anterior.
                sent = data.max_size as usize >= frame.len();
                let len = if sent { frame.len() } else { 0 };
                std::ptr::copy_nonoverlapping(frame.as_ptr(), data.data, len);
                *chunk = Chunk { offset: 0, size: len as u32, stride: size[0] as i32 * 4, flags: 0 };
            }
            let spa = &*(*buffer).buffer;
            for i in 0..spa.n_metas as usize {
                let meta = &*spa.metas.add(i);
                if meta.kind == 1 && meta.size as usize >= size_of::<Header>() && !meta.data.is_null() {
                    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
                    let pts = now.tv_sec * 1_000_000_000 + now.tv_nsec;
                    let flags = if sent { 0 } else { 1 << 1 }; // dañado
                    *meta.data.cast::<Header>() = Header { flags, offset: 0, pts, dts_offset: 0, seq: self.sequence };
                }
            }
            self.sequence += 1;
            // Al marcar el ritmo, encolar despierta a quien recibe.
            pw_stream_queue_buffer(self.stream, buffer);
            sent
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            if !self.thread.is_null() {
                pw_thread_loop_stop(self.thread);
            }
            if !self.stream.is_null() {
                pw_stream_destroy(self.stream);
            }
            if !self.core.is_null() {
                pw_core_disconnect(self.core);
            }
            if !self.context.is_null() {
                pw_context_destroy(self.context);
            }
            if !self.thread.is_null() {
                pw_thread_loop_destroy(self.thread);
            }
        }
    }
}

fn check(pointer: *mut Opaque, what: &str) -> Result<*mut Opaque, String> {
    if pointer.is_null() {
        return Err(format!("PipeWire no pudo crear {what}: {}", std::io::Error::last_os_error()));
    }
    Ok(pointer)
}
