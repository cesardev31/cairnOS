//! Renderizado compartido por salidas anidadas y DRM.
use crate::{scene::BACKGROUND_RGBA, wayland::CairnState};
use smithay::backend::renderer::{
    damage::OutputDamageTracker,
    element::{
        Kind, render_elements,
        solid::SolidColorRenderElement,
        surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
    },
    glow::GlowRenderer,
    sync::SyncPoint,
};
use smithay::desktop::space::render_output;
use smithay::reexports::glow::{HasContext, RENDERER, VENDOR, VERSION};

render_elements! {
    CursorElement<=GlowRenderer>;
    Surface=WaylandSurfaceRenderElement<GlowRenderer>,
    Fallback=SolidColorRenderElement,
}

pub fn log_renderer(renderer: &mut GlowRenderer) -> Result<(), String> {
    let (name, vendor, version) = renderer
        .with_context(|gl| unsafe {
            (
                gl.get_parameter_string(RENDERER),
                gl.get_parameter_string(VENDOR),
                gl.get_parameter_string(VERSION),
            )
        })
        .map_err(|e| e.to_string())?;
    let software = ["llvmpipe", "softpipe", "swrast", "software"]
        .iter()
        .any(|s| name.to_lowercase().contains(s));
    eprintln!(
        "{{\"renderer\":{name:?},\"vendor\":{vendor:?},\"version\":{version:?},\"software\":{software}}}"
    );
    Ok(())
}

pub fn draw(
    state: &CairnState,
    renderer: &mut GlowRenderer,
    framebuffer: &mut smithay::backend::renderer::gles::GlesTarget<'_>,
    age: usize,
    damage: &mut OutputDamageTracker,
) -> Result<SyncPoint, String> {
    use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
    let location = (
        state.pointer_location.x as i32,
        state.pointer_location.y as i32,
    );
    let cursors: Vec<CursorElement> = match &state.cursor_status {
        CursorImageStatus::Hidden => Vec::new(),
        CursorImageStatus::Surface(surface) => {
            let hotspot = smithay::wayland::compositor::with_states(surface, |states| {
                states
                    .data_map
                    .get::<CursorImageSurfaceData>()
                    .map(|data| data.lock().unwrap().hotspot)
                    .unwrap_or_default()
            });
            render_elements_from_surface_tree(
                renderer,
                surface,
                (location.0 - hotspot.x, location.1 - hotspot.y),
                1.0,
                1.0,
                Kind::Cursor,
            )
        }
        CursorImageStatus::Named(_) => vec![
            SolidColorRenderElement::from_buffer(
                &state.cursor_buffer,
                location,
                1.0,
                1.0,
                Kind::Cursor,
            )
            .into(),
        ],
    };
    render_output(
        &state.output,
        renderer,
        framebuffer,
        1.0,
        age,
        [&state.space],
        &cursors,
        damage,
        BACKGROUND_RGBA,
    )
    .map(|result| result.sync)
    .map_err(|e| e.to_string())
}

/// Publica los formatos que el renderer realmente puede importar y el dispositivo EGL.
pub fn init_dmabuf(state: &mut CairnState, renderer: &mut GlowRenderer) -> Result<(), String> {
    use smithay::backend::{egl::EGLDevice, renderer::ImportDma};
    use smithay::wayland::dmabuf::DmabufFeedbackBuilder;
    use std::os::unix::fs::MetadataExt;
    let formats: Vec<_> = renderer.dmabuf_formats().into_iter().collect();
    if formats.is_empty() {
        return Ok(());
    }
    let node = EGLDevice::device_for_display(renderer.egl_context().display()).and_then(|device| {
        device
            .render_device_path()
            .or_else(|_| device.drm_device_path())
    });
    if let Ok(path) = node {
        let device = std::fs::metadata(&path).map_err(|e| e.to_string())?.rdev();
        let feedback = DmabufFeedbackBuilder::new(device, formats)
            .build()
            .map_err(|e| e.to_string())?;
        state
            .dmabuf_state
            .create_global_with_default_feedback::<CairnState>(&state.display_handle, &feedback);
        eprintln!(
            "cairn-compositor: linux-dmabuf dispositivo={}",
            path.display()
        );
    } else {
        state
            .dmabuf_state
            .create_global::<CairnState>(&state.display_handle, formats);
    }
    Ok(())
}

pub fn import_dmabufs(state: &mut CairnState, renderer: &mut GlowRenderer) {
    use smithay::backend::renderer::ImportDma;
    for (buffer, notifier) in std::mem::take(&mut state.dmabuf_imports) {
        match renderer.import_dmabuf(&buffer, None) {
            Ok(_) => {
                if notifier.successful::<CairnState>().is_ok() {
                    state.imported_dmabufs += 1;
                    if state.imported_dmabufs == 1 {
                        eprintln!("{{\"dmabuf_imported\":true}}");
                    }
                }
            }
            Err(error) => {
                eprintln!("cairn-compositor: importación dmabuf rechazada: {error}");
                notifier.failed();
            }
        }
    }
}
