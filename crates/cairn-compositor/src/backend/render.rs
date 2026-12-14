//! Renderizado compartido por salidas anidadas y DRM.
use crate::{scene::BACKGROUND_RGBA, wayland::CairnState};
use smithay::backend::renderer::gles::element::TextureShaderElement;
use smithay::backend::renderer::{
    damage::OutputDamageTracker,
    element::{
        AsRenderElements, Kind,
        memory::MemoryRenderBufferRenderElement,
        render_elements,
        solid::SolidColorRenderElement,
        surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
    },
    glow::GlowRenderer,
    sync::SyncPoint,
};
use smithay::desktop::layer_map_for_output;
use smithay::reexports::glow::{HasContext, RENDERER, VENDOR, VERSION};
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::shell::wlr_layer::Layer;
use std::cell::{Cell, RefCell};

use super::blur::Blur;
use crate::wayland::background_effect;

render_elements! {
    /// Contenido de ventanas y capas inferiores, con los marcos de servidor.
    pub WindowElement<=GlowRenderer>;
    Surface=WaylandSurfaceRenderElement<GlowRenderer>,
    Decoration=MemoryRenderBufferRenderElement<GlowRenderer>,
}

render_elements! {
    CursorElement<=GlowRenderer>;
    Window=WindowElement,
    Surface=WaylandSurfaceRenderElement<GlowRenderer>,
    Fallback=SolidColorRenderElement,
    Named=MemoryRenderBufferRenderElement<GlowRenderer>,
    Glass=TextureShaderElement,
}

thread_local! {
    /// Programas y texturas de vidrio del renderer de este hilo (una salida).
    static BLUR: RefCell<Option<Blur>> = const { RefCell::new(None) };
    /// Con un renderer por software el desenfoque cuesta cientos de ms por
    /// cuadro: se omite y las superficies quedan con su relleno translúcido.
    static SOFTWARE: Cell<bool> = const { Cell::new(false) };
}

/// Superficies de las capas dadas, de delante hacia atrás.
fn layer_elements(
    renderer: &mut GlowRenderer,
    state: &CairnState,
    layers: &[Layer],
    scale: f64,
) -> Vec<WaylandSurfaceRenderElement<GlowRenderer>> {
    let map = layer_map_for_output(&state.output);
    let mut out = Vec::new();
    for &layer in layers {
        for surface in map.layers_on(layer).rev() {
            let Some(geometry) = map.layer_geometry(surface) else {
                continue;
            };
            out.extend(render_elements_from_surface_tree(
                renderer,
                surface.wl_surface(),
                geometry.loc.to_f64().to_physical(scale).to_i32_round(),
                scale,
                1.0,
                Kind::Unspecified,
            ));
        }
    }
    out
}

/// Regiones de vidrio de las capas superiores, en coordenadas de la salida.
fn glass_rects(state: &CairnState) -> Vec<Rectangle<i32, Logical>> {
    let map = layer_map_for_output(&state.output);
    let mut rects = Vec::new();
    for layer in [Layer::Overlay, Layer::Top] {
        for surface in map.layers_on(layer) {
            let Some(geometry) = map.layer_geometry(surface) else {
                continue;
            };
            rects.extend(
                background_effect::current(surface.wl_surface())
                    .into_iter()
                    .filter_map(|r| {
                        Rectangle::new(r.loc + geometry.loc, r.size).intersection(geometry)
                    }),
            );
        }
    }
    rects
}

/// Ventanas de delante hacia atrás; cada una seguida de su marco.
fn window_elements(
    renderer: &mut GlowRenderer,
    state: &CairnState,
    scale: f64,
) -> Vec<WindowElement> {
    let mut out = Vec::new();
    for window in state.space.elements().rev() {
        let Some(location) = state.space.element_location(window) else {
            continue;
        };
        let origin = (location - window.geometry().loc).to_physical_precise_round(scale);
        out.extend(
            AsRenderElements::<GlowRenderer>::render_elements::<
                WaylandSurfaceRenderElement<GlowRenderer>,
            >(window, renderer, origin, scale.into(), 1.0)
            .into_iter()
            .map(WindowElement::from),
        );
        if let Some(frame) = state.decoration_element(renderer, window, scale) {
            out.push(WindowElement::from(frame));
        }
    }
    out
}

/// Escena completa: `front` (cursores), capas superiores, vidrio, ventanas y
/// capas inferiores.
fn scene_elements(
    renderer: &mut GlowRenderer,
    state: &CairnState,
    front: Vec<CursorElement>,
) -> Result<Vec<CursorElement>, String> {
    let mut elements = front;
    elements.extend(
        layer_elements(renderer, state, &[Layer::Overlay, Layer::Top], 1.0)
            .into_iter()
            .map(CursorElement::from),
    );
    let output_size = state
        .output
        .current_mode()
        .map(|mode| mode.size)
        .unwrap_or_default();
    let area = Rectangle::from_size(output_size.to_logical(1));
    let _ = area;
    let mut below = window_elements(renderer, state, 1.0);
    below.extend(
        layer_elements(renderer, state, &[Layer::Bottom, Layer::Background], 1.0)
            .into_iter()
            .map(WindowElement::from),
    );
    let rects = glass_rects(state);
    if !SOFTWARE.with(Cell::get) && !rects.is_empty() && output_size.w > 1 && output_size.h > 1 {
        // El vidrio parte de la escena a media resolución: el desenfoque borra
        // ese detalle y el coste de componerla baja a la cuarta parte.
        let mut half = window_elements(renderer, state, 0.5);
        half.extend(
            layer_elements(renderer, state, &[Layer::Bottom, Layer::Background], 0.5)
                .into_iter()
                .map(WindowElement::from),
        );
        let glass = BLUR.with(|cell| -> Result<Vec<TextureShaderElement>, String> {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                *slot = Some(Blur::new(renderer)?);
            }
            let blur = slot.as_mut().expect("vidrio inicializado");
            blur.update(renderer, &half, output_size)?;
            Ok(blur.elements(renderer, &rects))
        })?;
        elements.extend(glass.into_iter().map(CursorElement::Glass));
    }
    elements.extend(below.into_iter().map(CursorElement::from));
    Ok(elements)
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
    SOFTWARE.with(|cell| cell.set(software));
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
) -> Result<(SyncPoint, bool), String> {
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
        CursorImageStatus::Named(icon) => match state.cursors.image(icon.name()) {
            Some((buffer, (hx, hy))) => MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                ((location.0 - hx) as f64, (location.1 - hy) as f64),
                &buffer,
                None,
                None,
                None,
                Kind::Cursor,
            )
            .map(|element| vec![element.into()])
            .unwrap_or_default(),
            None => vec![
                SolidColorRenderElement::from_buffer(
                    &state.cursor_buffer,
                    location,
                    1.0,
                    1.0,
                    Kind::Cursor,
                )
                .into(),
            ],
        },
    };
    let elements = scene_elements(renderer, state, cursors)?;
    damage
        .render_output(renderer, framebuffer, age, &elements, BACKGROUND_RGBA)
        .map(|result| (result.sync, result.damage.is_some()))
        .map_err(|e| format!("{e:?}"))
}

/// Copia el framebuffer recién compuesto y lo guarda como PPM (pruebas visuales).
/// La escena se recompone en una textura propia para no alterar el framebuffer
/// presentado. Debe llamarse después de presentar: enlazar la textura cambia el
/// destino actual del contexto EGL.
pub fn capture_if_due(state: &CairnState, renderer: &mut GlowRenderer) {
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::gles::GlesTexture;
    use smithay::backend::renderer::{Bind, ExportMem, Offscreen, TextureMapping};
    use smithay::utils::Rectangle;
    use smithay::utils::Transform;
    let due = state
        .screenshot
        .borrow()
        .iter()
        .position(|(_, at)| *at <= state.presented_frames);
    let Some(index) = due else {
        return;
    };
    let (path, _) = state.screenshot.borrow_mut().remove(index);
    let Some(mode) = state.output.current_mode() else {
        return;
    };
    let (w, h) = (mode.size.w.max(0) as usize, mode.size.h.max(0) as usize);
    let region = Rectangle::from_size((w as i32, h as i32).into());
    let mut texture: GlesTexture =
        match renderer.create_buffer(Fourcc::Abgr8888, (w as i32, h as i32).into()) {
            Ok(texture) => texture,
            Err(error) => {
                eprintln!("cairn-compositor: no se pudo crear la textura de captura: {error}");
                return;
            }
        };
    let elements = match scene_elements(renderer, state, Vec::new()) {
        Ok(elements) => elements,
        Err(error) => {
            eprintln!("cairn-compositor: no se pudo preparar la captura: {error}");
            return;
        }
    };
    let mut target = match renderer.bind(&mut texture) {
        Ok(target) => target,
        Err(error) => {
            eprintln!("cairn-compositor: no se pudo enlazar la textura de captura: {error}");
            return;
        }
    };
    let mut tracker = OutputDamageTracker::from_output(&state.output);
    if let Err(error) = tracker.render_output(renderer, &mut target, 0, &elements, BACKGROUND_RGBA)
    {
        eprintln!("cairn-compositor: no se pudo componer la captura: {error:?}");
        return;
    }
    let result = renderer
        .copy_framebuffer(&target, region, Fourcc::Abgr8888)
        .and_then(|mapping| {
            let flipped = mapping.flipped();
            renderer
                .map_texture(&mapping)
                .map(|bytes| (bytes.to_vec(), flipped))
        });
    let (pixels, flipped) = match result {
        Ok(data) => data,
        Err(error) => {
            eprintln!("cairn-compositor: no se pudo copiar el framebuffer: {error}");
            return;
        }
    };
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    // La lectura de GL va de abajo arriba; la salida anidada ya se compone
    // volteada (Flipped180), así que solo en ese caso hay que invertir las filas.
    let reverse = flipped == (state.output.current_transform() == Transform::Flipped180);
    let rows: Box<dyn Iterator<Item = &[u8]>> = if reverse {
        Box::new(pixels.chunks_exact(w * 4).rev())
    } else {
        Box::new(pixels.chunks_exact(w * 4))
    };
    for row in rows {
        for px in row.as_chunks::<4>().0 {
            ppm.extend_from_slice(&px[..3]);
        }
    }
    match std::fs::write(&path, ppm) {
        Ok(()) => eprintln!(
            "{{\"screenshot\":{:?},\"size\":[{w},{h}]}}",
            path.display().to_string()
        ),
        Err(error) => eprintln!("cairn-compositor: captura {}: {error}", path.display()),
    }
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
