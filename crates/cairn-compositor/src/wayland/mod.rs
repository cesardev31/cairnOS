//! Estado Wayland del compositor basado en Smithay 0.7.0 (solo Linux).

pub mod animation;
pub mod background_effect;
pub mod capture;
pub mod cursor;
pub mod decoration;
pub mod input;
pub mod popup;
pub mod resize;
pub mod toplevel;

use std::ffi::OsString;
use std::sync::Arc;

use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::desktop::{
    LayerSurface, Space, Window, WindowSurfaceType, layer_map_for_output,
};
use smithay::input::keyboard::XkbConfig;
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, LoopSignal, PostAction};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Clock, Logical, Monotonic, Point, Serial, Size};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface,
    with_states,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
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
    /// Animaciones de ventana en curso (minimizar, restaurar, maximizar).
    pub animations: Vec<animation::WindowAnimation>,
    /// Lista de ventanas y capturas para las vistas previas del dock.
    pub capture: capture::Capture,
    layer_keyboard_restore: Option<WlSurface>,
    pub cursor_shape_state: smithay::wayland::cursor_shape::CursorShapeManagerState,
    pub cursors: cursor::Cursors,
    pub kde_decoration_state: smithay::wayland::shell::kde::decoration::KdeDecorationState,
    pub layer_shell_state: WlrLayerShellState,
    pub shm_state: ShmState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Self>,
    pub data_device_state: DataDeviceState,

    pub space: Space<Window>,
    pub popups: smithay::desktop::PopupManager,
    pub seat: Seat<Self>,
    pub output: Output,
    pub output_size: Size<i32, Logical>,

    pub pointer_location: Point<f64, Logical>,
    pub cursor_status: CursorImageStatus,
    pub cursor_buffer: smithay::backend::renderer::element::solid::SolidColorBuffer,
    pub window_cascade: WindowCascade,
    pub metrics: FrameMetricsLogger,
    pub frame_intervals: FrameMetricsLogger,
    pub last_presented: Option<std::time::Instant>,
    pub presented_frames: u64,
    /// Cuadros sin daño en los que no se hizo page flip.
    pub idle_frames: u64,
    pub frame_limit: Option<u64>,
    pub screenshot: std::cell::RefCell<Vec<(std::path::PathBuf, u64)>>,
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
        let mut seat_state = SeatState::new();

        let mut seat = seat_state.new_wl_seat(&dh, "seat0");
        let xkb = XkbConfig {
            layout: &config.xkb_layout,
            ..XkbConfig::default()
        };
        seat.add_keyboard(xkb, 250, 25)
            .map_err(|err| format!("error inicializando teclado XKB: {err}"))?;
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
        dh.create_global::<Self, smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, _>(1, ());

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
            allow_vt_switch: backend_label == "drm",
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
            animations: Vec::new(),
            capture,
            layer_keyboard_restore: None,
            cursor_shape_state,
            cursors: cursor::Cursors::from_env(),
            kde_decoration_state,
            layer_shell_state,
            shm_state,
            output_manager_state,
            seat_state,
            data_device_state,
            space,
            popups: smithay::desktop::PopupManager::default(),
            seat,
            output,
            output_size: (config.output_width, config.output_height).into(),
            pointer_location: (
                config.output_width as f64 / 2.0,
                config.output_height as f64 / 2.0,
            )
                .into(),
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
            frame_limit: config.frame_limit,
            screenshot: std::cell::RefCell::new(config.screenshot.clone()),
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
        let point = self.pointer_location;
        if let Some(hit) = self
            .layer_surface_under(Layer::Overlay)
            .or_else(|| self.layer_surface_under(Layer::Top))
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
        self.layer_surface_under(Layer::Bottom)
            .or_else(|| self.layer_surface_under(Layer::Background))
    }

    fn layer_surface_under(&self, layer: Layer) -> Option<(WlSurface, Point<f64, Logical>)> {
        let map = layer_map_for_output(&self.output);
        let surface = map.layer_under(layer, self.pointer_location)?;
        let origin = map.layer_geometry(surface)?.loc;
        let (wl_surface, offset) = surface.surface_under(
            self.pointer_location - origin.to_f64(),
            WindowSurfaceType::ALL,
        )?;
        Some((wl_surface, (origin + offset).to_f64()))
    }

    /// Indica si el puntero está sobre una capa que tapa las ventanas (dock, isla).
    pub fn pointer_over_top_layer(&self) -> bool {
        self.layer_surface_under(Layer::Overlay).is_some()
            || self.layer_surface_under(Layer::Top).is_some()
    }

    /// Área útil para ventanas: la salida menos las zonas exclusivas de las capas.
    pub fn work_area(&self) -> smithay::utils::Rectangle<i32, Logical> {
        layer_map_for_output(&self.output).non_exclusive_zone()
    }

    /// Eleva una ventana y le asigna el foco del teclado.
    pub fn focus_window(&mut self, window: &Window, serial: Serial) {
        self.space.raise_element(window, true);
        if let Some(keyboard) = self.seat.get_keyboard()
            && let Some(toplevel) = window.toplevel()
        {
            keyboard.set_focus(self, Some(toplevel.wl_surface().clone()), serial);
        }
    }

    /// Cicla el foco hacia la siguiente ventana mapeada (`Super+Tab`).
    pub fn cycle_window_focus(&mut self, serial: Serial) {
        if let Some((window, _)) = self.toplevels.minimized.last().cloned() {
            self.restore_window(&window, true);
            return;
        }
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        if let Some(next) = windows.first() {
            self.focus_window(next, serial);
        }
    }

    /// Envía el evento `frame` a todos los clientes tras presentar un cuadro.
    pub fn send_frame_callbacks(&self) {
        let time = self.clock.now();
        for window in self.space.elements() {
            window.send_frame(
                &self.output,
                time,
                Some(std::time::Duration::ZERO),
                |_, _| Some(self.output.clone()),
            );
        }
        for layer in layer_map_for_output(&self.output).layers() {
            layer.send_frame(
                &self.output,
                time,
                Some(std::time::Duration::ZERO),
                |_, _| Some(self.output.clone()),
            );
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
        on_commit_buffer_handler::<Self>(surface);
        background_effect::commit(surface);
        self.commit_layer(surface);
        self.popup_commit(surface);
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self
                .space
                .elements()
                .chain(self.toplevels.minimized.iter().map(|(w, _)| w))
                .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &root))
                .cloned()
            {
                window.on_commit();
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
                log_window_mapped(&window, surface);
            }
        }
    }
}

impl CairnState {
    /// Recoloca las capas tras cada commit y envía su configure inicial.
    fn commit_layer(&mut self, surface: &WlSurface) {
        let mut map = layer_map_for_output(&self.output);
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
        if let Some(keyboard) = self.seat.get_keyboard() {
            let focus = keyboard.current_focus();
            if layer.can_receive_keyboard_focus() && focus.as_ref() != Some(surface) {
                self.layer_keyboard_restore = focus;
                keyboard.set_focus(self, Some(surface.clone()), smithay::utils::SERIAL_COUNTER.next_serial());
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
        _output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        // Una sola salida activa: toda capa se asigna a ella.
        let mut map = layer_map_for_output(&self.output);
        if let Err(error) = map.map_layer(&LayerSurface::new(surface, namespace.clone())) {
            eprintln!("cairn-compositor: capa {namespace} rechazada: {error}");
        }
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let mut map = layer_map_for_output(&self.output);
        let layer = map
            .layers()
            .find(|layer| layer.layer_surface() == &surface)
            .cloned();
        if let Some(layer) = layer {
            map.unmap_layer(&layer);
        }
    }
}

impl XdgShellHandler for CairnState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let window = Window::new_wayland_window(surface.clone());
        let area = self.work_area();
        let (x, y) = self
            .window_cascade
            .next_position(area.size.w, area.size.h - decoration_h());
        self.space.map_element(
            window.clone(),
            (area.loc.x + x, area.loc.y + decoration_h() + y),
            true,
        );
        surface.with_pending_state(|state| {
            state.states.set(xdg_toplevel::State::Activated);
        });
        surface.send_configure();

        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        self.focus_window(&window, serial);
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        self.popup_created(surface, positioner);
    }

    fn grab(&mut self, surface: PopupSurface, seat: WlSeat, serial: Serial) {
        self.popup_grab(surface, seat, serial);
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
            pointer.has_grab(serial) && pointer.grab_start_data().is_some_and(|start| {
                start.button == 0x110 && start.focus.is_some_and(|(focus, _)| focus == *surface.wl_surface())
            })
        });
        if valid && let Some(window) = self.find_window(&surface) {
            self.resize_request_edges(window, edges);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.find_window(&surface) { self.minimize_window(&window); }
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: WlSeat, _serial: Serial) {
        if let Some(window) = self.find_window(&surface) {
            self.start_drag(window);
        }
    }

    fn fullscreen_request(
        &mut self,
        surface: ToplevelSurface,
        _output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
    ) {
        self.fullscreen(&surface);
        if let Some(window) = self.find_window(&surface) {
            let serial = smithay::utils::SERIAL_COUNTER.next_serial();
            self.focus_window(&window, serial);
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.unfullscreen(&surface);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.toplevels.minimized.retain(|(w, _)| w.toplevel() != Some(&surface));
        let window = self
            .space
            .elements()
            .find(|w| w.toplevel().is_some_and(|t| t == &surface))
            .cloned();
        if let Some(window) = window {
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
    }
}

/// Registra una vez por ventana su título y `app_id`, en cuanto el cliente
/// los ha fijado (lo comprueba el banco de pruebas al abrir aplicaciones).
fn log_window_mapped(window: &Window, surface: &WlSurface) {
    struct Logged;
    if window.user_data().get::<Logged>().is_some() {
        return;
    }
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
        return;
    }
    window.user_data().insert_if_missing(|| Logged);
    eprintln!(
        "{{\"window\":\"map\",\"title\":{:?},\"app_id\":{:?}}}",
        title.unwrap_or_default(),
        app_id.unwrap_or_default()
    );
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

    fn focus_changed(&mut self, _seat: &Seat<Self>, _focused: Option<&Self::KeyboardFocus>) {}

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        if let CursorImageStatus::Named(icon) = &image
            && !matches!(&self.cursor_status, CursorImageStatus::Named(old) if old == icon)
        {
            eprintln!("{{\"cursor\":\"{}\"}}", icon.name());
        }
        self.cursor_status = image;
    }
}

impl SelectionHandler for CairnState {
    type SelectionUserData = ();

    fn new_selection(
        &mut self,
        _ty: SelectionTarget,
        _source: Option<SelectionSource>,
        _seat: Seat<Self>,
    ) {
    }
}

impl DataDeviceHandler for CairnState {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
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
