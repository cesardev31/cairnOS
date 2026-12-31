//! Backend anidado (`winit` + `GlowRenderer`) para desarrollo sobre una sesión Linux existente.

use std::time::Duration;

use super::render::{
    capture_if_due, draw, import_dmabufs, init_dmabuf, log_renderer, process_captures,
};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::glow::GlowRenderer;
use smithay::backend::winit::{self, WinitEvent};
use smithay::output::Mode;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use smithay::utils::{Rectangle, Transform};

use crate::config::Config;

use crate::wayland::CairnState;

pub fn run(config: Config) -> Result<(), String> {
    let mut event_loop: EventLoop<CairnState> =
        EventLoop::try_new().map_err(|err| format!("no se pudo iniciar calloop: {err}"))?;
    let mut display: Display<CairnState> =
        Display::new().map_err(|err| format!("no se pudo crear Display Wayland: {err}"))?;

    let attributes = smithay::reexports::winit::window::WindowAttributes::default()
        .with_title("CairnOS compositor")
        .with_inner_size(smithay::reexports::winit::dpi::PhysicalSize::new(
            config.output_width as u32,
            config.output_height as u32,
        ));
    let (mut backend, mut winit_evt_loop) = winit::init_from_attributes::<GlowRenderer>(attributes)
        .map_err(|err| format!("error inicializando backend winit/GLES: {err}"))?;

    log_renderer(backend.renderer())?;

    let mut state = CairnState::new(
        &mut display,
        &event_loop.handle(),
        event_loop.get_signal(),
        &config,
        "winit",
    )?;

    init_dmabuf(&mut state, backend.renderer())?;
    let size = backend.window_size();
    state.output_size = (size.w, size.h).into();
    let mode = Mode {
        size,
        refresh: config.refresh_mhz,
    };
    state.output.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        None,
        Some((0, 0).into()),
    );
    state.output.set_preferred(mode);

    let mut damage_tracker = OutputDamageTracker::from_output(&state.output);

    eprintln!(
        "cairn-compositor [winit]: escuchando en WAYLAND_DISPLAY={}",
        state.socket_name.to_string_lossy()
    );

    let loop_signal = event_loop.get_signal();
    let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let running_cb = running.clone();

    while running.load(std::sync::atomic::Ordering::Relaxed) && !state.shutdown_requested {
        let status = winit_evt_loop.dispatch_new_events(|event| match event {
            WinitEvent::Resized { size, .. } => {
                state.output_size = (size.w, size.h).into();
                let mode = Mode {
                    size,
                    refresh: config.refresh_mhz,
                };
                state
                    .output
                    .change_current_state(Some(mode), None, None, None);
                state.output_resized();
            }
            WinitEvent::Input(input_event) => {
                state.handle_input_event(input_event);
            }
            WinitEvent::CloseRequested => {
                running_cb.store(false, std::sync::atomic::Ordering::Relaxed);
                loop_signal.stop();
            }
            WinitEvent::Focus(_) | WinitEvent::Redraw => {}
        });

        if let smithay::reexports::winit::platform::pump_events::PumpStatus::Exit(_) = status {
            break;
        }

        display
            .dispatch_clients(&mut state)
            .map_err(|e| e.to_string())?;
        state.space.refresh();
        state.pointer_tick();
        state.gaming_tick();
        state.sync_toplevels();
        state.popups.cleanup();
        state.clipboard_tick();
        state.power_tick();
        import_dmabufs(&mut state, backend.renderer());
        state.metrics.begin_frame();
        let age = backend.buffer_age().unwrap_or(0);
        {
            let (renderer, mut framebuffer) = backend
                .bind()
                .map_err(|err| format!("error enlazando framebuffer winit: {err}"))?;
            let (sync, damaged) = draw(&state, renderer, &mut framebuffer, age, &mut damage_tracker)?;
            state.capture.scene += u64::from(damaged);
            sync.wait().map_err(|e| e.to_string())?;
        }
        let damage = [Rectangle::from_size(backend.window_size())];
        backend
            .submit(Some(&damage))
            .map_err(|err| format!("error presentando salida winit: {err}"))?;
        let _ = state.metrics.end_frame_and_maybe_log();

        state.presented()?;
        if state.lock.active { state.lock.presented(&state.output.name()); }
        capture_if_due(&state, backend.renderer());
        process_captures(&mut state, backend.renderer());
        state.send_frame_callbacks();
        display.flush_clients().map_err(|e| e.to_string())?;

        if event_loop
            .dispatch(Some(Duration::from_millis(1)), &mut state)
            .is_err()
        {
            break;
        }
    }

    state.frame_intervals.flush().map_err(|e| e.to_string())?;
    let _ = state.metrics.flush();
    Ok(())
}
