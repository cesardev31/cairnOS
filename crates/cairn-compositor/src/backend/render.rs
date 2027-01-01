//! Renderizado compartido por salidas anidadas y DRM.
use crate::{scene::BACKGROUND_RGBA, wayland::CairnState};
use smithay::backend::renderer::{
    damage::OutputDamageTracker,
    element::{
        AsRenderElements, Kind,
        memory::MemoryRenderBufferRenderElement,
        render_elements,
        solid::SolidColorRenderElement,
        surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
        utils::{Relocate, RelocateRenderElement, RescaleRenderElement},
    },
    glow::GlowRenderer,
    sync::SyncPoint,
};
use smithay::desktop::{PopupManager, layer_map_for_output};
use smithay::output::Output;
use smithay::reexports::glow::{HasContext, RENDERER, VENDOR, VERSION};
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale};
use smithay::wayland::shell::wlr_layer::Layer;
use std::cell::{Cell, RefCell};
use std::time::Instant;

use super::clip::{self, ClippedSurface};
use smithay::wayland::alpha_modifier::AlphaModifierSurfaceCachedState;
use smithay::wayland::compositor::with_states;

use super::blur::{Blur, FadedShape, GlassElement, GlassShape};
use crate::wayland::Shot;
use crate::wayland::animation::frame_of;
use crate::wayland::background_effect;

render_elements! {
    /// Contenido de ventanas y capas inferiores, con los marcos de servidor.
    pub WindowElement<=GlowRenderer>;
    Clipped=ClippedSurface,
    Surface=WaylandSurfaceRenderElement<GlowRenderer>,
    Decoration=super::frame::FrameElement,
}

render_elements! {
    /// Ventana tal cual o escalada y desplazada por una animación.
    pub SceneWindowElement<=GlowRenderer>;
    Plain=WindowElement,
    Animated=RelocateRenderElement<RescaleRenderElement<WindowElement>>,
    Glass=GlassElement,
}

render_elements! {
    CursorElement<=GlowRenderer>;
    Window=SceneWindowElement,
    Surface=WaylandSurfaceRenderElement<GlowRenderer>,
    Fallback=SolidColorRenderElement,
    Named=MemoryRenderBufferRenderElement<GlowRenderer>,
    Glass=GlassElement,
    /// La portada del modo consola al entrar y al salir.
    Home=RescaleRenderElement<WaylandSurfaceRenderElement<GlowRenderer>>,
}

render_elements! {
    /// Lo que muestra una pantalla además de la principal.
    ExtraElement<=GlowRenderer>;
    Scene=RelocateRenderElement<SceneWindowElement>,
    Cursor=CursorElement,
    Wallpaper=RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlowRenderer>>>,
    Mirror=RelocateRenderElement<RescaleRenderElement<CursorElement>>,
}

thread_local! {
    /// Programas y texturas de vidrio del renderer de este hilo (una salida).
    static BLUR: RefCell<Option<Blur>> = const { RefCell::new(None) };
    /// Vidrio de las ventanas: el fondo (capas `Bottom`/`Background`)
    /// desenfocado. Solo se recalcula si cambia el fondo, así que cuesta lo
    /// mismo con una ventana que con veinte.
    static WINDOW_BLUR: RefCell<Option<Blur>> = const { RefCell::new(None) };
    /// Vidrio de las capas de cada pantalla además de la principal, por su nombre.
    static EXTRA_BLUR: RefCell<Vec<(String, Blur)>> = const { RefCell::new(Vec::new()) };
    /// Con un renderer por software el desenfoque cuesta cientos de ms por
    /// cuadro: se omite y las superficies quedan con su relleno translúcido.
    static SOFTWARE: Cell<bool> = const { Cell::new(false) };
}

/// Superficies de las capas dadas de una pantalla, de delante hacia atrás. Sin las que
/// sobran en el modo consola.
fn layer_elements(
    renderer: &mut GlowRenderer,
    state: &CairnState,
    output: &Output,
    layers: &[Layer],
    scale: f64,
    offset: (i32, i32),
) -> Vec<WaylandSurfaceRenderElement<GlowRenderer>> {
    layer_surfaces(renderer, output, layers, scale, offset, |layer| !state.stage_hides(output, layer))
}

fn layer_surfaces(
    renderer: &mut GlowRenderer,
    output: &Output,
    layers: &[Layer],
    scale: f64,
    offset: (i32, i32),
    wanted: impl Fn(&smithay::desktop::LayerSurface) -> bool,
) -> Vec<WaylandSurfaceRenderElement<GlowRenderer>> {
    let map = layer_map_for_output(output);
    let mut out = Vec::new();
    for &layer in layers {
        for surface in map.layers_on(layer).rev().filter(|s| wanted(s)) {
            let Some(geometry) = map.layer_geometry(surface) else {
                continue;
            };
            out.extend(render_elements_from_surface_tree(
                renderer,
                surface.wl_surface(),
                geometry.loc.to_f64().to_physical(scale).to_i32_round() + Point::from(offset),
                scale,
                1.0,
                Kind::Unspecified,
            ));
        }
    }
    out
}

/// La portada del modo consola en la pantalla de `area`, con la opacidad y el tamaño que
/// lleva al entrar o al salir.
fn home_elements(renderer: &mut GlowRenderer, state: &CairnState, area: Rectangle<i32, Logical>, scale: f64) -> Vec<CursorElement> {
    let Some((surface, seen, near)) = state.stage_home(area) else { return Vec::new() };
    let middle = Point::<f64, Logical>::from((area.size.w as f64 / 2., area.size.h as f64 / 2.)).to_physical(scale).to_i32_round();
    let home = render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlowRenderer>>(renderer, surface, (0, 0), scale, seen, Kind::Unspecified);
    let home = home.into_iter().map(|e| match near == 1. {
        true => CursorElement::from(e),
        false => CursorElement::Home(RescaleRenderElement::from_element(e, middle, near)),
    });
    let dark = state.stage_veil();
    let veil = (dark > 0.).then(|| {
        // Cada paso es otra versión, para que se vuelva a dibujar.
        let step = (dark * 255.) as usize;
        let size = area.size.to_f64().to_physical(scale).to_i32_round();
        CursorElement::Fallback(SolidColorRenderElement::new(state.veil.clone(), Rectangle::from_size(size), step, [0., 0., 0., dark], Kind::Unspecified))
    });
    veil.into_iter().chain(home).collect()
}

/// Negro detrás de la ventana del escenario que no llena la pantalla, o en la pantalla que se
/// queda a oscuras.
fn black(state: &CairnState, size: smithay::utils::Size<i32, Physical>) -> CursorElement {
    let element = SolidColorRenderElement::new(state.black.clone(), Rectangle::from_size(size), 0, [0., 0., 0., 1.], Kind::Unspecified);
    CursorElement::Fallback(element)
}

/// Lo que se ve en una pantalla: sus ventanas de delante hacia atrás, hasta la que la tapa
/// entera. Dibujar lo de detrás no cambiaría nada.
struct Visible<'a> {
    windows: Vec<&'a smithay::desktop::Window>,
    covered: bool,
}

impl<'a> Visible<'a> {
    fn on(state: &'a CairnState, area: Rectangle<i32, Logical>) -> Self {
        let now = Instant::now();
        let around = cairn_shell::decoration::MARGIN;
        let wide = Rectangle::<i32, Logical>::new(
            (area.loc.x - around.right as i32, area.loc.y - around.bottom as i32).into(),
            (area.size.w + (around.left + around.right) as i32, area.size.h + (around.top + around.bottom) as i32).into(),
        );
        let mut windows = Vec::new();
        for window in state.space.elements().rev() {
            let Some(content) = state.content_rect(window).filter(|_| !state.stage_arriving(window)) else { continue };
            let header = state.decoration_height(window);
            let frame = Rectangle::<i32, Logical>::new((content.loc.x, content.loc.y - header).into(), (content.size.w, content.size.h + header).into());
            // Los menús salen del marco, y lo que se mueve puede venir de otra pantalla.
            let menus = window.toplevel().is_some_and(|t| PopupManager::popups_for_surface(t.wl_surface()).next().is_some());
            if !menus && !wide.overlaps(frame) && state.animation_for(window, now).is_none() {
                continue;
            }
            windows.push(window);
            if state.covers(window, area, now) {
                return Self { windows, covered: true };
            }
        }
        Self { windows, covered: false }
    }

    /// ¿Hay alguna con marco, que lleva vidrio debajo?
    fn framed(&self, state: &CairnState) -> bool {
        self.windows.iter().any(|w| !crate::wayland::decoration::is_fullscreen(w) && !state.frameless(w))
    }
}

/// Formas de vidrio de las capas superiores, en coordenadas de la salida. Los
/// clientes las mandan como franjas; se dibujan como un rectángulo redondeado.
fn glass_shapes(state: &CairnState, output: &Output) -> Vec<FadedShape> {
    let map = layer_map_for_output(output);
    let mut shapes = Vec::new();
    for layer in [Layer::Overlay, Layer::Top] {
        for surface in map.layers_on(layer).filter(|s| !state.stage_hides(output, s)) {
            let Some(geometry) = map.layer_geometry(surface) else {
                continue;
            };
            let bands: Vec<_> = background_effect::current(surface.wl_surface())
                .into_iter()
                .filter_map(|r| Rectangle::new(r.loc + geometry.loc, r.size).intersection(geometry))
                .map(|r| (r.loc.x, r.loc.y, r.size.w, r.size.h))
                .collect();
            // El vidrio se funde a la vez que la superficie que lo pide.
            let alpha = with_states(surface.wl_surface(), |states| {
                states.cached_state.get::<AlphaModifierSurfaceCachedState>().current().multiplier_f32().unwrap_or(1.0)
            });
            shapes.extend(cairn_shell::paint::shapes_from_bands(&bands).into_iter().map(|shape| (shape, alpha)));
        }
    }
    shapes
}

/// Contorno del marco de `window` con su contenido en `content`.
fn window_shape(state: &CairnState, window: &smithay::desktop::Window, content: Rectangle<i32, Logical>) -> GlassShape {
    use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
    let maximized = window
        .toplevel()
        .is_some_and(|t| t.with_pending_state(|s| s.states.contains(State::Maximized)));
    cairn_shell::decoration::glass_shape(content.loc.x, content.loc.y, content.size.w, content.size.h, maximized, state.decoration_height(window))
}

/// Contenido y marco de `window` con su contenido en `content`.
fn single_window(
    renderer: &mut GlowRenderer,
    state: &CairnState,
    window: &smithay::desktop::Window,
    content: Rectangle<i32, Logical>,
    scale: f64,
    alpha: f32,
) -> Vec<WindowElement> {
    let origin = (content.loc - window.geometry().loc).to_physical_precise_round(scale);
    let frame = state.decoration_element_at(renderer, window, content, scale, alpha);
    let program = frame.is_some().then(|| clip::program(renderer)).flatten();
    let (Some(frame), Some(program), Some(toplevel)) = (frame, program, window.toplevel()) else {
        return AsRenderElements::<GlowRenderer>::render_elements::<WaylandSurfaceRenderElement<GlowRenderer>>(
            window,
            renderer,
            origin,
            scale.into(),
            alpha,
        )
        .into_iter()
        .map(WindowElement::from)
        .collect();
    };
    let surface = toplevel.wl_surface();
    let mut out: Vec<WindowElement> = Vec::new();
    // Los menús de la app salen del marco: van delante y sin recortar.
    for (popup, offset) in PopupManager::popups_for_surface(surface) {
        let place: Point<i32, Physical> =
            (window.geometry().loc + offset - popup.geometry().loc).to_physical_precise_round(scale);
        out.extend(render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlowRenderer>>(
            renderer,
            popup.wl_surface(),
            origin + place,
            scale,
            alpha,
            Kind::Unspecified,
        ).into_iter().map(WindowElement::from));
    }
    let ((x, y, w, h), radius) = window_shape(state, window, content);
    let shape = Rectangle::<i32, Logical>::new((x, y).into(), (w, h).into()).to_physical_precise_round(scale);
    out.extend(
        render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlowRenderer>>(
            renderer,
            surface,
            origin,
            scale,
            alpha,
            Kind::Unspecified,
        )
        .into_iter()
        .map(|e| WindowElement::from(ClippedSurface::new(e, program.clone(), shape, radius * scale as f32, scale))),
    );
    out.extend(frame.into_iter().map(WindowElement::from));
    out
}

/// Escala y desplaza `elements` (dibujados con su marco en `natural`) para que
/// el marco ocupe `target`.
fn animate(
    elements: Vec<WindowElement>,
    natural: Rectangle<f64, Logical>,
    target: Rectangle<f64, Logical>,
    scale: f64,
) -> impl Iterator<Item = SceneWindowElement> {
    let factor = Scale::from((
        target.size.w / natural.size.w.max(1.0),
        target.size.h / natural.size.h.max(1.0),
    ));
    let origin: Point<i32, Physical> = natural.loc.to_physical(scale).to_i32_round();
    let offset: Point<i32, Physical> = (target.loc - natural.loc).to_physical(scale).to_i32_round();
    elements.into_iter().map(move |element| {
        SceneWindowElement::Animated(RelocateRenderElement::from_element(
            RescaleRenderElement::from_element(element, origin, factor),
            offset,
            Relocate::Relative,
        ))
    })
}

/// Ventanas de delante hacia atrás; cada una seguida de su marco. Las que se
/// están minimizando van delante, camino del dock.
fn window_elements(
    renderer: &mut GlowRenderer,
    state: &CairnState,
    visible: &Visible,
    scale: f64,
    mut glass: Option<&mut Blur>,
) -> Vec<SceneWindowElement> {
    let now = Instant::now();
    let mut out = Vec::new();
    for animation in state.workspace_leaving(now) {
        let frame = animation.frame(now);
        let elements = single_window(
            renderer,
            state,
            &animation.window,
            animation.content,
            scale,
            frame.alpha,
        );
        out.extend(animate(
            elements,
            frame_of(animation.content, state.decoration_height(&animation.window)),
            frame.rect,
            scale,
        ));
    }
    for animation in state.minimizing(now) {
        let frame = animation.frame(now);
        let elements = single_window(
            renderer,
            state,
            &animation.window,
            animation.content,
            scale,
            frame.alpha,
        );
        out.extend(animate(
            elements,
            frame_of(animation.content, state.decoration_height(&animation.window)),
            frame.rect,
            scale,
        ));
    }
    for &window in &visible.windows {
        let Some(content) = state.content_rect(window) else {
            continue;
        };
        match state.animation_for(window, now) {
            Some(animation) => {
                let frame = animation.frame(now);
                let elements = single_window(renderer, state, window, content, scale, frame.alpha);
                out.extend(animate(elements, frame_of(content, state.decoration_height(window)), frame.rect, scale));
            }
            None => {
                let elements = single_window(renderer, state, window, content, scale, 1.0);
                // Solo las ventanas con marco del servidor llevan vidrio, bajo el marco.
                let framed = elements.iter().any(|e| matches!(e, WindowElement::Decoration(_)));
                out.extend(elements.into_iter().map(SceneWindowElement::Plain));
                if framed && let Some(blur) = glass.as_deref_mut() {
                    let shape = window_shape(state, window, content);
                    out.extend(blur.elements(renderer, &[(shape, 1.0)]).into_iter().map(SceneWindowElement::Glass));
                }
            }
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
    if state.lock.active { return Ok(lock_elements(renderer, state, state.output_size.to_physical(1))); }
    let output_size = state
        .output
        .current_mode()
        .map(|mode| mode.size)
        .unwrap_or_default();
    let area = state.primary_area();
    let mut elements = front;
    if state.stage_darkens(area) {
        elements.push(black(state, output_size));
        return Ok(elements);
    }
    // Al entrar en el modo consola la portada va por encima del escritorio, que aún está.
    let moving = state.stage_moving();
    let above: &[&[Layer]] = if moving { &[&[Layer::Overlay], &[Layer::Top]] } else { &[&[Layer::Overlay, Layer::Top]] };
    for (i, layers) in above.iter().enumerate() {
        if i == 1 {
            elements.extend(home_elements(renderer, state, area, 1.0));
        }
        let layers = layer_elements(renderer, state, &state.output, layers, 1.0, (0, 0));
        elements.extend(layers.into_iter().map(CursorElement::from));
    }
    let drawable = !SOFTWARE.with(Cell::get) && output_size.w > 1 && output_size.h > 1;
    let visible = Visible::on(state, area);
    // Lo que hay detrás de las ventanas: el fondo, la portada o nada, si una lo tapa todo.
    let bottom = |renderer: &mut GlowRenderer, scale: f64| -> Vec<CursorElement> {
        if visible.covered {
            return Vec::new();
        }
        let home = if moving { Vec::new() } else { home_elements(renderer, state, area, scale) };
        let offset = state.workspace_background_offset(scale);
        let layers = layer_elements(renderer, state, &state.output, &[Layer::Bottom, Layer::Background], scale, offset);
        home.into_iter().chain(layers.into_iter().map(CursorElement::from)).collect()
    };
    let below = if drawable && visible.framed(state) {
        let backdrop = bottom(renderer, 0.5);
        WINDOW_BLUR.with(|cell| -> Result<Vec<SceneWindowElement>, String> {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                *slot = Some(Blur::new(renderer)?);
            }
            let blur = slot.as_mut().expect("vidrio de ventanas inicializado");
            blur.update(renderer, &backdrop, output_size)?;
            Ok(window_elements(renderer, state, &visible, 1.0, Some(blur)))
        })?
    } else {
        window_elements(renderer, state, &visible, 1.0, None)
    };
    let shapes = glass_shapes(state, &state.output);
    if drawable && !shapes.is_empty() {
        // El vidrio parte de la escena a media resolución: el desenfoque borra
        // ese detalle y el coste de componerla baja a la cuarta parte.
        let mut half: Vec<CursorElement> = window_elements(renderer, state, &visible, 0.5, None).into_iter().map(CursorElement::from).collect();
        half.extend(bottom(renderer, 0.5));
        let glass = BLUR.with(|cell| -> Result<Vec<GlassElement>, String> {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                *slot = Some(Blur::new(renderer)?);
            }
            let blur = slot.as_mut().expect("vidrio inicializado");
            blur.update(renderer, &half, output_size)?;
            Ok(blur.elements(renderer, &shapes))
        })?;
        elements.extend(glass.into_iter().map(CursorElement::Glass));
    }
    elements.extend(below.into_iter().map(CursorElement::from));
    elements.extend(bottom(renderer, 1.0));
    if visible.covered {
        elements.push(black(state, output_size));
    }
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

/// Cursor actual con su punto activo en `location`.
fn cursor_elements(
    state: &CairnState,
    renderer: &mut GlowRenderer,
    location: (i32, i32),
) -> Vec<CursorElement> {
    use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
    match &state.cursor_status {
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
    }
}

fn lock_elements(renderer: &mut GlowRenderer, state: &CairnState, size: smithay::utils::Size<i32, Physical>) -> Vec<CursorElement> {
    let mut elements = Vec::new();
    if let Some(card) = state.lock.card_element(renderer, size) { elements.push(CursorElement::Named(card)); }
    elements.push(CursorElement::Fallback(state.lock.background_element(size)));
    elements
}

pub fn draw(
    state: &CairnState,
    renderer: &mut GlowRenderer,
    framebuffer: &mut smithay::backend::renderer::gles::GlesTarget<'_>,
    age: usize,
    damage: &mut OutputDamageTracker,
) -> Result<(SyncPoint, bool), String> {
    let location = (
        state.pointer_location.x as i32,
        state.pointer_location.y as i32,
    );
    let mut cursors = cursor_elements(state, renderer, location);
    cursors.extend(state.meter_element(renderer, (0, 0).into()).map(CursorElement::Named));
    let elements = scene_elements(renderer, state, cursors)?;
    damage
        .render_output(renderer, framebuffer, age, &elements, BACKGROUND_RGBA)
        .map(|result| (result.sync, result.damage.is_some()))
        .map_err(|e| format!("{e:?}"))
}

/// Ventanas y fondo de la pantalla que muestra `area`, a escala `scale`.
fn extra_scene(state: &CairnState, renderer: &mut GlowRenderer, area: Rectangle<i32, Logical>, scale: f64) -> Vec<ExtraElement> {
    let primary = state.output_size;
    let shift: Point<i32, Physical> = Point::<i32, Logical>::from((-area.loc.x, -area.loc.y)).to_f64().to_physical(scale).to_i32_round();
    let visible = Visible::on(state, area);
    let mut elements: Vec<ExtraElement> = window_elements(renderer, state, &visible, scale, None)
        .into_iter()
        .map(|e| ExtraElement::Scene(RelocateRenderElement::from_element(e, shift, Relocate::Relative)))
        .collect();
    if visible.covered {
        elements.push(ExtraElement::Cursor(black(state, area.size.to_f64().to_physical(scale).to_i32_round())));
        return elements;
    }
    if !state.stage_moving() {
        let home = home_elements(renderer, state, area, scale);
        if !home.is_empty() {
            elements.extend(home.into_iter().map(ExtraElement::Cursor));
            return elements;
        }
    }
    // El fondo de la principal cubre esta pantalla sin deformarse.
    let factor = (area.size.w as f64 / primary.w.max(1) as f64).max(area.size.h as f64 / primary.h.max(1) as f64);
    let offset: Point<i32, Physical> = (
        ((area.size.w as f64 - primary.w as f64 * factor) / 2.0 * scale) as i32,
        ((area.size.h as f64 - primary.h as f64 * factor) / 2.0 * scale) as i32,
    )
        .into();
    for element in layer_surfaces(renderer, &state.output, &[Layer::Background], scale, (0, 0), |_| true) {
        elements.push(ExtraElement::Wallpaper(RelocateRenderElement::from_element(
            RescaleRenderElement::from_element(element, (0, 0).into(), factor),
            offset,
            Relocate::Relative,
        )));
    }
    elements
}

/// Todo lo que muestra una pantalla que amplía el escritorio: el cursor, sus capas con su
/// vidrio, las ventanas y el fondo.
fn extra_elements(state: &CairnState, renderer: &mut GlowRenderer, area: Rectangle<i32, Logical>, cursor: bool) -> Result<Vec<ExtraElement>, String> {
    let mut elements: Vec<ExtraElement> = Vec::new();
    if cursor && area.to_f64().contains(state.pointer_location) {
        let local = (state.pointer_location.x as i32 - area.loc.x, state.pointer_location.y as i32 - area.loc.y);
        elements.extend(cursor_elements(state, renderer, local).into_iter().map(ExtraElement::Cursor));
    }
    if state.stage_darkens(area) {
        elements.push(ExtraElement::Cursor(black(state, area.size.to_physical(1))));
        return Ok(elements);
    }
    if let Some(extra) = state.extras.iter().find(|e| !e.mirror && e.area == area) {
        let layers = layer_elements(renderer, state, &extra.output, &[Layer::Overlay, Layer::Top], 1.0, (0, 0));
        elements.extend(layers.into_iter().map(|e| ExtraElement::Cursor(CursorElement::from(e))));
        if state.stage_moving() {
            elements.extend(home_elements(renderer, state, area, 1.0).into_iter().map(ExtraElement::Cursor));
        }
        let shapes = glass_shapes(state, &extra.output);
        if !SOFTWARE.with(Cell::get) && !shapes.is_empty() {
            let half = extra_scene(state, renderer, area, 0.5);
            EXTRA_BLUR.with(|cell| -> Result<(), String> {
                let mut blurs = cell.borrow_mut();
                blurs.retain(|(name, _)| state.extras.iter().any(|e| e.output.name() == *name));
                let name = extra.output.name();
                let index = match blurs.iter().position(|(n, _)| *n == name) {
                    Some(index) => index,
                    None => {
                        blurs.push((name, Blur::new(renderer)?));
                        blurs.len() - 1
                    }
                };
                let blur = &mut blurs[index].1;
                blur.update(renderer, &half, area.size.to_physical(1))?;
                elements.extend(blur.elements(renderer, &shapes).into_iter().map(|e| ExtraElement::Cursor(CursorElement::Glass(e))));
                Ok(())
            })?;
        }
    }
    elements.extend(extra_scene(state, renderer, area, 1.0));
    Ok(elements)
}

/// Compone una pantalla además de la principal. Al ampliar el escritorio muestra
/// las ventanas de `area` sobre el fondo de la principal, escalado para cubrirla;
/// en espejo, la escena de la principal entera, escalada sin deformar.
#[cfg_attr(not(feature = "backend-drm"), allow(dead_code))]
pub fn draw_extra(
    state: &CairnState,
    renderer: &mut GlowRenderer,
    framebuffer: &mut smithay::backend::renderer::gles::GlesTarget<'_>,
    age: usize,
    damage: &mut OutputDamageTracker,
    area: Rectangle<i32, Logical>,
    mirror: bool,
    size: smithay::utils::Size<i32, Physical>,
) -> Result<(SyncPoint, bool), String> {
    if state.lock.active {
        let elements = lock_elements(renderer, state, size);
        return damage.render_output(renderer, framebuffer, age, &elements, [0.025,0.03,0.065,1.0])
            .map(|result| (result.sync, result.damage.is_some())).map_err(|e| format!("{e:?}"));
    }
    let mut elements: Vec<ExtraElement> = Vec::new();
    if mirror {
        let primary = state.output_size;
        let pointer = (state.pointer_location.x as i32, state.pointer_location.y as i32);
        let factor = (size.w as f64 / primary.w.max(1) as f64).min(size.h as f64 / primary.h.max(1) as f64);
        let shown = (primary.w as f64 * factor, primary.h as f64 * factor);
        let offset: Point<i32, Physical> =
            (((size.w as f64 - shown.0) / 2.0) as i32, ((size.h as f64 - shown.1) / 2.0) as i32).into();
        let mut cursors = cursor_elements(state, renderer, pointer);
        cursors.extend(state.meter_element(renderer, (0, 0).into()).map(CursorElement::Named));
        for element in scene_elements(renderer, state, cursors)? {
            elements.push(ExtraElement::Mirror(RelocateRenderElement::from_element(
                RescaleRenderElement::from_element(element, (0, 0).into(), factor),
                offset,
                Relocate::Relative,
            )));
        }
    } else {
        elements = extra_elements(state, renderer, area, true)?;
        // El medidor de juego va delante de todo.
        let meter = state.meter_element(renderer, area.loc).map(|e| ExtraElement::Cursor(CursorElement::Named(e)));
        elements.splice(0..0, meter);
    }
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
        .position(|shot| shot.at <= state.presented_frames);
    let Some(index) = due else {
        return;
    };
    let Shot { path, area, .. } = state.screenshot.borrow_mut().remove(index);
    let Some(mode) = state.output.current_mode() else {
        return;
    };
    // La pantalla pudo desconectarse desde que se pidió: entonces sale la principal.
    let area = area.filter(|a| state.extras.iter().any(|e| !e.mirror && e.area == *a));
    let size = area.map_or(mode.size, |a| a.size.to_physical(1));
    let (w, h) = (size.w.max(0) as usize, size.h.max(0) as usize);
    let region = Rectangle::from_size((w as i32, h as i32).into());
    let mut texture: GlesTexture =
        match renderer.create_buffer(Fourcc::Abgr8888, (w as i32, h as i32).into()) {
            Ok(texture) => texture,
            Err(error) => {
                eprintln!("cairn-compositor: no se pudo crear la textura de captura: {error}");
                return;
            }
        };
    let elements = match output_elements(state, renderer, area, false) {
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
    let mut tracker = match area {
        Some(_) => OutputDamageTracker::new(size, 1.0, Transform::Normal),
        None => OutputDamageTracker::from_output(&state.output),
    };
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
    // La lectura de GL va de abajo arriba; la salida anidada ya se compone
    // volteada (Flipped180), así que solo en ese caso hay que invertir las filas.
    let transform = if area.is_some() { Transform::Normal } else { state.output.current_transform() };
    let reverse = flipped == (transform == Transform::Flipped180);
    if path.extension().is_some_and(|e| e == "png") {
        // Capturas de Impr Pant: el PNG se codifica fuera del hilo gráfico.
        let mut rgba = Vec::with_capacity(w * h * 4);
        let rows: Box<dyn Iterator<Item = &[u8]>> = if reverse {
            Box::new(pixels.chunks_exact(w * 4).rev())
        } else {
            Box::new(pixels.chunks_exact(w * 4))
        };
        for row in rows {
            for px in row.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        std::thread::spawn(move || match save_png(&path, w as u32, h as u32, &rgba) {
            Ok(()) if cairn_shell::hotkeys::snip_path().is_some_and(|p| p == path) => {
                // Pantalla congelada para el recorte: la elige el escritorio.
                cairn_shell::hotkeys::send(cairn_shell::hotkeys::Hotkey::Snip);
            }
            Ok(()) => {
                eprintln!("{{\"screenshot\":{:?},\"size\":[{w},{h}]}}", path.display().to_string());
                // También al portapapeles, para pegarla directamente.
                if let Ok(png) = std::fs::read(&path) {
                    cairn_shell::clipboard::request_image(&png);
                }
                cairn_shell::hotkeys::send(cairn_shell::hotkeys::Hotkey::Screenshot);
            }
            Err(error) => {
                let _ = std::fs::remove_file(&path);
                eprintln!("cairn-compositor: captura {}: {error}", path.display());
            }
        });
        return;
    }
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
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

/// PNG RGBA de 8 bits; se escribe a un temporal y se renombra al final.
fn save_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let temporary = path.with_extension("png.parcial");
    let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        std::fs::rename(&temporary, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// Atiende las capturas pedidas por `ext-image-copy-capture-v1`: compone la
/// ventana (sin marco) o la pantalla en una textura propia y la copia al búfer
/// `wl_shm` del cliente. Como `capture_if_due`, va después de presentar.
/// Una sesión que ya tiene el último cuadro con cambios sigue esperando.
pub fn process_captures(state: &mut CairnState, renderer: &mut GlowRenderer) {
    use crate::wayland::capture::Target;
    use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_frame_v1::FailureReason;
    use smithay::reexports::wayland_server::Resource;
    use smithay::reexports::wayland_server::protocol::wl_output;
    use std::sync::atomic::Ordering;
    let serial = state.capture.scene;
    let pending = std::mem::take(&mut state.capture.pending);
    // La vista de ventanas las pide todas a la vez, justo cuando empieza a moverse: se
    // reparten entre varios cuadros. Siempre sale al menos una.
    let started = std::time::Instant::now();
    let mut done = 0;
    for request in pending {
        if done > 0 && matches!(request.target, Target::Window(_)) && started.elapsed() > CAPTURE_BUDGET {
            state.capture.pending.push(request);
            state.wake();
            continue;
        }
        if !request.frame.is_alive() { continue; }
        if state.lock.active { request.frame.failed(FailureReason::Unknown); continue; }
        if request.seen.load(Ordering::Relaxed) == serial {
            state.capture.pending.push(request);
            continue;
        }
        let (kind, copied) = match &request.target {
            Target::Window(window) => ("window", copy_window(state, renderer, window, request.cursor, &request.buffer)),
            Target::Output(area) => ("output", copy_output(state, renderer, *area, request.cursor, &request.buffer)),
        };
        match copied {
            Ok((w, h)) => {
                done += 1;
                let now = std::time::Duration::from(smithay::utils::Clock::<smithay::utils::Monotonic>::new().now());
                request.frame.transform(wl_output::Transform::Normal);
                request.frame.damage(0, 0, w, h);
                request.frame.presentation_time(
                    (now.as_secs() >> 32) as u32,
                    now.as_secs() as u32,
                    now.subsec_nanos(),
                );
                request.frame.ready();
                if request.seen.swap(serial, Ordering::Relaxed) == 0 {
                    eprintln!("{{\"capture\":\"{kind}\",\"w\":{w},\"h\":{h}}}");
                }
            }
            Err(constraints) => {
                request.frame.failed(if constraints {
                    FailureReason::BufferConstraints
                } else {
                    FailureReason::Unknown
                });
            }
        }
    }
}

/// Lo que pueden retrasar un cuadro las capturas de ventanas.
const CAPTURE_BUDGET: std::time::Duration = std::time::Duration::from_millis(4);

type ClientBuffer = smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;

/// Copia `window` a `buffer`. `Err(true)` si el búfer no cumple las
/// restricciones anunciadas (tamaño o formato).
fn copy_window(
    state: &CairnState,
    renderer: &mut GlowRenderer,
    window: &smithay::desktop::Window,
    cursor: bool,
    buffer: &ClientBuffer,
) -> Result<(i32, i32), bool> {
    let geometry = window.geometry();
    let origin: Point<i32, Physical> = (-geometry.loc.x, -geometry.loc.y).into();
    let mut elements: Vec<CursorElement> = Vec::new();
    if cursor && let Some(content) = state.content_rect(window) {
        let pointer = state.pointer_location.to_i32_round::<i32>();
        // Solo si está sobre esta ventana y nada la tapa ahí.
        let over = state
            .space
            .element_under(state.pointer_location)
            .is_some_and(|(top, _)| top == window);
        if over && content.contains(pointer) {
            elements = cursor_elements(state, renderer, (pointer.x - content.loc.x, pointer.y - content.loc.y));
        }
    }
    elements.extend(
        AsRenderElements::<GlowRenderer>::render_elements::<WaylandSurfaceRenderElement<GlowRenderer>>(
            window,
            renderer,
            origin,
            1.0.into(),
            1.0,
        )
        .into_iter()
        .map(CursorElement::from),
    );
    copy_elements(renderer, &elements, (geometry.size.w, geometry.size.h), [0.0; 4], buffer)
}

/// Copia una pantalla entera a `buffer`: la que muestra `area` o, sin ella, la principal.
fn copy_output(
    state: &CairnState,
    renderer: &mut GlowRenderer,
    area: Option<Rectangle<i32, Logical>>,
    cursor: bool,
    buffer: &ClientBuffer,
) -> Result<(i32, i32), bool> {
    let size = match area {
        Some(area) => area.size.to_physical(1),
        None => state.output.current_mode().ok_or(false)?.size,
    };
    let elements = output_elements(state, renderer, area, cursor).map_err(|_| false)?;
    copy_elements(renderer, &elements, (size.w, size.h), BACKGROUND_RGBA, buffer)
}

/// Lo que se ve en la pantalla que muestra `area` o, sin ella, en la principal.
fn output_elements(state: &CairnState, renderer: &mut GlowRenderer, area: Option<Rectangle<i32, Logical>>, cursor: bool) -> Result<Vec<ExtraElement>, String> {
    if let Some(area) = area {
        return extra_elements(state, renderer, area, cursor);
    }
    let front = if cursor {
        let location = (state.pointer_location.x as i32, state.pointer_location.y as i32);
        cursor_elements(state, renderer, location)
    } else {
        Vec::new()
    };
    Ok(scene_elements(renderer, state, front)?.into_iter().map(ExtraElement::Cursor).collect())
}

/// Compone `elements` en una textura y la copia al búfer `wl_shm` del cliente.
fn copy_elements<E: smithay::backend::renderer::element::RenderElement<GlowRenderer>>(
    renderer: &mut GlowRenderer,
    elements: &[E],
    (w, h): (i32, i32),
    background: [f32; 4],
    buffer: &ClientBuffer,
) -> Result<(i32, i32), bool> {
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::gles::GlesTexture;
    use smithay::backend::renderer::{Bind, ExportMem, Offscreen, TextureMapping};
    use smithay::reexports::wayland_server::protocol::wl_shm::Format;
    use smithay::utils::Transform;
    if w <= 0 || h <= 0 {
        return Err(true);
    }
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, (w, h).into())
        .map_err(|_| false)?;
    let mut target = renderer.bind(&mut texture).map_err(|_| false)?;
    let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
    tracker
        .render_output(renderer, &mut target, 0, elements, background)
        .map_err(|_| false)?;
    let region = Rectangle::from_size((w, h).into());
    let mapping = renderer
        .copy_framebuffer(&target, region, Fourcc::Abgr8888)
        .map_err(|_| false)?;
    let flipped = mapping.flipped();
    let pixels = renderer.map_texture(&mapping).map_err(|_| false)?;
    // Como en `capture_if_due` con transformación normal: la lectura de GL
    // viene invertida salvo que el mapeo diga lo contrario.
    let reverse = !flipped;
    let row_bytes = w as usize * 4;
    smithay::wayland::shm::with_buffer_contents_mut(buffer, |ptr, len, data| {
        let format_ok = matches!(data.format, Format::Argb8888 | Format::Xrgb8888);
        if !format_ok || data.width != w || data.height != h || data.stride < w * 4 {
            return Err(true);
        }
        let (offset, stride) = (data.offset as usize, data.stride as usize);
        if offset + stride * (h as usize - 1) + row_bytes > len {
            return Err(true);
        }
        for y in 0..h as usize {
            let source_row = if reverse { h as usize - 1 - y } else { y };
            let source = &pixels[source_row * row_bytes..(source_row + 1) * row_bytes];
            // SAFETY: el rango se comprobó contra `len`, el tamaño del pool.
            let dest =
                unsafe { std::slice::from_raw_parts_mut(ptr.add(offset + y * stride), row_bytes) };
            // RGBA (memoria de GL) → BGRA (ARGB8888 en little-endian).
            for (d, s) in dest
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(source.as_chunks::<4>().0)
            {
                *d = [s[2], s[1], s[0], s[3]];
            }
        }
        Ok((w, h))
    })
    .map_err(|_| true)?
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
