//! Presentación DRM/KMS mediante GBM, con sesión libseat y entrada libinput.
use super::render::{
    capture_if_due, draw, draw_extra, import_dmabufs, init_dmabuf, log_renderer, process_captures,
};
use crate::{config::Config, wayland::{CairnState, displays::ExtraWanted}};
use cairn_shell::displays::{Head as DisplayHead, Mode as DisplayMode, Placed, Wanted, arrange};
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
    drm::control::{self, Device as ControlDevice, ModeTypeFlags, connector},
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

/// Una pantalla encendida: su CRTC, su cadena de búferes y su daño.
struct Head {
    /// Nombre del conector (`eDP-1`, `HDMI-A-1`).
    name: String,
    mode: control::Mode,
    surface: Surface,
    damage: OutputDamageTracker,
    /// La principal: barra, dock, isla y capturas.
    primary: bool,
    pending: bool,
    lock_frame: bool,
}

struct Scanout {
    device: DrmDevice,
    gbm: GbmDevice<DeviceFd>,
    renderer: GlowRenderer,
    heads: Vec<Head>,
    /// Último cuadro sin daño; mientras dure el intervalo del modo no se vuelve a componer.
    idle_since: Option<Instant>,
    active: bool,
    /// Pantalla apagada para ahorrar energía (DPMS): no se compone nada.
    blanked: bool,
    rescan: bool,
    /// Volver a leer los conectores (hotplug); un cambio de preferencias no lo necesita.
    probe: bool,
    /// Lo último que se colocó, para no tocar nada si no cambia.
    layout: Vec<Placed>,
    /// Preferencias y tapa la última vez que se colocaron las pantallas.
    seen: (Option<std::time::SystemTime>, bool),
    error: Option<String>,
}

/// Una pantalla conectada, tal como la ve DRM.
struct Connected {
    handle: connector::Handle,
    info: connector::Info,
    head: DisplayHead,
    /// Modos de DRM en el mismo orden que `head.modes`.
    modes: Vec<control::Mode>,
}

impl Scanout {
    fn edid(&self, handle: connector::Handle) -> Option<String> {
        let props = self.device.get_properties(handle).ok()?;
        for (id, value) in props.iter() {
            let info = self.device.get_property(*id).ok()?;
            if info.name().to_bytes() == b"EDID" && *value != 0 {
                return cairn_shell::displays::edid_name(&self.device.get_property_blob(*value).ok()?);
            }
        }
        None
    }

    fn connected(&self) -> Result<Vec<Connected>, String> {
        let resources = self.device.resource_handles().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for handle in resources.connectors() {
            let info = self.device.get_connector(*handle, self.probe).map_err(|e| e.to_string())?;
            if info.state() != connector::State::Connected || info.modes().is_empty() {
                continue;
            }
            let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
            let mut modes: Vec<control::Mode> = Vec::new();
            let mut listed: Vec<DisplayMode> = Vec::new();
            let mut preferred = 0;
            for mode in info.modes() {
                let output = smithay::output::Mode::from(*mode);
                let listed_mode = DisplayMode { width: output.size.w, height: output.size.h, refresh: output.refresh.max(0) as u32 };
                if mode.mode_type().contains(ModeTypeFlags::PREFERRED) && !listed.contains(&listed_mode) {
                    preferred = listed.len();
                }
                if !listed.contains(&listed_mode) {
                    listed.push(listed_mode);
                    modes.push(*mode);
                }
            }
            let head = DisplayHead { connector: name, name: self.edid(*handle).unwrap_or_default(), modes: listed, preferred };
            out.push(Connected { handle: *handle, info, head, modes });
        }
        Ok(out)
    }

    /// Apaga las pantallas (sin planos y DPMS apagado) o las vuelve a encender
    /// con un cuadro completo.
    fn set_blanked(&mut self, blanked: bool, state: &mut CairnState) {
        self.blanked = blanked;
        for head in &mut self.heads {
            if blanked {
                if let Err(e) = head.surface.surface().clear() {
                    self.error = Some(format!("no se pudo apagar la pantalla: {e}"));
                }
            } else {
                head.surface.reset_buffers();
                head.damage = OutputDamageTracker::new(smithay::output::Mode::from(head.mode).size, 1.0, Transform::Normal);
            }
            head.pending = false;
        }
        if !blanked {
            if let Some(primary) = self.heads.iter_mut().find(|h| h.primary) {
                primary.damage = OutputDamageTracker::from_output(&state.output);
            }
            self.idle_since = None;
            state.last_presented = None;
            state.wake();
        }
        eprintln!("{{\"power\":\"screen\",\"on\":{}}}", !blanked);
    }

    /// Enciende y coloca las pantallas según lo elegido en Ajustes; las que no
    /// se usan se apagan.
    fn configure(&mut self, state: &mut CairnState) -> Result<(), String> {
        let connected = self.connected()?;
        self.probe = false;
        let prefs = cairn_shell::preferences::cached();
        self.seen = (prefs.0, state.power.lid_closed());
        let mut wanted = prefs.1.as_ref().map(Wanted::from_prefs).unwrap_or_default();
        wanted.lid_closed = state.power.lid_closed();
        let heads: Vec<DisplayHead> = connected.iter().map(|c| c.head.clone()).collect();
        publish(&heads);
        // Con un monitor externo, cerrar la tapa no suspende: se sigue en él.
        state.power.external = heads.iter().any(|h| !h.internal()) && heads.iter().any(|h| h.internal());
        let placed = arrange(&heads, &wanted);
        let same_heads = self.heads.len() == placed.len()
            && placed.iter().all(|p| self.heads.iter().any(|h| h.name == p.connector));
        if same_heads && placed == self.layout {
            return Ok(());
        }
        if placed.is_empty() {
            self.heads.clear();
            self.layout.clear();
            eprintln!("cairn-compositor [drm]: sin salida conectada; esperando hotplug");
            return Ok(());
        }
        // Las que se dejan de usar se apagan antes de soltarlas.
        let old = std::mem::take(&mut self.heads);
        let mut reused = Vec::new();
        for head in old {
            let keep = placed.iter().find(|p| p.connector == head.name).is_some_and(|p| {
                let m = smithay::output::Mode::from(head.mode);
                (m.size.w, m.size.h, m.refresh.max(0) as u32) == (p.mode.width, p.mode.height, p.mode.refresh)
            });
            if keep {
                reused.push(head);
            } else if let Err(e) = head.surface.surface().clear() {
                eprintln!("cairn-compositor [drm]: no se pudo apagar {}: {e}", head.name);
            }
        }
        let resources = self.device.resource_handles().map_err(|e| e.to_string())?;
        // Pantallas conectadas que no se usan pero siguen encendidas (por el
        // firmware o la consola): se apagan para que no enseñen algo viejo.
        for item in connected.iter().filter(|c| !placed.iter().any(|p| p.connector == c.head.connector)) {
            let crtc = item.info.current_encoder().and_then(|e| self.device.get_encoder(e).ok()).and_then(|e| e.crtc());
            if let (Some(crtc), Some(mode)) = (crtc, item.modes.first()) {
                if let Ok(surface) = self.device.create_surface(crtc, *mode, &[item.handle]) {
                    let _ = surface.clear();
                }
            }
        }
        let mut heads = Vec::new();
        let mut extras = Vec::new();
        for place in &placed {
            let Some(item) = connected.iter().find(|c| c.head.connector == place.connector) else { continue };
            let index = item.head.modes.iter().position(|m| *m == place.mode).unwrap_or(item.head.preferred);
            let mode = item.modes[index.min(item.modes.len() - 1)];
            let head = match reused.iter().position(|h| h.name == place.connector) {
                Some(i) => reused.remove(i),
                None => {
                    let busy: Vec<_> = heads.iter().chain(reused.iter()).map(|h: &Head| h.surface.crtc()).collect();
                    let mut created = None;
                    'search: for encoder in item.info.encoders() {
                        let encoder = self.device.get_encoder(*encoder).map_err(|e| e.to_string())?;
                        for crtc in resources.filter_crtcs(encoder.possible_crtcs()) {
                            if busy.contains(&crtc) {
                                continue;
                            }
                            let Ok(surface) = self.device.create_surface(crtc, mode, &[item.handle]) else { continue };
                            let allocator = GbmAllocator::new(self.gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
                            let surface = GbmBufferedSurface::new(
                                surface,
                                allocator,
                                &[Fourcc::Xrgb8888, Fourcc::Argb8888],
                                self.renderer.dmabuf_formats(),
                            )
                            .map_err(|e| format!("no se pudo crear swapchain GBM: {e}"))?;
                            eprintln!("cairn-compositor [drm]: conector={} crtc={:?} modo={:?}", place.connector, crtc, mode);
                            created = Some(surface);
                            break 'search;
                        }
                    }
                    let Some(surface) = created else {
                        eprintln!("cairn-compositor [drm]: sin CRTC libre para {}", place.connector);
                        continue;
                    };
                    let size = smithay::output::Mode::from(mode).size;
                    Head {
                        name: place.connector.clone(),
                        mode,
                        surface,
                        damage: OutputDamageTracker::new(size, 1.0, Transform::Normal),
                        primary: false,
                        pending: false,
                lock_frame: false,
                    }
                }
            };
            let mut head = head;
            head.primary = place.primary;
            let output_mode = smithay::output::Mode::from(mode);
            if place.primary {
                state.connector.clone_from(&place.connector);
                let resized = state.output.current_mode() != Some(output_mode);
                state.output_size = output_mode.size.to_logical(1);
                state.output.change_current_state(Some(output_mode), Some(Transform::Normal), None, None);
                state.output.set_preferred(output_mode);
                head.damage = OutputDamageTracker::from_output(&state.output);
                if resized {
                    state.output_resized();
                }
            } else {
                head.damage = OutputDamageTracker::new(output_mode.size, 1.0, Transform::Normal);
                let size = item.info.size().unwrap_or((0, 0));
                extras.push(ExtraWanted {
                    connector: place.connector.clone(),
                    name: item.head.name.clone(),
                    size_mm: (size.0 as i32, size.1 as i32),
                    mode: output_mode,
                    location: (place.x, place.y).into(),
                    mirror: place.mirror,
                });
            }
            heads.push(head);
        }
        // Las que quedaron sin usar (otra resolución) ya se apagaron arriba.
        drop(reused);
        state.place_extras(extras);
        state.pointer_location = state.clamp_pointer(state.pointer_location);
        let summary: Vec<String> = placed
            .iter()
            .map(|p| format!("{{\"connector\":{:?},\"mode\":{:?},\"x\":{},\"y\":{},\"primary\":{},\"mirror\":{}}}", p.connector, p.mode.text(), p.x, p.y, p.primary, p.mirror))
            .collect();
        eprintln!("{{\"displays\":\"layout\",\"heads\":[{}]}}", summary.join(","));
        self.heads = heads;
        self.layout = placed;
        self.idle_since = None;
        state.last_presented = None;
        state.wake();
        Ok(())
    }

    fn render(&mut self, state: &mut CairnState) -> Result<(), String> {
        if (self.blanked || !self.active || self.heads.is_empty()) && state.lock.active { state.lock.blanked(); }
        if !self.active || self.blanked || self.heads.is_empty() {
            return Ok(());
        }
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
        // Las demás pantallas primero: la principal decide si hubo cambios.
        let mut other_damaged = false;
        for head in self.heads.iter_mut().filter(|h| !h.primary && !h.pending) {
            let Some(extra) = state.extras.iter().find(|e| e.output.name() == head.name) else { continue };
            let (area, mirror) = (extra.area, extra.mirror);
            let (mut buffer, age) = head.surface.next_buffer().map_err(|e| e.to_string())?;
            let mut framebuffer = self.renderer.bind(&mut buffer).map_err(|e| e.to_string())?;
            let (sync, damaged) = draw_extra(state, &mut self.renderer, &mut framebuffer, age as usize, &mut head.damage, area, mirror, smithay::output::Mode::from(head.mode).size)?;
            drop(framebuffer);
            if !damaged {
                continue;
            }
            other_damaged = true;
            match head.surface.queue_buffer(Some(sync), None, ()) {
                Ok(()) => { head.pending = true; head.lock_frame = state.lock.active; },
                Err(error) if lost_master(&error) => {
                    self.active = false;
                    return Ok(());
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        let Some(head) = self.heads.iter_mut().find(|h| h.primary) else {
            return Ok(());
        };
        if head.pending {
            return Ok(());
        }
        state.metrics.begin_frame();
        let (mut buffer, age) = head.surface.next_buffer().map_err(|e| e.to_string())?;
        let mut framebuffer = self.renderer.bind(&mut buffer).map_err(|e| e.to_string())?;
        let (sync, damaged) = draw(
            state,
            &mut self.renderer,
            &mut framebuffer,
            age as usize,
            &mut head.damage,
        )?;
        drop(framebuffer);
        if !damaged {
            // Nada cambió: no se presenta el búfer (queda para el siguiente cuadro)
            // y la GPU no repite el page flip. Los clientes reciben su aviso de
            // cuadro al ritmo del modo.
            if other_damaged {
                // Las capturas de lo que hay en ellas también tienen algo nuevo.
                state.capture.scene += 1;
                state.wake();
            } else {
                self.idle_since = Some(Instant::now());
            }
            state.idle_frame();
            state.send_frame_callbacks();
            capture_if_due(state, &mut self.renderer);
            process_captures(state, &mut self.renderer);
            return Ok(());
        }
        self.idle_since = None;
        state.wake();
        state.capture.scene += 1;
        if let Err(error) = head.surface.queue_buffer(Some(sync), None, ()) {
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
        head.pending = true;
        head.lock_frame = state.lock.active;
        Ok(())
    }
}

/// Las pantallas conectadas, para Ajustes → Pantallas.
fn publish(heads: &[DisplayHead]) {
    let Some(path) = cairn_shell::displays::publish_path() else { return };
    let text: String = heads.iter().map(|h| h.line() + "\n").collect();
    if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return;
    }
    let partial = path.with_extension("new");
    if std::fs::write(&partial, text).and_then(|_| std::fs::rename(&partial, &path)).is_err() {
        eprintln!("cairn-compositor [drm]: no se pudieron publicar las pantallas");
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
        heads: Vec::new(),
        active: true,
        blanked: false,
        idle_since: None,
        rescan: false,
        probe: true,
        layout: Vec::new(),
        seen: (None, false),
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
                    let mut failure = None;
                    if let Some(head) = output.heads.iter_mut().find(|h| h.surface.crtc() == crtc) {
                        match head.surface.frame_submitted() {
                            Ok(Some(())) => {
                                head.pending = false;
                                if head.lock_frame {
                                    let name = if head.primary { state.output.name() } else { head.name.clone() };
                                    state.lock.presented(&name);
                                }
                                // Los avisos de cuadro van al ritmo de la principal.
                                if head.primary {
                                    if let Err(e) = state.presented() {
                                        failure = Some(e);
                                    }
                                    state.send_frame_callbacks();
                                }
                            }
                            Ok(None) => {}
                            Err(e) if lost_master(&e) => head.pending = false,
                            Err(e) => failure = Some(e.to_string()),
                        }
                    }
                    if failure.is_some() {
                        output.error = failure;
                    }
                }
                DrmEvent::Error(e) if lost_master(&e) => output.heads.iter_mut().for_each(|h| h.pending = false),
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
                    output.probe = true;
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
                    // Otra sesión pudo cambiar los modos: se rehacen todas las pantallas.
                    output.heads.clear();
                    output.layout.clear();
                    output.rescan = true;
                    output.probe = true;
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
        state.pointer_tick();
        state.gaming_tick();
        state.sync_toplevels();
        state.popups.cleanup();
        if let Some(vt) = state.requested_vt.take() {
            if let Err(error) = session.change_vt(vt) {
                eprintln!("cairn-compositor: no se pudo activar VT {vt}: {error}");
            }
        }
        state.power_tick();
        state.clipboard_tick();
        {
            let mut output = scanout.borrow_mut();
            if output.active && output.blanked != state.power.blanked {
                let blanked = state.power.blanked;
                output.set_blanked(blanked, &mut state);
            }
            if let Some(error) = output.error.take() {
                return Err(error);
            }
            // Otra elección en Ajustes o la tapa: se vuelven a colocar las pantallas.
            let seen = (cairn_shell::preferences::cached().0, state.power.lid_closed());
            if seen != output.seen {
                output.rescan = true;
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
    state.finish_plays(true);
    state.frame_intervals.flush().map_err(|e| e.to_string())?;
    state.metrics.flush().map_err(|e| e.to_string())?;
    eprintln!(
        "{{\"backend\":\"drm-idle\",\"frames\":{},\"idle_frames\":{}}}",
        state.presented_frames, state.idle_frames
    );
    Ok(())
}
