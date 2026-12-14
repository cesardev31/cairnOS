//! Backend anidado (`winit` + `GlowRenderer`) para desarrollo sobre una sesión Linux existente.

use std::time::Duration;

use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::glow::GlowRenderer;
use smithay::backend::winit::{self, WinitEvent};
use smithay::desktop::space::render_output;
use smithay::output::Mode;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use smithay::utils::{Rectangle, Transform};

use crate::config::Config;
use crate::scene::BACKGROUND_RGBA;
use crate::wayland::CairnState;

pub fn run(config: Config) -> Result<(), String> {
    let mut event_loop: EventLoop<CairnState> =
        EventLoop::try_new().map_err(|err| format!("no se pudo iniciar calloop: {err}"))?;
    let mut display: Display<CairnState> =
        Display::new().map_err(|err| format!("no se pudo crear Display Wayland: {err}"))?;

    let (mut backend, mut winit_evt_loop) = winit::init::<GlowRenderer>()
        .map_err(|err| format!("error inicializando backend winit/GLES: {err}"))?;

    let mut state = CairnState::new(
        &mut display,
        &event_loop.handle(),
        event_loop.get_signal(),
        &config,
        "winit",
    )?;

    let size = backend.window_size();
    state.output_size = (size.w, size.h).into();
    let mode = Mode {
        size,
        refresh: config.refresh_mhz,
    };
    state
        .output
        .change_current_state(Some(mode), Some(Transform::Flipped180), None, Some((0, 0).into()));
    state.output.set_preferred(mode);

    let mut damage_tracker = OutputDamageTracker::from_output(&state.output);

    eprintln!(
        "cairn-compositor [winit]: escuchando en WAYLAND_DISPLAY={}",
        state.socket_name.to_string_lossy()
    );

    let loop_signal = event_loop.get_signal();
    let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let running_cb = running.clone();

    while running.load(std::sync::atomic::Ordering::Relaxed) {
        let status = winit_evt_loop.dispatch_new_events(|event| match event {
            WinitEvent::Resized { size, .. } => {
                state.output_size = (size.w, size.h).into();
                let mode = Mode {
                    size,
                    refresh: config.refresh_mhz,
                };
                state.output.change_current_state(Some(mode), None, None, None);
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

        if status.is_err() {
            break;
        }

        state.metrics.begin_frame();
        let age = backend.buffer_age().unwrap_or(0);
        if let Ok((renderer, mut framebuffer)) = backend.bind() {
            let _ = render_output::<_, _, _, _>(
                &state.output,
                renderer,
                &mut framebuffer,
                1.0,
                age,
                [&state.space],
                &[],
                &mut damage_tracker,
                BACKGROUND_RGBA,
            );
        }
        let damage = [Rectangle::from_size(backend.window_size())];
        if let Err(err) = backend.submit(Some(&damage)) {
            eprintln!("cairn-compositor [winit]: error en submit: {err}");
        }
        let _ = state.metrics.end_frame_and_maybe_log();

        state.send_frame_callbacks();
        state.space.refresh();
        let _ = display.dispatch_clients(&mut state);
        let _ = display.flush_clients();

        if event_loop
            .dispatch(Some(Duration::from_millis(1)), &mut state)
            .is_err()
        {
            break;
        }
    }

    let _ = state.metrics.flush();
    Ok(())
}
