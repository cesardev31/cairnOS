//! Presentación DRM/KMS mediante GBM, con sesión libseat y entrada libinput.
use super::render::{
    capture_if_due, draw, import_dmabufs, init_dmabuf, log_renderer, process_captures,
};
use crate::{config::Config, wayland::CairnState};
use smithay::backend::{
    allocator::{
        Fourcc,
        gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
    },
    drm::{DrmDevice, DrmDeviceFd, DrmEvent, GbmBufferedSurface},
    egl::{EGLContext, EGLDisplay},
    libinput::{LibinputInputBackend, LibinputSessionInterface},
    renderer::{Bind, ImportDma, damage::OutputDamageTracker, glow::GlowRenderer},
    session::{Event as SessionEvent, Session, libseat::{LibSeatSession, LibSeatSessionNotifier}},
    udev::{UdevBackend, UdevEvent, primary_gpu},
};
use smithay::reexports::{
    calloop::{Dispatcher, EventLoop},
    drm::control::{Device as ControlDevice, ModeTypeFlags, connector},
    input::Libinput,
    rustix::fs::OFlags,
    wayland_server::Display,
};
use smithay::utils::{DeviceFd, Transform};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

type Surface = GbmBufferedSurface<GbmAllocator<DeviceFd>, ()>;
struct Scanout {
    device: DrmDevice,
    gbm: GbmDevice<DeviceFd>,
    renderer: GlowRenderer,
    surface: Option<Surface>,
    damage: OutputDamageTracker,
    /// Último cuadro sin daño; mientras dure el intervalo del modo no se vuelve a componer.
    idle_since: Option<Instant>,
    active: bool,
    /// Pantalla apagada para ahorrar energía (DPMS): no se compone nada.
    blanked: bool,
    pending: bool,
    rescan: bool,
    error: Option<String>,
}
impl Scanout {
    /// Apaga la pantalla (sin planos y DPMS apagado) o la vuelve a encender
    /// con un cuadro completo.
    fn set_blanked(&mut self, blanked: bool, state: &mut CairnState) {
        self.blanked = blanked;
        let Some(surface) = self.surface.as_mut() else { return };
        if blanked {
            if let Err(e) = surface.surface().clear() {
                eprintln!("cairn-compositor [drm]: no se pudo apagar la pantalla: {e}");
            }
        } else {
            surface.reset_buffers();
            self.damage = OutputDamageTracker::from_output(&state.output);
            self.idle_since = None;
            state.last_presented = None;
            state.wake();
        }
        self.pending = false;
        eprintln!("{{\"power\":\"screen\",\"on\":{}}}", !blanked);
    }
    fn configure(&mut self, state: &mut CairnState) -> Result<(), String> {
        self.surface = None;
        self.pending = false;
        let resources = self.device.resource_handles().map_err(|e| e.to_string())?;
        for handle in resources.connectors() {
            let info = self
                .device
                .get_connector(*handle, true)
                .map_err(|e| e.to_string())?;
            if info.state() != connector::State::Connected {
                continue;
            }
            let Some(mode) = info
                .modes()
                .iter()
                .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
                .or_else(|| info.modes().first())
                .copied()
            else {
                continue;
            };
            for encoder in info.encoders() {
                let encoder = self
                    .device
                    .get_encoder(*encoder)
                    .map_err(|e| e.to_string())?;
                for crtc in resources.filter_crtcs(encoder.possible_crtcs()) {
                    let Ok(surface) = self.device.create_surface(crtc, mode, &[*handle]) else {
                        continue;
                    };
                    let allocator = GbmAllocator::new(
                        self.gbm.clone(),
                        GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
                    );
                    let surface = GbmBufferedSurface::new(
                        surface,
                        allocator,
                        &[Fourcc::Xrgb8888, Fourcc::Argb8888],
                        self.renderer.dmabuf_formats(),
                    )
                    .map_err(|e| format!("no se pudo crear swapchain GBM: {e}"))?;
                    let output_mode = smithay::output::Mode::from(mode);
                    let resized = state.output.current_mode() != Some(output_mode);
                    state.output_size = output_mode.size.to_logical(1);
                    state.pointer_location.x = state
                        .pointer_location
                        .x
                        .clamp(0.0, (state.output_size.w - 1).max(0) as f64);
                    state.pointer_location.y = state
                        .pointer_location
                        .y
                        .clamp(0.0, (state.output_size.h - 1).max(0) as f64);
                    state.output.change_current_state(
                        Some(output_mode),
                        Some(Transform::Normal),
                        None,
                        None,
                    );
                    state.output.set_preferred(output_mode);
                    self.damage = OutputDamageTracker::from_output(&state.output);
                    self.surface = Some(surface);
                    if resized {
                        state.output_resized();
                    }
                    eprintln!(
                        "cairn-compositor [drm]: conector={:?} crtc={:?} modo={:?}",
                        handle, crtc, mode
                    );
                    return Ok(());
                }
            }
        }
        eprintln!("cairn-compositor [drm]: sin salida conectada; esperando hotplug");
        Ok(())
    }
    fn render(&mut self, state: &mut CairnState) -> Result<(), String> {
        if !self.active || self.pending || self.blanked {
            return Ok(());
        }
        let Some(surface) = self.surface.as_mut() else {
            return Ok(());
        };
        let refresh = Duration::from_micros(
            1_000_000_000
                / state
                    .output
                    .current_mode()
                    .map_or(60_000, |m| m.refresh.max(1) as u64),
        );
        // En reposo basta una comprobación de vez en cuando (preferencias y
        // demás cambios que no avisan).
        const RESTING_CHECK: Duration = Duration::from_millis(250);
        let wait = if state.resting() { RESTING_CHECK } else { refresh };
        if self.idle_since.is_some_and(|since| since.elapsed() < wait) {
            return Ok(());
        }
        state.metrics.begin_frame();
        let (mut buffer, age) = surface.next_buffer().map_err(|e| e.to_string())?;
        let mut framebuffer = self.renderer.bind(&mut buffer).map_err(|e| e.to_string())?;
        let (sync, damaged) = draw(
            state,
            &mut self.renderer,
            &mut framebuffer,
            age as usize,
            &mut self.damage,
        )?;
        drop(framebuffer);
        if !damaged {
            // Nada cambió: no se presenta el búfer (queda para el siguiente cuadro)
            // y la GPU no repite el page flip. Los clientes reciben su aviso de
            // cuadro al ritmo del modo.
            self.idle_since = Some(Instant::now());
            state.idle_frame();
            state.send_frame_callbacks();
            capture_if_due(state, &mut self.renderer);
            process_captures(state, &mut self.renderer);
            return Ok(());
        }
        self.idle_since = None;
        state.wake();
        state.capture.scene += 1;
        if let Err(error) = surface.queue_buffer(Some(sync), None, ()) {
            if lost_master(&error) {
                // seatd ya retiró el maestro DRM; el aviso de pausa llegará
                // después y la reactivación reconstruirá la superficie.
                self.active = false;
                return Ok(());
            }
            return Err(error.to_string());
        }
        state
            .metrics
            .end_frame_and_maybe_log()
            .map_err(|e| e.to_string())?;
        capture_if_due(state, &mut self.renderer);
        process_captures(state, &mut self.renderer);
        self.pending = true;
        Ok(())
    }
}

/// Un cambio de VT retira el maestro DRM antes de que llegue el aviso de pausa
/// de la sesión; los errores de permiso en ese intervalo no son fatales.
fn lost_master(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(error) = current {
        if let Some(io) = error.downcast_ref::<std::io::Error>() {
            if matches!(io.kind(), std::io::ErrorKind::PermissionDenied) {
                return true;
            }
        }
        current = error.source();
    }
    false
}

/// Abre la sesión y espera a tener el asiento: al cambiar de consola, el
/// compositor anterior tarda un momento en soltar la pantalla y hasta entonces
/// no se puede abrir ningún dispositivo.
fn open_session() -> Result<(LibSeatSession, LibSeatSessionNotifier), String> {
    let (session, notifier) = LibSeatSession::new().map_err(|e| e.to_string())?;
    if session.is_active() {
        return Ok((session, notifier));
    }
    let mut waiting: EventLoop<()> = EventLoop::try_new().map_err(|e| e.to_string())?;
    let dispatcher = Dispatcher::new(notifier, |_, _, _: &mut ()| {});
    let token = waiting
        .handle()
        .register_dispatcher(dispatcher.clone())
        .map_err(|e| e.to_string())?;
    let limit = Instant::now() + Duration::from_secs(8);
    while !session.is_active() {
        let left = limit.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("otra sesión no soltó la pantalla".into());
        }
        waiting.dispatch(Some(left), &mut ()).map_err(|e| e.to_string())?;
    }
    waiting.handle().remove(token);
    drop(waiting);
    Ok((session, Dispatcher::into_source_inner(dispatcher)))
}

pub fn run(config: Config) -> Result<(), String> {
    let mut event_loop: EventLoop<CairnState> = EventLoop::try_new().map_err(|e| e.to_string())?;
    let mut display = Display::new().map_err(|e| e.to_string())?;
    let (mut session, notifier) = open_session()?;
    let seat = session.seat();
    let node = primary_gpu(&seat)
        .map_err(|e| e.to_string())?
        .ok_or("no se detectó GPU primaria DRM")?;
    let fd = DeviceFd::from(
        session
            .open(
                &node,
                OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
            )
            .map_err(|e| e.to_string())?,
    );
    // No desactivar conectores ajenos antes de disponer de una salida utilizable.
    let (device, drm_notifier) =
        DrmDevice::new(DrmDeviceFd::new(fd.clone()), false).map_err(|e| e.to_string())?;
    let gbm = GbmDevice::new(fd).map_err(|e| e.to_string())?;
    let egl = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|e| e.to_string())?;
    let context = EGLContext::new(&egl).map_err(|e| e.to_string())?;
    let mut renderer = unsafe { GlowRenderer::new(context) }.map_err(|e| e.to_string())?;
    log_renderer(&mut renderer)?;
    let mut state = CairnState::new(
        &mut display,
        &event_loop.handle(),
        event_loop.get_signal(),
        &config,
        "drm",
    )?;
    init_dmabuf(&mut state, &mut renderer)?;
    let scanout = Rc::new(RefCell::new(Scanout {
        device,
        gbm,
        renderer,
        surface: None,
        damage: OutputDamageTracker::from_output(&state.output),
        active: true,
        blanked: false,
        pending: false,
        idle_since: None,
        rescan: false,
        error: None,
    }));
    scanout.borrow_mut().configure(&mut state)?;
    let mut input =
        Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    input
        .udev_assign_seat(&seat)
        .map_err(|_| "no se pudo asignar seat a libinput")?;
    event_loop
        .handle()
        .insert_source(
            LibinputInputBackend::new(input.clone()),
            |event, _, state| {
                state.track_touchpad(&event);
                state.handle_input_event(event)
            },
        )
        .map_err(|e| e.to_string())?;
    let flip = scanout.clone();
    event_loop
        .handle()
        .insert_source(drm_notifier, move |event, _, state| {
            let mut output = flip.borrow_mut();
            match event {
                DrmEvent::VBlank(crtc) => {
                    if let Some(surface) = output.surface.as_mut() {
                        if surface.crtc() == crtc {
                            match surface.frame_submitted() {
                                Ok(Some(())) => {
                                    output.pending = false;
                                    if let Err(e) = state.presented() {
                                        output.error = Some(e);
                                    }
                                    state.send_frame_callbacks();
                                }
                                Ok(None) => {}
                                Err(e) if lost_master(&e) => output.pending = false,
                                Err(e) => output.error = Some(e.to_string()),
                            }
                        }
                    }
                }
                DrmEvent::Error(e) if lost_master(&e) => output.pending = false,
                DrmEvent::Error(e) => output.error = Some(e.to_string()),
            }
        })
        .map_err(|e| e.to_string())?;
    let hotplug = scanout.clone();
    event_loop
        .handle()
        .insert_source(
            UdevBackend::new(&seat).map_err(|e| e.to_string())?,
            move |event, _, _| {
                let mut output = hotplug.borrow_mut();
                let id = match event {
                    UdevEvent::Added { device_id, .. }
                    | UdevEvent::Changed { device_id }
                    | UdevEvent::Removed { device_id } => device_id,
                };
                if id == output.device.device_id() {
                    output.rescan = true;
                }
            },
        )
        .map_err(|e| e.to_string())?;
    let lifecycle = scanout.clone();
    event_loop
        .handle()
        .insert_source(notifier, move |event, _, state| {
            let mut output = lifecycle.borrow_mut();
            match event {
                SessionEvent::PauseSession => {
                    eprintln!("{{\"session\":\"paused\"}}");
                    input.suspend();
                    output.active = false;
                    output.device.pause();
                }
                SessionEvent::ActivateSession => {
                    if let Err(e) = input.resume() {
                        output.error = Some(format!("libinput resume: {e:?}"));
                    }
                    if let Err(e) = output.device.activate(false) {
                        output.error = Some(e.to_string());
                    }
                    eprintln!("{{\"session\":\"active\"}}");
                    output.active = true;
                    output.pending = false;
                    output.rescan = true;
                    state.last_presented = None;
                    state.wake();
                }
            }
        })
        .map_err(|e| e.to_string())?;
    eprintln!(
        "cairn-compositor [drm]: nodo={} seat={} WAYLAND_DISPLAY={}",
        node.display(),
        seat,
        state.socket_name.to_string_lossy()
    );
    while !state.shutdown_requested {
        let requests = display
            .dispatch_clients(&mut state)
            .map_err(|e| e.to_string())?;
        if requests > 0 {
            state.wake();
        }
        state.space.refresh();
        state.sync_toplevels();
        state.popups.cleanup();
        if let Some(vt) = state.requested_vt.take() {
            if let Err(error) = session.change_vt(vt) {
                eprintln!("cairn-compositor: no se pudo activar VT {vt}: {error}");
            }
        }
        state.power_tick();
        {
            let mut output = scanout.borrow_mut();
            if output.active && output.blanked != state.power.blanked {
                let blanked = state.power.blanked;
                output.set_blanked(blanked, &mut state);
            }
            if let Some(error) = output.error.take() {
                return Err(error);
            }
            if output.active && output.rescan {
                output.rescan = false;
                output.configure(&mut state)?;
            }
            if output.active {
                import_dmabufs(&mut state, &mut output.renderer);
            }
            output.render(&mut state)?;
        }
        display.flush_clients().map_err(|e| e.to_string())?;
        // Los programas, la entrada y la pantalla despiertan el bucle; el plazo
        // solo marca el ritmo mientras algo se mueve.
        let timeout = Duration::from_millis(if state.resting() { 250 } else { 16 });
        event_loop
            .dispatch(Some(timeout), &mut state)
            .map_err(|e| e.to_string())?;
    }
    state.frame_intervals.flush().map_err(|e| e.to_string())?;
    state.metrics.flush().map_err(|e| e.to_string())?;
    eprintln!(
        "{{\"backend\":\"drm-idle\",\"frames\":{},\"idle_frames\":{}}}",
        state.presented_frames, state.idle_frames
    );
    Ok(())
}
