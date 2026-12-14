//! Backend nativo DRM/KMS + GBM + EGL/Glow + udev + libinput + seatd (solo Linux).
//!
//! Usa la interfaz estándar DRM/KMS sobre cualquier nodo `/dev/dri/card*` expuesto por el kernel
//! (GPU integrada Intel/AMD u otros controladores KMS sin acoplarse a un dispositivo concreto).

use std::os::fd::OwnedFd;
use std::time::Duration;

use smithay::backend::allocator::gbm::GbmDevice;
use smithay::backend::drm::{DrmDevice, DrmDeviceFd};
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::renderer::glow::GlowRenderer;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{UdevBackend, primary_gpu};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::input::Libinput;
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::wayland_server::Display;
use smithay::utils::DeviceFd;

use crate::config::Config;
use crate::wayland::CairnState;

pub fn run(config: Config) -> Result<(), String> {
    let mut event_loop: EventLoop<CairnState> =
        EventLoop::try_new().map_err(|err| format!("no se pudo iniciar calloop: {err}"))?;
    let mut display: Display<CairnState> =
        Display::new().map_err(|err| format!("no se pudo crear Display Wayland: {err}"))?;

    let (mut session, notifier) = LibSeatSession::new()
        .map_err(|err| format!("no se pudo abrir sesión libseat/seatd: {err}"))?;
    let seat_name = session.seat();

    let primary_node = primary_gpu(&seat_name)
        .map_err(|err| format!("error consultando GPU primaria en udev: {err}"))?
        .ok_or_else(|| String::from("no se detectó ningún nodo DRM en /dev/dri"))?;

    let fd: OwnedFd = session
        .open(
            &primary_node,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        )
        .map_err(|err| {
            format!(
                "no se pudo abrir nodo DRM {}: {err}",
                primary_node.display()
            )
        })?;
    let device_fd = DeviceFd::from(fd);

    let (mut drm_device, drm_notifier) = DrmDevice::new(DrmDeviceFd::new(device_fd.clone()), true)
        .map_err(|err| format!("error creando DrmDevice: {err}"))?;
    let gbm_device =
        GbmDevice::new(device_fd).map_err(|err| format!("error creando GbmDevice: {err}"))?;
    let egl_display = unsafe { EGLDisplay::new(gbm_device.clone()) }
        .map_err(|err| format!("error inicializando EGLDisplay sobre GBM: {err}"))?;
    let egl_context =
        EGLContext::new(&egl_display).map_err(|err| format!("error creando EGLContext: {err}"))?;
    let _renderer = unsafe { GlowRenderer::new(egl_context) }
        .map_err(|err| format!("error creando GlowRenderer: {err}"))?;

    let mut libinput_context =
        Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput_context
        .udev_assign_seat(&seat_name)
        .map_err(|_| format!("no se pudo asignar el seat '{seat_name}' a libinput"))?;
    let libinput_backend = LibinputInputBackend::new(libinput_context.clone());

    let udev_backend = UdevBackend::new(&seat_name)
        .map_err(|err| format!("error iniciando UdevBackend: {err}"))?;

    let mut state = CairnState::new(
        &mut display,
        &event_loop.handle(),
        event_loop.get_signal(),
        &config,
        "drm",
    )?;

    event_loop
        .handle()
        .insert_source(libinput_backend, |event, _, state| {
            state.handle_input_event(event);
        })
        .map_err(|err| format!("error registrando libinput en calloop: {err}"))?;

    event_loop
        .handle()
        .insert_source(drm_notifier, |_event, _meta, state| {
            state.metrics.begin_frame();
            state.send_frame_callbacks();
            let _ = state.metrics.end_frame_and_maybe_log();
        })
        .map_err(|err| format!("error registrando DrmDeviceNotifier en calloop: {err}"))?;

    event_loop
        .handle()
        .insert_source(udev_backend, |_event, _, _state| {})
        .map_err(|err| format!("error registrando UdevBackend en calloop: {err}"))?;

    let mut libinput_for_session = libinput_context;
    event_loop
        .handle()
        .insert_source(notifier, move |event, _, _state| match event {
            SessionEvent::PauseSession => {
                libinput_for_session.suspend();
                drm_device.pause();
            }
            SessionEvent::ActivateSession => {
                let _ = libinput_for_session.resume();
                let _ = drm_device.activate(false);
            }
        })
        .map_err(|err| format!("error registrando notificador de sesión libseat: {err}"))?;

    eprintln!(
        "cairn-compositor [drm]: nodo={} seat={} WAYLAND_DISPLAY={}",
        primary_node.display(),
        seat_name,
        state.socket_name.to_string_lossy()
    );

    event_loop
        .run(Some(Duration::from_millis(16)), &mut state, |state| {
            state.space.refresh();
            let _ = display.dispatch_clients(state);
            let _ = display.flush_clients();
        })
        .map_err(|err| format!("error en bucle principal DRM: {err}"))?;

    let _ = state.metrics.flush();
    Ok(())
}
