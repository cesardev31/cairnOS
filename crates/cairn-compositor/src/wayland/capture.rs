//! Captura de ventanas y de la pantalla con protocolos estándar:
//!
//! - `ext-foreign-toplevel-list-v1` publica cada ventana con un identificador;
//! - `ext-foreign-toplevel-image-capture-source-v1` convierte ese identificador
//!   en una fuente de captura;
//! - `ext-output-image-capture-source-v1` hace lo mismo con una salida;
//! - `ext-image-copy-capture-v1` copia el contenido a un búfer `wl_shm` del
//!   cliente: el dock lo usa para sus miniaturas y `cairn-screencast` para
//!   compartir pantalla.
//!
//! Solo se ofrece `wl_shm` (ARGB8888/XRGB8888). El primer cuadro de una sesión
//! se entrega enseguida; los siguientes esperan a que la pantalla cambie, así
//! que compartir una pantalla quieta no cuesta nada. El cursor se pinta si la
//! sesión lo pide (`paint_cursors`); una sesión de solo cursor se detiene al crearse.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::ext::foreign_toplevel_list::v1::server::{
    ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
};
use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::{
    ext_foreign_toplevel_image_capture_source_manager_v1::{
        self as source_manager, ExtForeignToplevelImageCaptureSourceManagerV1 as SourceManager,
    },
    ext_output_image_capture_source_manager_v1::{
        self as output_manager, ExtOutputImageCaptureSourceManagerV1 as OutputManager,
    },
    ext_image_capture_source_v1::{self as source, ExtImageCaptureSourceV1 as Source},
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::{
    ext_image_copy_capture_cursor_session_v1::{
        self as cursor_session, ExtImageCopyCaptureCursorSessionV1 as CursorSession,
    },
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame},
    ext_image_copy_capture_manager_v1::{self as manager, ExtImageCopyCaptureManagerV1 as Manager},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1 as Session},
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{IsAlive, Logical, Rectangle, Size};
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState,
};

use super::CairnState;

pub struct Capture {
    pub list: ForeignToplevelListState,
    /// Ventana y su anuncio en la lista.
    pub handles: Vec<(Window, ForeignToplevelHandle)>,
    /// Capturas pedidas; el backend las atiende tras componer el cuadro.
    pub pending: Vec<PendingFrame>,
    /// Número del último cuadro con cambios; empieza en 1.
    pub scene: u64,
}

/// Qué se captura.
#[derive(Clone)]
pub enum Target {
    Window(Window),
    /// Parte del escritorio que muestra una pantalla añadida; `None`, la principal.
    Output(Option<Rectangle<i32, Logical>>),
}

pub struct PendingFrame {
    pub frame: Frame,
    pub target: Target,
    pub buffer: WlBuffer,
    pub cursor: bool,
    /// Último cuadro de la escena que ya tiene el cliente (0: ninguno).
    pub seen: Arc<AtomicU64>,
}

impl Capture {
    pub fn new(display: &DisplayHandle) -> Self {
        display.create_global::<CairnState, SourceManager, ()>(1, ());
        display.create_global::<CairnState, OutputManager, ()>(1, ());
        display.create_global::<CairnState, Manager, ()>(1, ());
        Self {
            list: ForeignToplevelListState::new::<CairnState>(display),
            handles: Vec::new(),
            pending: Vec::new(),
            scene: 1,
        }
    }

    fn window(&self, identifier: Option<&str>) -> Option<Window> {
        let identifier = identifier?;
        self.handles
            .iter()
            .find(|(window, handle)| window.alive() && handle.identifier() == identifier)
            .map(|(window, _)| window.clone())
    }

    /// Identificador `ext` de una ventana anunciada.
    pub fn identifier(&self, window: &Window) -> Option<String> {
        self.handles.iter().find(|(w, _)| w == window).map(|(_, handle)| handle.identifier())
    }

    /// Ventanas anunciadas, en el orden en que las ve un cliente.
    pub fn windows(&self) -> Vec<Window> {
        self.handles.iter().map(|(window, _)| window.clone()).collect()
    }

    /// Anuncia ventanas nuevas, actualiza títulos y retira las cerradas.
    /// `windows` lleva `(ventana, título, app_id)`.
    pub fn sync(&mut self, windows: &[(Window, String, String)]) {
        let mut handles = std::mem::take(&mut self.handles);
        handles.retain(|(window, handle)| {
            let keep = windows.iter().any(|(w, _, _)| w == window);
            if !keep {
                self.list.remove_toplevel(handle);
            }
            keep
        });
        for (window, title, app_id) in windows {
            match handles.iter().find(|(w, _)| w == window) {
                Some((_, handle)) => {
                    let mut changed = false;
                    if handle.title() != *title {
                        handle.send_title(title);
                        changed = true;
                    }
                    if handle.app_id() != *app_id {
                        handle.send_app_id(app_id);
                        changed = true;
                    }
                    if changed {
                        handle.send_done();
                    }
                }
                None => {
                    let handle = self
                        .list
                        .new_toplevel::<CairnState>(title.clone(), app_id.clone());
                    handles.push((window.clone(), handle));
                }
            }
        }
        self.handles = handles;
        self.list.cleanup_closed_handles();
    }
}

/// Tamaño que tendrá la captura de `window` (su geometría, sin el marco).
pub fn capture_size(window: &Window) -> Size<i32, Logical> {
    window.geometry().size
}

/// Fuente elegida por el cliente.
#[derive(Clone)]
pub enum SourceData {
    Window(Option<String>),
    Output(Option<WlOutput>),
}

impl CairnState {
    /// Objetivo actual de una fuente y su tamaño; `None` si ya no existe.
    fn capture_target(&self, source: &SourceData) -> Option<(Target, Size<i32, Logical>)> {
        match source {
            SourceData::Window(id) => {
                let window = self.capture.window(id.as_deref())?;
                let size = capture_size(&window);
                Some((Target::Window(window), size))
            }
            SourceData::Output(output) => Some(match self.requested_area(output.as_ref()) {
                Some(area) => (Target::Output(Some(area)), area.size),
                None => (Target::Output(None), self.output.current_mode()?.size.to_logical(1)),
            }),
        }
        .filter(|(_, size)| size.w > 0 && size.h > 0)
    }
}

pub struct SessionData {
    source: SourceData,
    size: Size<i32, Logical>,
    cursor: bool,
    seen: Arc<AtomicU64>,
}

pub struct FrameData {
    source: SourceData,
    size: Size<i32, Logical>,
    cursor: bool,
    seen: Arc<AtomicU64>,
    buffer: Mutex<Option<WlBuffer>>,
    captured: AtomicBool,
}

impl ForeignToplevelListHandler for CairnState {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.capture.list
    }
}
smithay::delegate_foreign_toplevel_list!(CairnState);

// `ExtForeignToplevelListV1` y su handle los atiende Smithay; se nombran para
// dejar claro que la lista es la del estándar.
#[allow(dead_code)]
type _List = (ExtForeignToplevelListV1, ExtForeignToplevelHandleV1);

impl GlobalDispatch<SourceManager, ()> for CairnState {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<SourceManager>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        init.init(resource, ());
    }
}

impl Dispatch<SourceManager, ()> for CairnState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &SourceManager,
        request: source_manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let source_manager::Request::CreateSource {
            source,
            toplevel_handle,
        } = request
        {
            let identifier = ForeignToplevelHandle::from_resource(&toplevel_handle)
                .filter(|handle| !handle.is_closed())
                .map(|handle| handle.identifier());
            init.init(source, SourceData::Window(identifier));
        }
    }
}

impl GlobalDispatch<OutputManager, ()> for CairnState {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<OutputManager>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        init.init(resource, ());
    }
}

impl Dispatch<OutputManager, ()> for CairnState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &OutputManager,
        request: output_manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let output_manager::Request::CreateSource { source, output } = request {
            init.init(source, SourceData::Output(Some(output)));
        }
    }
}

impl Dispatch<Source, SourceData> for CairnState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &Source,
        _: source::Request,
        _: &SourceData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<Manager, ()> for CairnState {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<Manager>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        init.init(resource, ());
    }
}

impl Dispatch<Manager, ()> for CairnState {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &Manager,
        request: manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match request {
            manager::Request::CreateSession {
                session,
                source,
                options,
            } => {
                let source = source.data::<SourceData>().cloned().unwrap_or(SourceData::Window(None));
                let size = state.capture_target(&source).map(|(_, size)| size);
                let cursor = options
                    .into_result()
                    .is_ok_and(|o| o.contains(manager::Options::PaintCursors));
                let session = init.init(
                    session,
                    SessionData {
                        source,
                        size: size.unwrap_or_default(),
                        cursor,
                        seen: Arc::default(),
                    },
                );
                let Some(size) = size else {
                    session.stopped();
                    return;
                };
                session.buffer_size(size.w as u32, size.h as u32);
                session.shm_format(wl_shm::Format::Argb8888);
                session.shm_format(wl_shm::Format::Xrgb8888);
                session.done();
            }
            manager::Request::CreatePointerCursorSession { session, .. } => {
                init.init(session, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<CursorSession, ()> for CairnState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &CursorSession,
        request: cursor_session::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let cursor_session::Request::GetCaptureSession { session } = request {
            let session = init.init(
                session,
                SessionData {
                    source: SourceData::Window(None),
                    size: Size::default(),
                    cursor: false,
                    seen: Arc::default(),
                },
            );
            session.stopped();
        }
    }
}

impl Dispatch<Session, SessionData> for CairnState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &Session,
        request: session::Request,
        data: &SessionData,
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let session::Request::CreateFrame { frame } = request {
            init.init(
                frame,
                FrameData {
                    source: data.source.clone(),
                    size: data.size,
                    cursor: data.cursor,
                    seen: data.seen.clone(),
                    buffer: Mutex::new(None),
                    captured: AtomicBool::new(false),
                },
            );
        }
    }
}

impl Dispatch<Frame, FrameData> for CairnState {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &Frame,
        request: frame::Request,
        data: &FrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            frame::Request::AttachBuffer { buffer } => {
                *data.buffer.lock().unwrap() = Some(buffer);
            }
            frame::Request::DamageBuffer {
                x,
                y,
                width,
                height,
            } => {
                if x < 0 || y < 0 || width <= 0 || height <= 0 {
                    resource.post_error(frame::Error::InvalidBufferDamage, "daño inválido");
                }
            }
            frame::Request::Capture => {
                if data.captured.swap(true, Ordering::SeqCst) {
                    resource.post_error(frame::Error::AlreadyCaptured, "captura repetida");
                    return;
                }
                let Some(buffer) = data.buffer.lock().unwrap().clone() else {
                    resource.post_error(frame::Error::NoBuffer, "falta el búfer");
                    return;
                };
                match state.capture_target(&data.source) {
                    Some((target, size)) if size == data.size => {
                        state.capture.pending.push(PendingFrame {
                            frame: resource.clone(),
                            target,
                            buffer,
                            cursor: data.cursor,
                            seen: data.seen.clone(),
                        });
                    }
                    // La fuente cambió de tamaño: el cliente debe crear otra sesión.
                    Some(_) => resource.failed(frame::FailureReason::BufferConstraints),
                    None => resource.failed(frame::FailureReason::Stopped),
                }
            }
            _ => {}
        }
    }
}
