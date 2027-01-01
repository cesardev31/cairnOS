//! Estado Wayland del compositor basado en Smithay 0.7.0 (solo Linux).

pub mod animation;
pub mod background_effect;
pub mod capture;
mod close;
mod console;
pub mod clipboard;
pub mod cursor;
pub mod decoration;
pub mod displays;
mod focus;
mod gamepads;
mod gaming;
pub mod input;
mod lock;
mod restore;
pub mod stage;
mod keyboard;
mod pointer;
pub mod popup;
pub mod power;
pub mod resize;
pub mod tabs;
pub mod toplevel;
pub mod workspace;

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::sync::Arc;

use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::desktop::{LayerSurface, Space, Window, WindowSurfaceType, layer_map_for_output};
use smithay::input::keyboard::XkbConfig;
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, LoopSignal, PostAction};
use smithay::reexports::wayland_protocols::ext::workspace::v1::server::{
    ext_workspace_group_handle_v1::{
        self as workspace_group, ExtWorkspaceGroupHandleV1 as WorkspaceGroup,
    },
    ext_workspace_handle_v1::{self as workspace_handle, ExtWorkspaceHandleV1 as WorkspaceHandle},
    ext_workspace_manager_v1::{
        self as workspace_manager, ExtWorkspaceManagerV1 as WorkspaceManager,
    },
};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Dispatch, Display, DisplayHandle, GlobalDispatch, Resource,
};
use smithay::utils::{Clock, Logical, Monotonic, Point, Rectangle, Serial, Size};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, is_sync_subsurface,
    with_states,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::primary_selection::{PrimarySelectionState, PrimarySelectionHandler, set_primary_focus};
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use smithay::wayland::shell::wlr_layer::{
    Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData, WlrLayerShellHandler,
    WlrLayerShellState,
};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
    XdgToplevelSurfaceData,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::socket::ListeningSocketSource;
use smithay::{
    delegate_compositor, delegate_data_device, delegate_layer_shell, delegate_output,
    delegate_seat, delegate_shm, delegate_xdg_shell,
};

use crate::config::Config;
use crate::metrics::{FrameMetricsLogger, TARGET_FRAME_MS};
use crate::scene::WindowCascade;

/// Datos asociados a cada cliente Wayland conectado al socket.
#[derive(Default)]
pub struct CairnClientState {
    pub compositor_state: CompositorClientState,
}

impl ClientData for CairnClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

/// Una captura pedida: a dónde va, tras qué cuadro y de qué pantalla (`None`, la principal).
pub struct Shot {
    pub path: std::path::PathBuf,
    pub at: u64,
    pub area: Option<Rectangle<i32, Logical>>,
}

/// Estado principal del compositor Wayland de CairnOS.
pub struct CairnState {
    pub display_handle: DisplayHandle,
    pub loop_signal: LoopSignal,
    pub shutdown_requested: bool,
    pub allow_vt_switch: bool,
    pub requested_vt: Option<i32>,
    pub clock: Clock<Monotonic>,
    pub socket_name: OsString,

    pub compositor_state: CompositorState,
    pub dmabuf_state: smithay::wayland::dmabuf::DmabufState,
    pub imported_dmabufs: u64,
    pub dmabuf_imports: Vec<(
        smithay::backend::allocator::dmabuf::Dmabuf,
        smithay::wayland::dmabuf::ImportNotifier,
    )>,
    pub xdg_shell_state: XdgShellState,
    pub xdg_decoration_state: smithay::wayland::shell::xdg::decoration::XdgDecorationState,
    pub decorations: decoration::DecorationState,
    pub resize: Option<resize::Resize>,
    pub toplevels: toplevel::Toplevels,
    pub tabs: tabs::Tabs,
    /// Pregunta abierta antes de cerrar una Terminal.
    pub closing: Option<close::Question>,
    /// Espacios y asociación estable de cada ventana Wayland.
    pub workspaces: workspace::WorkspaceModel,
    pub workspace_windows: Vec<(u64, Window, Point<i32, Logical>)>,
    workspace_managers: Vec<WorkspaceManager>,
    workspace_groups: Vec<(WorkspaceManager, WorkspaceGroup)>,
    workspace_handles: Vec<(WorkspaceManager, WorkspaceHandle, String)>,
    /// Animaciones de ventana en curso (minimizar, restaurar, maximizar).
    pub animations: Vec<animation::WindowAnimation>,
    workspace_transition: Option<(std::time::Instant, f64)>,
    /// Lista de ventanas y capturas para las vistas previas del dock.
    pub capture: capture::Capture,
    layer_keyboard_restore: Option<WlSurface>,
    /// Última vez que la persona usó algo del escritorio (la caja de apps, un aviso).
    desktop_used: Option<std::time::Instant>,
    pub cursor_shape_state: smithay::wayland::cursor_shape::CursorShapeManagerState,
    pub cursors: cursor::Cursors,
    pub kde_decoration_state: smithay::wayland::shell::kde::decoration::KdeDecorationState,
    pub layer_shell_state: WlrLayerShellState,
    pub shm_state: ShmState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Self>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    /// Portapapeles para programas sin ventana (wl-copy, gestores, ayudantes
    /// como el de Orca): las dos versiones del protocolo data-control.
    pub ext_data_control_state: smithay::wayland::selection::ext_data_control::DataControlState,
    pub wlr_data_control_state: smithay::wayland::selection::wlr_data_control::DataControlState,
    /// Traer al frente la ventana de otro programa (un enlace abre el navegador).
    pub activation_state: smithay::wayland::xdg_activation::XdgActivationState,
    /// Copias de texto para el historial del escritorio.
    pub clipboard: clipboard::Clipboard,

    pub space: Space<Window>,
    pub popups: smithay::desktop::PopupManager,
    pub seat: Seat<Self>,
    pub output: Output,
    pub output_size: Size<i32, Logical>,
    /// Pantallas además de la principal (ver `displays`).
    pub extras: Vec<displays::Extra>,

    pub pointer_location: Point<f64, Logical>,
    /// Última posición de una tableta: de ella sale cuánto se movió.
    pub last_absolute: Option<Point<f64, Logical>>,
    pub cursor_status: CursorImageStatus,
    pub cursor_buffer: smithay::backend::renderer::element::solid::SolidColorBuffer,
    pub window_cascade: WindowCascade,
    pub metrics: FrameMetricsLogger,
    pub frame_intervals: FrameMetricsLogger,
    pub last_presented: Option<std::time::Instant>,
    pub presented_frames: u64,
    /// Cuadros sin daño en los que no se hizo page flip.
    pub idle_frames: u64,
    /// Teclados de las preferencias la última vez que se miraron.
    pub keyboards: Option<String>,
    /// Última vez que un programa, la entrada o un cuadro distinto dieron
    /// motivo para volver a componer.
    pub last_activity: std::time::Instant,
    pub frame_limit: Option<u64>,
    pub screenshot: std::cell::RefCell<Vec<Shot>>,
    /// Esquina de la pantalla congelada para el recorte: el escritorio lo abre ahí.
    pub snip_corner: Point<i32, Logical>,
    /// Apagar la pantalla, suspender, tapa y batería.
    pub power: power::Power,
    /// Paneles táctiles que entrega libinput; la tecla Fn del panel los apaga.
    #[cfg(feature = "backend-drm")]
    pub touchpads: Vec<smithay::reexports::input::Device>,
    /// Teclados conectados: reciben las luces (Bloq Mayús, Bloq Num).
    pub keyboard_devices: Vec<smithay::reexports::input::Device>,
    pub leds: smithay::input::keyboard::LedState,
    pub touchpad_off: bool,
    pub lock: lock::Lock,
    restore: restore::Restore,
    /// Acumulación del gesto de tres dedos (unidades de libinput).
    pub swipe: Option<(f64, f64)>,
    /// Alt + Tab en curso: al soltar Alt (o Super) se elige la ventana.
    pub switching: bool,
    pub gaming: gaming::Gaming,
    gamepads: gamepads::Gamepads,
    /// El modo consola, mientras dura.
    pub stage: Option<stage::Stage>,
    /// Lo que se pinta detrás de una ventana que no llena el escenario.
    pub black: smithay::backend::renderer::element::Id,
    pub veil: smithay::backend::renderer::element::Id,
    /// Desde cuándo está pulsado el botón central del mando.
    guide_held: Option<std::time::Instant>,
    /// Conector de la principal: los programas la ven con otro nombre.
    pub connector: String,
    timers: LoopHandle<'static, Self>,
    /// Última vez que la persona tocó algo, también un mando.
    last_use: std::time::Instant,
    /// Ejes (horizontal, vertical) que se mueven en el desplazamiento con
    /// los dedos en curso: al levantarlos solo se paran esos.
    pub finger_scroll: [bool; 2],
}

impl CairnState {
    pub fn new(
        display: &mut Display<Self>,
        loop_handle: &LoopHandle<'static, Self>,
        loop_signal: LoopSignal,
        config: &Config,
        backend_label: &str,
    ) -> Result<Self, String> {
        let dh = display.handle();

        let compositor_state = CompositorState::new::<Self>(&dh);
        // Recorte y escalado de superficies: lo exige el puente de las apps X11. El
        // objeto global vive en el `Display`; no hace falta guardar su estado.
        smithay::wayland::viewporter::ViewporterState::new::<Self>(&dh);
        // Opacidad por superficie: el fundido de la caja de apps con su vidrio.
        smithay::wayland::alpha_modifier::AlphaModifierState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let cursor_shape_state =
            smithay::wayland::cursor_shape::CursorShapeManagerState::new::<Self>(&dh);
        let kde_decoration_state =
            smithay::wayland::shell::kde::decoration::KdeDecorationState::new::<Self>(
                &dh,
                smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration_manager::Mode::Server,
            );
        let xdg_decoration_state =
            smithay::wayland::shell::xdg::decoration::XdgDecorationState::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        dh.create_global::<Self, wayland_protocols::ext::background_effect::v1::server::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1, _>(1, ());
        let capture = capture::Capture::new(&dh);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        let ext_data_control_state = smithay::wayland::selection::ext_data_control::DataControlState::new::<Self, _>(
            &dh,
            Some(&primary_selection_state),
            |_| true,
        );
        let wlr_data_control_state = smithay::wayland::selection::wlr_data_control::DataControlState::new::<Self, _>(
            &dh,
            Some(&primary_selection_state),
            |_| true,
        );
        let activation_state = smithay::wayland::xdg_activation::XdgActivationState::new::<Self>(&dh);
        // Vídeos y juegos piden mantener la pantalla encendida.
        smithay::wayland::idle_inhibit::IdleInhibitManagerState::new::<Self>(&dh);
        // Los juegos retienen el ratón y leen su movimiento (ver `pointer`).
        smithay::wayland::pointer_constraints::PointerConstraintsState::new::<Self>(&dh);
        smithay::wayland::relative_pointer::RelativePointerManagerState::new::<Self>(&dh);
        let mut seat_state = SeatState::new();

        let mut seat = seat_state.new_wl_seat(&dh, "seat0");
        let (layout, variant) = cairn_shell::keyboards::xkb(&config.xkb_layout);
        let xkb = XkbConfig {
            layout: &layout,
            variant: &variant,
            ..XkbConfig::default()
        };
        if let Err(err) = seat.add_keyboard(xkb, 250, 25) {
            // Una distribución desconocida no puede dejar a nadie sin sesión.
            eprintln!("cairn-compositor: teclado {:?}: {err}; se usa el de omisión", config.xkb_layout);
            seat.add_keyboard(XkbConfig::default(), 250, 25)
                .map_err(|err| format!("error inicializando teclado XKB: {err}"))?;
        }
        let timer = smithay::reexports::calloop::timer::Timer::from_duration(keyboard::POLL);
        loop_handle
            .insert_source(timer, |_, _, state| {
                state.reload_keyboards();
                smithay::reexports::calloop::timer::TimeoutAction::ToDuration(keyboard::POLL)
            })
            .map_err(|err| format!("no se pudo vigilar el teclado elegido: {err}"))?;
        console::watch(&loop_handle)?;
        seat.add_pointer();

        let output = Output::new(
            String::from("cairn-output-0"),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: String::from("CairnOS"),
                model: backend_label.to_owned(),
            },
        );
        let mode = Mode {
            size: (config.output_width, config.output_height).into(),
            refresh: config.refresh_mhz,
        };
        output.change_current_state(Some(mode), None, None, Some((0, 0).into()));
        output.set_preferred(mode);
        let _global = output.create_global::<Self>(&dh);
        dh.create_global::<Self, smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, _>(toplevel::VERSION, ());
        dh.create_global::<Self, WorkspaceManager, _>(1, ());

        let mut space = Space::default();
        space.map_output(&output, (0, 0));

        let listening_socket = match config.socket_name.as_deref() {
            Some(name) => ListeningSocketSource::with_name(name),
            None => ListeningSocketSource::new_auto(),
        }
        .map_err(|err| format!("no se pudo crear el socket Wayland: {err}"))?;

        let socket_name = listening_socket.socket_name().to_os_string();
        loop_handle
            .insert_source(listening_socket, |client_stream, _, state| {
                if let Err(err) = state
                    .display_handle
                    .insert_client(client_stream, Arc::new(CairnClientState::default()))
                {
                    eprintln!("cairn-compositor: error aceptando cliente Wayland: {err}");
                }
            })
            .map_err(|err| format!("no se pudo registrar el socket Wayland en calloop: {err}"))?;

        // Sin este canal el servicio de energía no puede confirmar el bloqueo y
        // cancela la suspensión: es lo seguro, así que no impide arrancar.
        if backend_label == "drm"
            && let Err(error) = lock::install_power_listener(loop_handle)
        {
            eprintln!("{{\"lock\":\"power-listener\",\"error\":{error:?}}}");
        }
        if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            let path = std::path::PathBuf::from(runtime).join("cairn-workspaces.sock");
            if std::os::unix::net::UnixStream::connect(&path).is_err() {
                let _ = std::fs::remove_file(&path);
            }
            let listener = UnixListener::bind(&path)
                .map_err(|e| format!("no se pudo crear el control privado de espacios: {e}"))?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(
                |e| format!("no se pudieron fijar permisos del control de espacios: {e}"),
            )?;
            listener.set_nonblocking(true).map_err(|e| e.to_string())?;
            let workspace_loop = loop_handle.clone();
            loop_handle
                .insert_source(
                    Generic::new(
                        listener,
                        Interest::READ,
                        smithay::reexports::calloop::Mode::Level,
                    ),
                    move |_, listener, _| {
                        loop {
                            match listener.accept() {
                                Ok((stream, _)) => {
                                    if let Err(error) = stream.set_nonblocking(true) {
                                        eprintln!("cairn-compositor: socket de espacios no bloqueante: {error}");
                                        continue;
                                    }
                                    let mut request = workspace::ControlLine::default();
                                    let result = workspace_loop.insert_source(
                                        Generic::new(
                                            stream,
                                            Interest::READ,
                                            smithay::reexports::calloop::Mode::Level,
                                        ),
                                        move |_, stream, state| {
                                            // `Generic` protege el fd de `Drop`; el stream se
                                            // mantiene vivo hasta retirar esta fuente.
                                            let stream = unsafe { stream.get_mut() };
                                            match workspace::pump_control(stream, &mut request) {
                                                workspace::ControlPump::Pending => Ok(PostAction::Continue),
                                                workspace::ControlPump::Closed => Ok(PostAction::Remove),
                                                workspace::ControlPump::Line(command) => {
                                                    state.wake();
                                                    if command == "lock-ready" {
                                                        state.lock_session();
                                                        state.lock.relock();
                                                        if let Ok(waiter) = stream.try_clone() { state.lock.wait_ready(waiter); }
                                                    } else {
                                                        let response = state.workspace_control(&command);
                                                        workspace::reply_control(stream, response.as_bytes());
                                                    }
                                                    Ok(PostAction::Remove)
                                                }
                                            }
                                        },
                                    );
                                    if let Err(error) = result {
                                        eprintln!("cairn-compositor: no se pudo registrar cliente del control de espacios: {error}");
                                    }
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                                Err(e) => {
                                    eprintln!(
                                        "cairn-compositor: error del control de espacios: {e}"
                                    );
                                    break;
                                }
                            }
                        }
                        Ok(PostAction::Continue)
                    },
                )
                .map_err(|e| format!("no se pudo registrar el control de espacios: {e}"))?;
        }

        let display_source = Generic::new(
            display
                .backend()
                .poll_fd()
                .try_clone_to_owned()
                .map_err(|err| {
                    format!("no se pudo clonar el descriptor de poll de Wayland: {err}")
                })?,
            Interest::READ,
            smithay::reexports::calloop::Mode::Level,
        );
        loop_handle
            .insert_source(display_source, |_, _, state| {
                if let Err(err) = state.display_handle.flush_clients() {
                    eprintln!("cairn-compositor: error vaciando buffers de clientes: {err}");
                }
                Ok(PostAction::Continue)
            })
            .map_err(|err| format!("no se pudo registrar el display en calloop: {err}"))?;

        let metrics = FrameMetricsLogger::new(
            backend_label,
            config.metrics_window,
            config.frame_log_every,
            TARGET_FRAME_MS,
            config.frame_log_path.as_deref(),
        )
        .map_err(|err| format!("no se pudo abrir el registro de tiempos de cuadro: {err}"))?;

        Ok(Self {
            display_handle: dh,
            loop_signal,
            shutdown_requested: false,
            // Cambiar de sesión pasa por la pantalla de inicio (`cairn-login`): con
            // Ctrl+Alt+Fn se llegaría a la sesión abierta de otra persona.
            allow_vt_switch: backend_label == "drm" && std::env::var_os("CAIRN_VT_SWITCH").is_some(),
            requested_vt: None,
            clock: Clock::new(),
            socket_name,
            compositor_state,
            dmabuf_state: smithay::wayland::dmabuf::DmabufState::new(),
            dmabuf_imports: Vec::new(),
            imported_dmabufs: 0,
            xdg_shell_state,
            xdg_decoration_state,
            decorations: decoration::DecorationState::default(),
            resize: None,
            toplevels: toplevel::Toplevels::default(),
            tabs: tabs::Tabs::default(),
            closing: None,
            workspaces: workspace::WorkspaceModel::default(),
            workspace_windows: Vec::new(),
            workspace_managers: Vec::new(),
            workspace_groups: Vec::new(),
            workspace_handles: Vec::new(),
            animations: Vec::new(),
            workspace_transition: None,
            capture,
            layer_keyboard_restore: None,
            desktop_used: None,
            cursor_shape_state,
            cursors: cursor::Cursors::from_env(),
            kde_decoration_state,
            layer_shell_state,
            shm_state,
            output_manager_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            ext_data_control_state,
            wlr_data_control_state,
            activation_state,
            clipboard: Default::default(),
            space,
            popups: smithay::desktop::PopupManager::default(),
            seat,
            output,
            output_size: (config.output_width, config.output_height).into(),
            extras: Vec::new(),
            pointer_location: (
                config.output_width as f64 / 2.0,
                config.output_height as f64 / 2.0,
            )
                .into(),
            last_absolute: None,
            cursor_status: CursorImageStatus::default_named(),
            cursor_buffer: smithay::backend::renderer::element::solid::SolidColorBuffer::new(
                (10, 16),
                [1.0, 1.0, 1.0, 1.0],
            ),
            window_cascade: WindowCascade::default(),
            metrics,
            frame_intervals: FrameMetricsLogger::new(
                format!("{backend_label}-interval"),
                config.metrics_window,
                config.frame_log_every,
                TARGET_FRAME_MS,
                config.frame_log_path.as_deref(),
            )
            .map_err(|e| e.to_string())?,
            last_presented: None,
            presented_frames: 0,
            idle_frames: 0,
            keyboards: cairn_shell::preferences::load().map(|p| p.keyboard),
            last_activity: std::time::Instant::now(),
            frame_limit: config.frame_limit,
            screenshot: std::cell::RefCell::new(config.screenshot.iter().map(|(path, at)| Shot { path: path.clone(), at: *at, area: None }).collect()),
            snip_corner: Point::default(),
            power: power::Power::default(),
            #[cfg(feature = "backend-drm")]
            touchpads: Vec::new(),
            keyboard_devices: Vec::new(),
            leds: Default::default(),
            touchpad_off: false,
            lock: lock::Lock::default(),
            restore: restore::Restore::new(),
            swipe: None,
            switching: false,
            gaming: Default::default(),
            gamepads: Default::default(),
            stage: None,
            black: smithay::backend::renderer::element::Id::new(),
            veil: smithay::backend::renderer::element::Id::new(),
            guide_held: None,
            connector: String::new(),
            timers: loop_handle.clone(),
            last_use: std::time::Instant::now(),
            finger_scroll: [false; 2],
        })
    }

    /// Se invoca tras submit anidado o page flip confirmado en DRM.
    pub fn presented(&mut self) -> Result<(), String> {
        let now = std::time::Instant::now();
        if let Some(previous) = self.last_presented.replace(now) {
            self.frame_intervals
                .record_duration_and_maybe_log(now.duration_since(previous))
                .map_err(|e| e.to_string())?;
        }
        self.presented_frames += 1;
        if self
            .frame_limit
            .is_some_and(|limit| self.presented_frames >= limit)
        {
            self.shutdown_requested = true;
        }
        Ok(())
    }

    /// Hay o pudo haber algo que cambiar en la pantalla.
    /// Impr Pant: guarda la pantalla en la que está el puntero como PNG en la carpeta
    /// de imágenes tras el próximo cuadro. Con la sesión bloqueada no captura.
    pub fn request_screenshot(&mut self) {
        if self.lock.active {
            return;
        }
        let Some(path) = cairn_shell::user_dirs::screenshot_path() else {
            eprintln!("{{\"screenshot\":\"sin carpeta de imágenes\"}}");
            return;
        };
        self.shoot(path);
        self.wake();
    }

    /// Super + Mayús + S: congela la pantalla en un PNG temporal para que el
    /// escritorio deje elegir una zona o una ventana (`cairn_shell::snip`).
    pub fn request_snip(&mut self) {
        if self.lock.active {
            return;
        }
        let Some(path) = cairn_shell::hotkeys::snip_path() else { return };
        let _ = std::fs::remove_file(&path);
        self.shoot(path);
        self.wake();
    }

    /// Captura la pantalla del puntero en el próximo cuadro.
    fn shoot(&mut self, path: std::path::PathBuf) {
        let area = self.area_at(self.pointer_location);
        self.snip_corner = area.loc;
        let area = (area != self.primary_area()).then_some(area);
        self.screenshot.borrow_mut().push(Shot { path, at: self.presented_frames + 1, area });
    }

    pub fn wake(&mut self) {
        self.last_activity = std::time::Instant::now();
    }

    /// Nada ha cambiado en varios cuadros seguidos: recomponer la escena daría
    /// lo mismo. Las pruebas que cuentan cuadros no descansan.
    pub fn resting(&self) -> bool {
        const HOLD: std::time::Duration = std::time::Duration::from_millis(100);
        self.frame_limit.is_none()
            && self.screenshot.borrow().is_empty()
            && self.last_activity.elapsed() > HOLD
    }

    /// Cuadro sin cambios en pantalla: no hubo page flip, pero cuenta para
    /// `--frames` y las capturas. No entra en las métricas de intervalo, y el
    /// siguiente cuadro real empieza una serie nueva.
    pub fn idle_frame(&mut self) {
        self.last_presented = None;
        self.idle_frames += 1;
        self.presented_frames += 1;
        if self
            .frame_limit
            .is_some_and(|limit| self.presented_frames >= limit)
        {
            self.shutdown_requested = true;
        }
    }

    /// Devuelve la superficie bajo el puntero y su origen lógico dentro del espacio.
    /// Orden de apilado: Overlay y Top tapan las ventanas; Bottom y Background quedan debajo.
    pub fn surface_under_pointer(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.surface_at(self.pointer_location)
    }

    pub fn surface_at(&self, point: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        if let Some(hit) = self
            .layer_surface_at(Layer::Overlay, point)
            .or_else(|| self.layer_surface_at(Layer::Top, point))
        {
            return Some(hit);
        }
        match self.window_under(point) {
            // Cabecera decorada: la gestiona el compositor, sin foco de cliente.
            Some((_, Some(_))) => return None,
            Some((window, None)) => {
                if let Some(location) = self.space.element_location(&window) {
                    let local = point - location.to_f64();
                    if let Some((surface, offset)) =
                        window.surface_under(local, WindowSurfaceType::ALL)
                    {
                        return Some((surface, (location + offset).to_f64()));
                    }
                }
            }
            None => {}
        }
        if let Some(under) = self.stage_under(point) {
            return under;
        }
        self.layer_surface_at(Layer::Bottom, point)
            .or_else(|| self.layer_surface_at(Layer::Background, point))
    }

    fn layer_surface_at(&self, layer: Layer, point: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        // De arriba abajo, la primera capa cuya región de entrada acepta el
        // punto. `layer_under` solo mira la geometría: una capa a pantalla
        // completa sin región de entrada (un menú cerrado) taparía a las demás.
        let (output, corner) = self
            .desktop_outputs()
            .into_iter()
            .find(|(output, corner)| {
                let size = output.current_mode().map_or(self.output_size, |m| m.size.to_logical(1));
                Rectangle::new(*corner, size).to_f64().contains(point)
            })
            .unwrap_or_else(|| (self.output.clone(), Point::default()));
        let map = layer_map_for_output(&output);
        map.layers_on(layer).rev().filter(|surface| !self.stage_hides(&output, surface)).find_map(|surface| {
            let origin = corner + map.layer_geometry(surface)?.loc;
            let (wl_surface, offset) = surface.surface_under(
                point - origin.to_f64(),
                WindowSurfaceType::ALL,
            )?;
            Some((wl_surface, (origin + offset).to_f64()))
        })
    }

    /// Indica si el puntero está sobre una capa que tapa las ventanas (dock, isla).
    pub fn pointer_over_top_layer(&self) -> bool {
        let point = self.pointer_location;
        self.layer_surface_at(Layer::Overlay, point).is_some() || self.layer_surface_at(Layer::Top, point).is_some()
    }

    /// Área útil para ventanas: la salida menos las zonas exclusivas de las capas.
    pub fn work_area(&self) -> smithay::utils::Rectangle<i32, Logical> {
        layer_map_for_output(&self.output).non_exclusive_zone()
    }

    /// Los diálogos del sistema salen centrados la primera vez que muestran
    /// contenido, no en la cascada de las apps.
    fn center_dialog(&mut self, window: &Window) {
        struct Centered;
        let size = window.geometry().size;
        if size.w <= 1 || size.h <= 1 || window.user_data().get::<Centered>().is_some() {
            return;
        }
        let Some(toplevel) = window.toplevel() else { return };
        let dialog = with_states(toplevel.wl_surface(), |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .is_some_and(|d| d.lock().unwrap().app_id.as_deref() == Some(cairn_shell::DIALOG_APP_ID))
        });
        window.user_data().insert_if_missing(|| Centered);
        if !dialog {
            return;
        }
        let area = self.opening_area();
        let x = area.loc.x + (area.size.w - size.w) / 2;
        let y = area.loc.y + (area.size.h - size.h + decoration_h()) / 2;
        let place = (x.max(area.loc.x), y.max(area.loc.y + decoration_h()));
        self.space.map_element(window.clone(), place, false);
    }

    /// Eleva una ventana y le asigna el foco del teclado.
    pub fn focus_window(&mut self, window: &Window, serial: Serial) {
        if self.lock.active { return; }
        focus::set_left(window, false);
        self.space.raise_element(window, true);
        // `raise_element` marca la activa y desactiva las demás solo en el estado
        // pendiente: hay que enviarlo. Sin esto, Chromium y Electron creen que su
        // ventana no tiene el foco y rechazan, por ejemplo, el botón de copiar.
        for other in self.space.elements() {
            if let Some(toplevel) = other.toplevel() {
                toplevel.send_pending_configure();
            }
        }
        if let Some(keyboard) = self.seat.get_keyboard()
            && let Some(toplevel) = window.toplevel()
        {
            keyboard.set_focus(self, Some(toplevel.wl_surface().clone()), serial);
        }
    }

    /// Cicla el foco hacia la siguiente ventana mapeada (`Super+Tab`).
    pub fn cycle_window_focus(&mut self, serial: Serial) {
        if let Some((window, _)) = self.toplevels.minimized.last().cloned() {
            self.person_chose(&window);
            self.restore_window(&window, true);
            return;
        }
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        if let Some(next) = windows.first() {
            self.person_chose(next);
            self.focus_window(next, serial);
        }
    }

    /// Envía el evento `frame` a todos los clientes tras presentar un cuadro.
    pub fn send_frame_callbacks(&self) {
        if self.lock.active { return; }
        let time = self.clock.now();
        for window in self.space.elements() {
            window.send_frame(
                &self.output,
                time,
                Some(std::time::Duration::ZERO),
                |_, _| Some(self.output.clone()),
            );
        }
        self.send_cursor_frame();
        for (output, _) in self.desktop_outputs() {
            for layer in layer_map_for_output(&output).layers().filter(|l| !self.stage_rests(l)) {
                layer.send_frame(&output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
            }
        }
    }
}
impl BufferHandler for CairnState {
    fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
}

impl ShmHandler for CairnState {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl OutputHandler for CairnState {}

impl CompositorHandler for CairnState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(
        &self,
        client: &'a smithay::reexports::wayland_server::Client,
    ) -> &'a CompositorClientState {
        &client
            .get_data::<CairnClientState>()
            .expect("CairnClientState debe estar adjunto al cliente")
            .compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        // Aceptar las imágenes las recoge: el medidor de juegos las cuenta antes.
        if !is_sync_subsurface(surface) {
            self.game_commit(surface, &pointer::root_of(surface));
        }
        on_commit_buffer_handler::<Self>(surface);
        background_effect::commit(surface);
        self.commit_layer(surface);
        self.popup_commit(surface);
        if !is_sync_subsurface(surface) {
            let root = pointer::root_of(surface);
            let window = self
                .space
                .elements()
                .chain(self.toplevels.minimized.iter().map(|(w, _)| w))
                .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &root))
                .cloned();
            if window.is_none()
                && let Some((_, window, _)) = self.workspace_windows.iter().find(|(_, w, _)| w.toplevel().is_some_and(|t| t.wl_surface() == &root))
            {
                // En otro escritorio o pestaña oculta: se sigue sabiendo su tamaño,
                // y con él aparece en el dock y se guarda para la próxima sesión.
                window.on_commit();
                log_window_mapped(window, surface);
            }
            if let Some(window) = window {
                window.on_commit();
                self.stage_image(&window);
                self.restore_window_placement(&window);
                self.center_dialog(&window);
                let initial_configure_sent = with_states(surface, |states| {
                    states
                        .data_map
                        .get::<XdgToplevelSurfaceData>()
                        .map(|data| data.lock().unwrap().initial_configure_sent)
                        .unwrap_or(false)
                });
                if !initial_configure_sent && let Some(toplevel) = window.toplevel() {
                    toplevel.send_configure();
                }
                if log_window_mapped(&window, surface) {
                    self.adopt_tab(&window);
                    if !self.tabs.hidden(&window) && self.stage_new(&window) {
                        return;
                    }
                    if window.user_data().get::<tabs::DeferredFocus>().is_some() {
                        self.focus_window(&window, smithay::utils::SERIAL_COUNTER.next_serial());
                    }
                    self.settle_waiting(&window);
                }
            }
        }
    }
}

impl CairnState {
    pub fn create_workspace(&mut self, name: Option<&str>) -> String {
        let id = self.workspaces.create(name);
        let Some(workspace) = self.workspaces.spaces.iter().find(|s| s.id == id).cloned() else {
            return id;
        };
        let groups = self.workspace_groups.clone();
        for (manager, group) in groups {
            let Some(client) = group.client() else {
                continue;
            };
            if let Ok(handle) = client.create_resource::<WorkspaceHandle, _, Self>(
                &self.display_handle,
                1,
                id.clone(),
            ) {
                manager.workspace(&handle);
                group.workspace_enter(&handle);
                handle.id(id.clone());
                handle.name(workspace.name.clone());
                let coordinate = self
                    .workspaces
                    .spaces
                    .iter()
                    .position(|s| s.id == id)
                    .unwrap_or(0) as u32;
                handle.coordinates(coordinate.to_ne_bytes().to_vec());
                handle.capabilities(
                    workspace_handle::WorkspaceCapabilities::Activate
                        | workspace_handle::WorkspaceCapabilities::Deactivate
                        | workspace_handle::WorkspaceCapabilities::Remove
                        | workspace_handle::WorkspaceCapabilities::Assign,
                );
                handle.state(workspace_handle::State::empty());
                self.workspace_handles
                    .push((manager.clone(), handle, id.clone()));
                manager.done();
            }
        }
        eprintln!(
            "{{\"workspace\":\"create\",\"id\":{id:?},\"name\":{:?}}}",
            workspace.name
        );
        id
    }

    pub fn switch_workspace(&mut self, id: &str) -> bool {
        let old = self.workspaces.active.clone();
        if old == id {
            let minimized: Vec<Window> = self
                .toplevels
                .minimized
                .iter()
                .map(|(w, _)| w.clone())
                .collect();
            let already_visible = self.workspace_windows.iter().all(|(key, window, _)| {
                self.workspaces.window_space(*key) != Some(id)
                    || minimized.contains(window)
                    || self.tabs.hidden(window)
                    || self.space.element_location(window).is_some()
            });
            if already_visible {
                self.sync_workspace_states();
                return true;
            }
        }
        let old_index = self
            .workspaces
            .spaces
            .iter()
            .position(|s| s.id == old)
            .unwrap_or(0);
        let Some(new_index) = self.workspaces.spaces.iter().position(|s| s.id == id) else {
            return false;
        };
        // El escenario ocupa la única pantalla: no hay otro escritorio que enseñar.
        if self.stage_active() && self.desktop_areas().len() == 1 {
            return false;
        }
        if !self.workspaces.switch(id) {
            return false;
        }
        let direction = if new_index > old_index {
            1.0
        } else if new_index < old_index {
            -1.0
        } else {
            0.0
        };
        let reduced_motion = !self.animations_enabled();
        self.workspace_transition = if old != id && !reduced_motion {
            Some((std::time::Instant::now(), direction))
        } else {
            None
        };
        if old != id {
            let leaving: Vec<_> = self
                .workspace_windows
                .iter()
                .filter(|(key, window, _)| self.workspaces.window_space(*key) == Some(old.as_str()) && !stage::staged(window))
                .filter_map(|(_, window, _)| {
                    self.content_rect(window)
                        .map(|content| (window.clone(), content))
                })
                .collect();
            for (window, content) in leaving {
                let from = animation::frame_of(content, self.decoration_height(&window));
                let offset = if reduced_motion {
                    0.0
                } else {
                    self.output_size.w as f64 * 0.16 * direction
                };
                let to = smithay::utils::Rectangle::new(
                    (from.loc.x - offset, from.loc.y).into(),
                    from.size,
                );
                self.start_animation(
                    &window,
                    animation::AnimationKind::WorkspaceOut,
                    from,
                    to,
                    content,
                );
            }
        }
        eprintln!("{{\"workspace\":\"switch\",\"from\":{old:?},\"to\":{id:?}}}");
        if old != id {
            self.space.elements().filter(|w| !stage::staged(w)).for_each(|window| self.leave(window));
        }
        for (_, window, location) in self.workspace_windows.iter_mut().filter(|(_, w, _)| !stage::staged(w)) {
            if let Some(current) = self.space.element_location(window) {
                *location = current;
            }
            self.space.unmap_elem(window);
        }
        let active = self.workspaces.active.clone();
        let minimized: Vec<Window> = self
            .toplevels
            .minimized
            .iter()
            .map(|(w, _)| w.clone())
            .collect();
        let show: Vec<_> = self
            .workspace_windows
            .iter()
            .filter(|(key, _, _)| self.workspaces.window_space(*key) == Some(active.as_str()))
            .map(|(_, w, p)| (w.clone(), *p))
            .filter(|(w, _)| !minimized.contains(w) && !self.tabs.hidden(w) && !stage::staged(w))
            .collect();
        for (window, location) in show {
            self.space.map_element(window.clone(), location, false);
            if let Some(content) = self.content_rect(&window) {
                let target = animation::frame_of(content, self.decoration_height(&window));
                let offset = self.output_size.w as f64 * 0.16 * direction;
                let from = smithay::utils::Rectangle::new(
                    (
                        target.loc.x + if reduced_motion { 0.0 } else { offset },
                        target.loc.y,
                    )
                        .into(),
                    target.size,
                );
                self.start_animation(
                    &window,
                    animation::AnimationKind::Workspace,
                    from,
                    target,
                    content,
                );
            }
        }
        for (key, window, _) in &self.workspace_windows {
            if let Some(top) = window.toplevel() {
                smithay::wayland::compositor::with_states(top.wl_surface(), |states| {
                    if let Some(data) = states.data_map.get::<XdgToplevelSurfaceData>() {
                        let title = data.lock().unwrap().title.clone().unwrap_or_default();
                        let data = data.lock().unwrap();
                        let app_id = data.app_id.clone().unwrap_or_default();
                        eprintln!(
                            "{{\"workspace\":\"window-visibility\",\"app_id\":{app_id:?},\"title\":{title:?},\"visible\":{}}}",
                            self.workspaces.window_space(*key) == Some(active.as_str())
                        );
                    }
                });
            }
        }
        self.focus_next();
        self.sync_toplevels();
        self.sync_workspace_states();
        true
    }

    /// Desplazamiento de parallax en píxeles físicos para el fondo durante la transición.
    pub fn workspace_background_offset(&self, scale: f64) -> (i32, i32) {
        let Some((started, direction)) = self.workspace_transition else {
            return (0, 0);
        };
        let progress = (started.elapsed().as_secs_f64() * animation::pace() / (animation::SPACE_MS as f64 / 1000.0))
            .clamp(0.0, 1.0);
        let remaining = 1.0 - animation::spring_progress(progress);
        ((-direction * 16.0 * remaining * scale).round() as i32, 0)
    }

    pub fn move_focused_to_adjacent_workspace(&mut self, direction: i32) -> bool {
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let Some(window) = focused.and_then(|surface| {
            self.space
                .elements()
                .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &surface))
                .cloned()
        }) else {
            return false;
        };
        let mut target = self.workspaces.adjacent(direction);
        if target == self.workspaces.active {
            target = self.create_workspace(None);
        }
        if !self.move_window_to_workspace(&window, &target) {
            return false;
        }
        if let Some(top) = window.toplevel() {
            smithay::wayland::compositor::with_states(top.wl_surface(), |states| {
                if let Some(data) = states.data_map.get::<XdgToplevelSurfaceData>() {
                    let data = data.lock().unwrap();
                    eprintln!(
                        "{{\"workspace\":\"move-window\",\"app_id\":{:?},\"title\":{:?},\"to\":{target:?}}}",
                        data.app_id.as_deref().unwrap_or(""),
                        data.title.as_deref().unwrap_or("")
                    );
                }
            });
        }
        let next = self.space.elements().next_back().cloned();
        if let Some(next) = next {
            self.focus_window(&next, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.sync_toplevels();
        true
    }

    /// Recoloca las capas tras cada commit y envía su configure inicial.
    fn commit_layer(&mut self, surface: &WlSurface) {
        let Some((output, _)) = self.layer_home(surface) else { return };
        let mut map = layer_map_for_output(&output);
        let Some(layer) = map
            .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
            .cloned()
        else {
            return;
        };
        map.arrange();
        drop(map);
        let initial_configure_sent = with_states(surface, |states| {
            states
                .data_map
                .get::<LayerSurfaceData>()
                .map(|data| data.lock().unwrap().initial_configure_sent)
                .unwrap_or(true)
        });
        if !initial_configure_sent {
            layer.layer_surface().send_configure();
        }
        // La portada recibe el teclado al empezar y al volver a ella, no en cada imagen.
        if layer.namespace() == stage::HOME {
            self.stage_commit(output, surface);
            return;
        }
        let console = layer.namespace() == cairn_shell::CONSOLE_LAYER;
        if !self.lock.active && let Some(keyboard) = self.seat.get_keyboard() {
            let focus = keyboard.current_focus();
            if layer.can_receive_keyboard_focus() && focus.as_ref() != Some(surface) {
                self.layer_keyboard_restore = focus;
                if !console {
                    self.desktop_was_used();
                }
                keyboard.set_focus(
                    self,
                    Some(surface.clone()),
                    smithay::utils::SERIAL_COUNTER.next_serial(),
                );
            } else if !layer.can_receive_keyboard_focus() && focus.as_ref() == Some(surface) {
                let restore = self.layer_keyboard_restore.take();
                keyboard.set_focus(self, restore, smithay::utils::SERIAL_COUNTER.next_serial());
            }
        }
    }
}

impl WlrLayerShellHandler for CairnState {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        // La que pide; si no dice cuál o ya no está, la principal.
        let wanted = output.and_then(|o| smithay::output::Output::from_resource(&o));
        let output = self.desktop_outputs().into_iter().map(|(o, _)| o).find(|o| Some(o) == wanted.as_ref());
        let mut map = layer_map_for_output(output.as_ref().unwrap_or(&self.output));
        if let Err(error) = map.map_layer(&LayerSurface::new(surface, namespace.clone())) {
            eprintln!("cairn-compositor: capa {namespace} rechazada: {error}");
        }
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        for (output, _) in self.desktop_outputs() {
            let mut map = layer_map_for_output(&output);
            let layer = map.layers().find(|layer| layer.layer_surface() == &surface).cloned();
            if let Some(layer) = layer {
                map.unmap_layer(&layer);
            }
        }
        self.stage_gone(surface.wl_surface());
        // Si tenía el teclado (un panel que cambia de pantalla), vuelve a quien lo tenía antes.
        if let Some(keyboard) = self.seat.get_keyboard()
            && keyboard.current_focus().as_ref() == Some(surface.wl_surface())
        {
            let restore = self.layer_keyboard_restore.take();
            if restore.is_none() && self.stage_active() {
                return self.focus_next();
            }
            keyboard.set_focus(self, restore, smithay::utils::SERIAL_COUNTER.next_serial());
        }
    }
}

impl XdgShellHandler for CairnState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let window = Window::new_wayland_window(surface.clone());
        let deferred = self.pending_tab();
        if deferred { window.user_data().insert_if_missing(|| tabs::DeferredFocus); }
        // Aún no ha dicho de qué app es: se decide con su primera imagen.
        let waits = !deferred && (self.front().is_some() || self.stage_awaits());
        if waits { window.user_data().insert_if_missing(|| focus::Waiting); }
        let ahead = !deferred && !waits;
        let area = self.opening_area();
        let (x, y) = self
            .window_cascade
            .next_position(area.size.w, area.size.h - decoration_h());
        self.space.map_element(
            window.clone(),
            (area.loc.x + x, area.loc.y + decoration_h() + y),
            ahead,
        );
        let workspace_key = self.workspaces.assign_new_window();
        self.workspace_windows.push((
            workspace_key,
            window.clone(),
            self.space.element_location(&window).unwrap_or_default(),
        ));
        surface.with_pending_state(|state| {
            if ahead { state.states.set(xdg_toplevel::State::Activated); }
        });
        surface.send_configure();

        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        if ahead { self.focus_window(&window, serial); }
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        self.popup_created(surface, positioner);
    }

    fn grab(&mut self, surface: PopupSurface, seat: WlSeat, serial: Serial) {
        if !self.lock.active { self.popup_grab(surface, seat, serial); }
    }

    fn popup_destroyed(&mut self, _surface: PopupSurface) {
        eprintln!("{{\"popup\":\"closed\"}}");
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        self.popup_repositioned(surface, positioner, token);
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.maximize(&surface);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.unmaximize(&surface);
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        seat: WlSeat,
        serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        // Una petición interactiva debe proceder del clic de esta superficie.
        if smithay::input::Seat::<Self>::from_resource(&seat).as_ref() != Some(&self.seat) {
            return;
        }
        let valid = self.seat.get_pointer().is_some_and(|pointer| {
            pointer.has_grab(serial)
                && pointer.grab_start_data().is_some_and(|start| {
                    start.button == 0x110
                        && start
                            .focus
                            .is_some_and(|(focus, _)| focus == *surface.wl_surface())
                })
        });
        if valid && let Some(window) = self.find_window(&surface) {
            self.resize_request_edges(window, edges);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.find_window(&surface) {
            self.minimize_window(&window);
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: WlSeat, _serial: Serial) {
        if let Some(window) = self.find_window(&surface) {
            self.start_drag(window);
        }
    }

    fn fullscreen_request(
        &mut self,
        surface: ToplevelSurface,
        output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
    ) {
        let on = self.requested_area(output.as_ref());
        self.fullscreen(&surface, on);
        if let Some(window) = self.find_window(&surface)
            && !focus::left(&window)
            && self.space.element_location(&window).is_some()
        {
            let serial = smithay::utils::SERIAL_COUNTER.next_serial();
            self.focus_window(&window, serial);
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.unfullscreen(&surface);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.toplevels
            .minimized
            .retain(|(w, _)| w.toplevel() != Some(&surface));
        let window = self
            .space
            .elements()
            .chain(self.workspace_windows.iter().map(|(_, w, _)| w))
            .find(|w| w.toplevel().is_some_and(|t| t == &surface))
            .cloned();
        if let Some(window) = window {
            self.tab_closed(&window);
            if let Some((id, _, _)) = self.workspace_windows.iter().find(|(_, w, _)| *w == window) {
                self.workspaces.close_window(*id);
            }
            self.workspace_windows.retain(|(_, w, _)| *w != window);
            if self
                .decorations
                .drag
                .as_ref()
                .is_some_and(|d| d.window == window)
            {
                self.decorations.drag = None;
            }
            if self.decorations.hover_lights.as_ref() == Some(&window) {
                self.decorations.hover_lights = None;
            }
            self.space.unmap_elem(&window);
        }
        self.recover_focus(Some(surface.wl_surface()));
    }
}

/// Registra una vez por ventana su título y `app_id`, en cuanto el cliente
/// los ha fijado (lo comprueba el banco de pruebas al abrir aplicaciones).
fn log_window_mapped(window: &Window, surface: &WlSurface) -> bool {
    struct Logged;
    if window.user_data().get::<Logged>().is_some() {
        return false;
    }
    // El primer commit de xdg-shell configura el rol, pero aún no tiene imagen.
    // Adoptarlo como pestaña en ese punto deja al shell sin ventana activa
    // hasta que llega el buffer y hace reaparecer las islas de una maximizada.
    if !smithay::backend::renderer::utils::with_renderer_surface_state(surface, |s| s.buffer().is_some())
        .unwrap_or(false)
    { return false; }
    let (title, app_id) = with_states(surface, |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|data| {
                let data = data.lock().unwrap();
                (data.title.clone(), data.app_id.clone())
            })
            .unwrap_or_default()
    });
    if title.is_none() && app_id.is_none() {
        return false;
    }
    window.user_data().insert_if_missing(|| Logged);
    eprintln!(
        "{{\"window\":\"map\",\"title\":{:?},\"app_id\":{:?}}}",
        title.unwrap_or_default(),
        app_id.unwrap_or_default()
    );
    true
}

/// Alto de la cabecera de servidor.
fn decoration_h() -> i32 {
    cairn_shell::decoration::TITLEBAR_H
}

impl SeatHandler for CairnState {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    /// Bloq Mayús o Bloq Num cambiaron: se encienden o apagan las luces de cada teclado.
    fn led_state_changed(&mut self, _seat: &Seat<Self>, led_state: smithay::input::keyboard::LedState) {
        self.leds = led_state;
        for keyboard in &mut self.keyboard_devices {
            keyboard.led_update(led_state.into());
        }
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&Self::KeyboardFocus>) {
        let client = focused.and_then(|surface| surface.client());
        smithay::wayland::selection::data_device::set_data_device_focus(&self.display_handle, seat, client.clone());
        set_primary_focus(&self.display_handle, seat, client);
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        if let CursorImageStatus::Named(icon) = &image
            && !matches!(&self.cursor_status, CursorImageStatus::Named(old) if old == icon)
        {
            eprintln!("{{\"cursor\":\"{}\"}}", icon.name());
        }
        // El que se retira también cuenta como visto: el programa puede volver a usarlo.
        self.send_cursor_frame();
        self.cursor_status = image;
    }
}

impl SelectionHandler for CairnState {
    /// Texto que el escritorio volvió a poner en el portapapeles.
    type SelectionUserData = std::sync::Arc<[u8]>;

    fn new_selection(&mut self, ty: SelectionTarget, source: Option<SelectionSource>, _seat: Seat<Self>) {
        if ty == SelectionTarget::Clipboard {
            // Aún no está en el asiento: se lee en el próximo ciclo.
            self.clipboard.pending = source.and_then(|s| clipboard::pick(&s.mime_types()));
        }
    }

    fn send_selection(
        &mut self,
        _ty: SelectionTarget,
        _mime_type: String,
        fd: std::os::fd::OwnedFd,
        _seat: Seat<Self>,
        user_data: &Self::SelectionUserData,
    ) {
        clipboard::send(user_data.clone(), fd);
    }
}

impl CairnState {
    /// Historial del portapapeles: lee lo copiado y pone lo que elige el escritorio.
    pub fn clipboard_tick(&mut self) {
        use smithay::wayland::selection::data_device as dd;
        let seat = self.seat.clone();
        let dh = self.display_handle.clone();
        let mut clip = std::mem::take(&mut self.clipboard);
        clip.tick(
            |mime, fd| match dd::request_data_device_client_selection::<Self>(&seat, mime, fd) {
                Ok(()) => true,
                Err(e) => {
                    eprintln!("{{\"clipboard\":\"request\",\"error\":{:?}}}", e.to_string());
                    false
                }
            },
            |data, mimes: &[&str]| {
                let mimes = mimes.iter().map(|m| (*m).to_owned()).collect();
                dd::set_data_device_selection::<Self>(&dh, &seat, mimes, data);
            },
        );
        // Una copia que llegó mientras tanto no se pierde.
        clip.pending = clip.pending.take().or(self.clipboard.pending.take());
        self.clipboard = clip;
    }
}

impl DataDeviceHandler for CairnState {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl PrimarySelectionHandler for CairnState {
    fn primary_selection_state(&self) -> &PrimarySelectionState { &self.primary_selection_state }
}
smithay::delegate_primary_selection!(CairnState);

impl smithay::wayland::selection::ext_data_control::DataControlHandler for CairnState {
    fn data_control_state(&self) -> &smithay::wayland::selection::ext_data_control::DataControlState {
        &self.ext_data_control_state
    }
}
smithay::delegate_ext_data_control!(CairnState);

impl smithay::wayland::selection::wlr_data_control::DataControlHandler for CairnState {
    fn data_control_state(&self) -> &smithay::wayland::selection::wlr_data_control::DataControlState {
        &self.wlr_data_control_state
    }
}
smithay::delegate_data_control!(CairnState);

/// Con un juego delante, lo que se espera sin que nadie toque nada antes de volver a contar
/// la inactividad.
const AWAY_FROM_GAME: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Vigencia de un permiso de activación: lo que tarda en abrirse un enlace.
const ACTIVATION_WINDOW: std::time::Duration = std::time::Duration::from_secs(10);

impl smithay::wayland::xdg_activation::XdgActivationHandler for CairnState {
    fn activation_state(&mut self) -> &mut smithay::wayland::xdg_activation::XdgActivationState {
        &mut self.activation_state
    }

    /// Un programa pide traer su ventana al frente (el navegador al abrir un
    /// enlace de otra app). Se acepta si el permiso es reciente: los viejos
    /// robarían el foco a destiempo.
    fn request_activation(
        &mut self,
        _token: smithay::wayland::xdg_activation::XdgActivationToken,
        data: smithay::wayland::xdg_activation::XdgActivationTokenData,
        surface: smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
    ) {
        if !activation_fresh(data.timestamp.elapsed()) {
            return;
        }
        let window = self
            .space
            .elements()
            .chain(self.toplevels.minimized.iter().map(|(w, _)| w))
            .chain(self.workspace_windows.iter().map(|(_, w, _)| w))
            .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &surface))
            .cloned();
        if let Some(window) = window {
            if self.stays_left(&window, data.surface.as_ref()) {
                eprintln!("{{\"window\":\"activate-left\"}}");
                return;
            }
            if self.stage_ignores(&window) {
                eprintln!("{{\"window\":\"activate-behind\"}}");
                return;
            }
            // Con algo a pantalla completa delante, solo si se pidió desde ahí mismo.
            if let Some(front) = self.front() {
                let from_front = data.surface.as_ref().map(pointer::root_of).as_ref()
                    == front.toplevel().map(|t| t.wl_surface());
                if front != window && !from_front && !self.may_cover(&front, &window) {
                    eprintln!("{{\"window\":\"activate-behind\"}}");
                    return;
                }
            }
            eprintln!("{{\"window\":\"activate\"}}");
            self.restore_window(&window, true);
        }
    }
}
smithay::delegate_xdg_activation!(CairnState);

fn activation_fresh(age: std::time::Duration) -> bool {
    age <= ACTIVATION_WINDOW
}

#[cfg(test)]
mod activation_tests {
    #[test]
    fn solo_permisos_recientes() {
        assert!(super::activation_fresh(std::time::Duration::from_secs(2)));
        assert!(!super::activation_fresh(std::time::Duration::from_secs(60)));
    }
}

impl ClientDndGrabHandler for CairnState {}
impl ServerDndGrabHandler for CairnState {}

delegate_compositor!(CairnState);
delegate_xdg_shell!(CairnState);
delegate_shm!(CairnState);
delegate_output!(CairnState);
delegate_seat!(CairnState);
delegate_data_device!(CairnState);
delegate_layer_shell!(CairnState);

impl smithay::wayland::dmabuf::DmabufHandler for CairnState {
    fn dmabuf_state(&mut self) -> &mut smithay::wayland::dmabuf::DmabufState {
        &mut self.dmabuf_state
    }
    fn dmabuf_imported(
        &mut self,
        _: &smithay::wayland::dmabuf::DmabufGlobal,
        buffer: smithay::backend::allocator::dmabuf::Dmabuf,
        notifier: smithay::wayland::dmabuf::ImportNotifier,
    ) {
        self.dmabuf_imports.push((buffer, notifier));
    }
}
smithay::delegate_dmabuf!(CairnState);
smithay::delegate_viewporter!(CairnState);
smithay::delegate_alpha_modifier!(CairnState);

impl smithay::wayland::idle_inhibit::IdleInhibitHandler for CairnState {
    fn inhibit(&mut self, surface: WlSurface) {
        self.power.inhibit(surface);
    }
    fn uninhibit(&mut self, surface: WlSurface) {
        self.power.uninhibit(&surface);
    }
}
smithay::delegate_idle_inhibit!(CairnState);

impl CairnState {
    /// ¿Se ve ahora la superficie (una ventana del escritorio actual o una capa)?
    pub fn surface_visible(&self, surface: &WlSurface) -> bool {
        let root = pointer::root_of(surface);
        self.space.elements().any(|w| smithay::wayland::seat::WaylandFocus::wl_surface(w).is_some_and(|s| *s == root))
            || self.layer_home(&root).is_some()
    }

    /// Decide qué toca hacer con la energía y lo hace.
    pub fn power_tick(&mut self) {
        // Un vídeo o un juego en pantalla pide no apagarla: tampoco se bloquea
        // la sesión. Al terminar, la inactividad cuenta desde ese momento.
        let mut power = std::mem::take(&mut self.power);
        let inhibited = power.inhibited(|surface| self.surface_visible(surface));
        self.power = power;
        let now = std::time::Instant::now();
        if self.gamepads.used(now) {
            self.pad_used();
        }
        // Los juegos de X11 y de Windows piden no apagar la pantalla, pero el puente no lo
        // pasa. Con uno delante se aguanta más (una escena larga), aunque no para siempre:
        // alguien pudo irse y dejarlo abierto.
        let playing = self.gaming.playing() && now.duration_since(self.last_use) < AWAY_FROM_GAME;
        let inhibited = inhibited || playing;
        if inhibited && !self.lock.active {
            self.keep_awake();
            self.power.keep_awake();
        }
        self.lock_tick();
        // En el modo consola las ventanas no están en su sitio: vale lo guardado al entrar.
        if self.stage.is_none() {
            self.restore_tick(false);
        }
        self.close_tick();
        for act in self.power.tick(inhibited) {
            match act {
                power::Act::Suspend => self.power.suspend(),
                power::Act::PowerOff => {
                    eprintln!("{{\"power\":\"poweroff\"}}");
                    self.stage_end();
                    self.restore_tick(true);
                    std::thread::spawn(|| { let _=std::process::Command::new("/usr/bin/cairn-power").arg("poweroff").status(); });
                }
                power::Act::AskPower => power::ask_power(),
            }
        }
    }
}

impl GlobalDispatch<WorkspaceManager, ()> for CairnState {
    fn bind(
        state: &mut Self,
        dh: &DisplayHandle,
        client: &smithay::reexports::wayland_server::Client,
        resource: smithay::reexports::wayland_server::New<WorkspaceManager>,
        _: &(),
        init: &mut smithay::reexports::wayland_server::DataInit<'_, Self>,
    ) {
        let manager = init.init(resource, ());
        state.workspace_managers.push(manager.clone());
        if let Ok(group) = client.create_resource::<WorkspaceGroup, _, Self>(dh, 1, ()) {
            manager.workspace_group(&group);
            group.capabilities(workspace_group::GroupCapabilities::CreateWorkspace);
            state
                .workspace_groups
                .push((manager.clone(), group.clone()));
            for space in state.workspaces.spaces.clone() {
                if let Ok(handle) =
                    client.create_resource::<WorkspaceHandle, _, Self>(dh, 1, space.id.clone())
                {
                    manager.workspace(&handle);
                    group.workspace_enter(&handle);
                    handle.id(space.id.clone());
                    handle.name(space.name);
                    let coordinate = state
                        .workspaces
                        .spaces
                        .iter()
                        .position(|s| s.id == space.id)
                        .unwrap_or(0) as u32;
                    handle.coordinates(coordinate.to_ne_bytes().to_vec());
                    handle.capabilities(
                        workspace_handle::WorkspaceCapabilities::Activate
                            | workspace_handle::WorkspaceCapabilities::Deactivate
                            | workspace_handle::WorkspaceCapabilities::Remove
                            | workspace_handle::WorkspaceCapabilities::Assign,
                    );
                    handle.state(if state.workspaces.active == space.id {
                        workspace_handle::State::Active
                    } else {
                        workspace_handle::State::empty()
                    });
                    state
                        .workspace_handles
                        .push((manager.clone(), handle, space.id));
                }
            }
            manager.done();
        }
    }
}

impl Dispatch<WorkspaceManager, ()> for CairnState {
    fn request(
        state: &mut Self,
        _: &smithay::reexports::wayland_server::Client,
        resource: &WorkspaceManager,
        request: workspace_manager::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut smithay::reexports::wayland_server::DataInit<'_, Self>,
    ) {
        if let workspace_manager::Request::Stop = request {
            resource.finished();
            state.workspace_managers.retain(|m| m != resource);
        }
    }
}

impl Dispatch<WorkspaceGroup, ()> for CairnState {
    fn request(
        state: &mut Self,
        client: &smithay::reexports::wayland_server::Client,
        group: &WorkspaceGroup,
        request: workspace_group::Request,
        _: &(),
        dh: &DisplayHandle,
        _: &mut smithay::reexports::wayland_server::DataInit<'_, Self>,
    ) {
        if let workspace_group::Request::CreateWorkspace { workspace } = request {
            let Some(manager) = state
                .workspace_groups
                .iter()
                .find(|(_, g)| g == group)
                .map(|(m, _)| m.clone())
            else {
                return;
            };
            let _ = (client, dh, manager);
            state.create_workspace(Some(&workspace));
        }
    }
}

impl Dispatch<WorkspaceHandle, String> for CairnState {
    fn request(
        state: &mut Self,
        _: &smithay::reexports::wayland_server::Client,
        handle: &WorkspaceHandle,
        request: workspace_handle::Request,
        id: &String,
        _: &DisplayHandle,
        _: &mut smithay::reexports::wayland_server::DataInit<'_, Self>,
    ) {
        match request {
            workspace_handle::Request::Activate => {
                state.switch_workspace(id);
            }
            workspace_handle::Request::Deactivate => {}
            workspace_handle::Request::Remove if state.workspaces.remove(id) => {
                eprintln!("{{\"workspace\":\"remove\",\"id\":{id:?}}}");
                if let Some((manager, _, _)) =
                    state.workspace_handles.iter().find(|(_, h, _)| h == handle)
                    && let Some((_, group)) =
                        state.workspace_groups.iter().find(|(m, _)| m == manager)
                {
                    group.workspace_leave(handle);
                }
                handle.removed();
                state.workspace_handles.retain(|(_, h, _)| h != handle);
                let active = state.workspaces.active.clone();
                state.switch_workspace(&active);
            }
            workspace_handle::Request::Destroy
            | workspace_handle::Request::Assign { .. }
            | workspace_handle::Request::Remove => {}
            _ => {}
        }
    }
}

impl CairnState {
    fn sync_workspace_states(&self) {
        for (_, handle, id) in &self.workspace_handles {
            if handle.is_alive() {
                handle.state(if self.workspaces.active == *id {
                    workspace_handle::State::Active
                } else {
                    workspace_handle::State::empty()
                });
            }
        }
        for manager in &self.workspace_managers {
            if manager.is_alive() {
                manager.done();
            }
        }
    }
}
