//! Decoraciones de ventana: la app que dibuja su propia cabecera con botones
//! (Obsidian, Brave) la conserva, con el borde y la sombra de Cairn; las demás
//! llevan el marco Cairn (cabecera con semáforo y título, vidrio y sombra) dibujado en
//! CPU con `cairn_shell::decoration` y subido como `MemoryRenderBuffer`.
//!
//! La posición de cada ventana en el `Space` es la de su contenido; la
//! cabecera queda `TITLEBAR_H` píxeles por encima.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use cairn_shell::decoration::{self, Fill, FrameStyle, Hit, MARGIN, TITLEBAR_H};
use cairn_shell::desktop_render::{NoText, TextPainter};
use cairn_theme::colors::{Accent, DEFAULT_TRANSPARENCY_PCT, ThemeMode, theme_vars};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::glow::GlowRenderer;
use smithay::delegate_xdg_decoration;
use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::utils::{Logical, Point, Rectangle, Serial, Size, Transform};
use smithay::wayland::shell::xdg::ToplevelSurface;
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;

use super::CairnState;
use crate::backend::frame::{self, FrameElement};
use super::animation::{AnimationKind, frame_of};

/// Intervalo máximo entre clics para el doble clic en la cabecera.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Marco ya dibujado: aspecto, tamaño del contenido, fecha de las
/// preferencias (cambia el tema) y buffer.
type FrameCache = Option<(
    FrameStyle,
    Size<i32, Logical>,
    Option<std::time::SystemTime>,
    MemoryRenderBuffer,
)>;

/// Datos de decoración guardados en cada `Window`.
#[derive(Default)]
struct WindowDecoration {
    cache: RefCell<FrameCache>,
    header: RefCell<FrameCache>,
    faded: RefCell<FrameCache>,
    /// Geometría previa a maximizar, para restaurarla.
    restore: RefCell<Option<Rectangle<i32, Logical>>>,
    /// Geometría previa a pantalla completa, para restaurarla.
    full_restore: RefCell<Option<Rectangle<i32, Logical>>>,
    /// La app pidió dibujar su cabecera (`client_side`).
    own_header: std::cell::Cell<bool>,
}

/// La app dibuja su propia cabecera: el escritorio no le pone otra.
pub(super) fn own_header(window: &Window) -> bool {
    data(window).own_header.get()
}

/// Sitio al que vuelve una ventana maximizada.
pub(super) fn before_maximize(window: &Window) -> Option<Rectangle<i32, Logical>> {
    *data(window).restore.borrow()
}

pub(super) fn set_before_maximize(window: &Window, rect: Rectangle<i32, Logical>) {
    data(window).restore.replace(Some(rect));
}

fn data(window: &Window) -> &WindowDecoration {
    window
        .user_data()
        .insert_if_missing(WindowDecoration::default);
    window
        .user_data()
        .get::<WindowDecoration>()
        .expect("decoración insertada")
}

/// Relleno del marco según de quién es la ventana y si es emergente: con
/// ventana madre o de tamaño fijo.
fn frame_fill(toplevel: &ToplevelSurface) -> Fill {
    use smithay::wayland::compositor::with_states;
    use smithay::wayland::shell::xdg::{SurfaceCachedState, XdgToplevelSurfaceData};
    let (ours, fixed) = with_states(toplevel.wl_surface(), |states| {
        let ours = states.data_map.get::<XdgToplevelSurfaceData>().is_some_and(|data| {
            data.lock().unwrap().app_id.as_deref().is_some_and(|id| id.starts_with("org.cairnos."))
        });
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let limits = cached.current();
        (ours, limits.min_size.w > 0 && limits.min_size.h > 0 && limits.min_size == limits.max_size)
    });
    if ours {
        Fill::Glass
    } else if fixed || toplevel.parent().is_some() {
        Fill::Solid
    } else {
        Fill::SolidBody
    }
}

/// Arrastre de una ventana por su cabecera.
pub struct Drag {
    pub window: Window,
    /// Puntero menos origen del contenido al empezar.
    pub offset: Point<f64, Logical>,
    /// Posición del puntero al pulsar: una ventana maximizada solo se
    /// desmaximiza cuando el arrastre supera unos píxeles (no en un clic).
    pub start: Point<f64, Logical>,
}

/// Estado de interacción con las decoraciones.
#[derive(Default)]
pub struct DecorationState {
    pub drag: Option<Drag>,
    pub hover_lights: Option<Window>,
    last_click: Option<(Window, Instant)>,
}

thread_local! {
    static TEXT: RefCell<Option<Box<dyn TextPainter>>> = const { RefCell::new(None) };
}

pub fn with_text<T>(f: impl FnOnce(&mut dyn TextPainter) -> T) -> T {
    TEXT.with(|cell| {
        let mut slot = cell.borrow_mut();
        let painter = slot.get_or_insert_with(|| match cairn_shell::text::FontText::new() {
            Ok(fonts) => Box::new(fonts) as Box<dyn TextPainter>,
            Err(error) => {
                eprintln!("cairn-compositor: títulos sin fuentes: {error}");
                Box::new(NoText)
            }
        });
        f(painter.as_mut())
    })
}

impl CairnState {
    /// Las pestañas comparten estado y geometría de restauración, además del tamaño.
    pub fn copy_tab_layout(&self, from: &Window, to: &Window) {
        let Some(source) = from.toplevel() else { return };
        let Some(target) = to.toplevel() else { return };
        let states = source.with_pending_state(|s| (
            s.states.contains(xdg_toplevel::State::Maximized),
            s.states.contains(xdg_toplevel::State::Fullscreen),
        ));
        target.with_pending_state(|s| {
            for (flag, enabled) in [(xdg_toplevel::State::Maximized, states.0), (xdg_toplevel::State::Fullscreen, states.1)] {
                if enabled { s.states.set(flag); } else { s.states.unset(flag); }
            }
        });
        data(to).restore.replace(*data(from).restore.borrow());
        data(to).full_restore.replace(*data(from).full_restore.borrow());
    }

    pub fn adjust_tab_restore(&self, window: &Window, extra: i32) {
        for saved in [&data(window).restore, &data(window).full_restore] {
            if let Some(rect) = saved.borrow_mut().as_mut() {
                rect.loc.y += extra;
                rect.size.h = (rect.size.h - extra).max(1);
            }
        }
    }

    /// Rectángulo del contenido de la ventana en coordenadas de la salida.
    pub fn content_rect(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        self.space.element_geometry(window)
    }

    /// Ventana bajo `point` (de arriba abajo) y, si cae en la cabecera, la zona.
    pub fn window_under(&self, point: Point<f64, Logical>) -> Option<(Window, Option<Hit>)> {
        for window in self.space.elements().rev() {
            let Some(content) = self.content_rect(window) else {
                continue;
            };
            let local = point - content.loc.to_f64();
            let header_y = local.y + self.decoration_height(window) as f64;
            if local.y < 0.0
                && let Some(hit) =
                    if self.terminal_tabbar(window) {
                        decoration::hit_test_terminal(local.x as f32, header_y as f32, content.size.w as f32, self.tab_count(window))
                    } else {
                        decoration::hit_test_tabs(local.x as f32, header_y as f32, content.size.w as f32, self.tab_count(window))
                    }
            {
                return Some((window.clone(), Some(hit)));
            }
            if self
                .space
                .element_under(point)
                .is_some_and(|(w, _)| w == window)
            {
                return Some((window.clone(), None));
            }
        }
        None
    }

    fn frame_style(&self, window: &Window) -> FrameStyle {
        let toplevel = window.toplevel();
        let title = super::tabs::title(window);
        let focused = self
            .seat
            .get_keyboard()
            .and_then(|k| k.current_focus())
            .zip(toplevel)
            .is_some_and(|(focus, t)| &focus == t.wl_surface());
        let maximized = toplevel.is_some_and(|t| {
            t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized))
        });
        FrameStyle {
            title,
            active: focused,
            lights_hover: self.decorations.hover_lights.as_ref() == Some(window),
            terminal_tabs: self.terminal_tabbar(window),
            bare: own_header(window),
            maximized,
            fill: toplevel.map_or(Fill::Glass, frame_fill),
            tabs: self.tab_titles(window),
            tab: self.tab_index(window),
        }
    }

    /// Elemento de decoración de `window` a escala `scale` (1 en pantalla, 0.5
    /// en la escena del vidrio). Se redibuja solo si cambia su aspecto o tamaño.
    pub fn decoration_element(
        &self,
        renderer: &mut GlowRenderer,
        window: &Window,
        scale: f64,
    ) -> Option<Vec<FrameElement>> {
        let content = self.content_rect(window)?;
        self.decoration_element_at(renderer, window, content, scale, 1.0)
    }

    /// Marco de `window` alrededor de `content` (también fuera del espacio,
    /// para las animaciones de minimizar) con opacidad `alpha`.
    pub fn decoration_element_at(
        &self,
        renderer: &mut GlowRenderer,
        window: &Window,
        content: Rectangle<i32, Logical>,
        scale: f64,
        alpha: f32,
    ) -> Option<Vec<FrameElement>> {
        if is_fullscreen(window) || self.frameless(window) {
            return None;
        }
        if content.size.w <= 0 || content.size.h <= 0 {
            return None;
        }
        let style = self.frame_style(window);
        let data = data(window);
        // Durante un fundido la opacidad se aplica una vez al marco completo.
        // Aplicarla a dos capas superpuestas cambiaría la mezcla de los botones.
        if alpha < 1.0 {
            let (stamp, prefs) = cairn_shell::preferences::cached();
            let mut cache = data.faded.borrow_mut();
            if !cache.as_ref().is_some_and(|(s, size, t, _)| *s == style && *size == content.size && *t == stamp) {
                let canvas = with_text(|text| {
                    let theme = prefs.as_ref().map(cairn_shell::preferences::theme).unwrap_or_else(|| {
                        theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true)
                    });
                    decoration::draw_frame(content.size.w, content.size.h, &style, &theme, text)
                });
                let mut bytes = vec![0u8; canvas.width * canvas.height * 4];
                canvas.write_argb8888(&mut bytes);
                let buffer = MemoryRenderBuffer::from_slice(
                    &bytes, Fourcc::Argb8888, (canvas.width as i32, canvas.height as i32),
                    1, Transform::Normal, None,
                );
                *cache = Some((style, content.size, stamp, buffer));
            }
            let (_, _, _, buffer) = cache.as_ref()?;
            let origin = Point::<f64, Logical>::from((
                (content.loc.x - MARGIN.left) as f64,
                (content.loc.y - self.decoration_height(window) - MARGIN.top) as f64,
            ));
            return MemoryRenderBufferRenderElement::from_buffer(
                renderer, origin.to_physical(scale), buffer, Some(alpha), None, None, Kind::Unspecified,
            ).ok().map(|element| vec![FrameElement::plain(element)]);
        }
        data.faded.borrow_mut().take();
        let template = decoration::frame_template_size(content.size.w, content.size.h);
        let program = if template != (content.size.w, content.size.h) { frame::program(renderer) } else { None };
        let base_size = if program.is_some() { template.into() } else { content.size };
        let mut cache = data.cache.borrow_mut();
        let (stamp, prefs) = cairn_shell::preferences::cached();
        let base_style = FrameStyle {
            title: String::new(), active: false, lights_hover: false, terminal_tabs: style.terminal_tabs, bare: style.bare,
            maximized: style.maximized, fill: style.fill, tabs: Vec::new(), tab: 0,
        };
        let fresh = cache
            .as_ref()
            .is_some_and(|(s, size, t, _)| *s == base_style && *size == base_size && *t == stamp);
        if !fresh {
            let canvas = with_text(|text| {
                let theme = prefs
                    .as_ref()
                    .map(cairn_shell::preferences::theme)
                    .unwrap_or_else(|| {
                        theme_vars(
                            ThemeMode::Dark,
                            Accent::Indigo,
                            DEFAULT_TRANSPARENCY_PCT,
                            true,
                        )
                    });
                decoration::draw_frame_base(base_size.w, base_size.h, &base_style, &theme, text)
            });
            let mut bytes = vec![0u8; canvas.width * canvas.height * 4];
            canvas.write_argb8888(&mut bytes);
            let buffer = MemoryRenderBuffer::from_slice(
                &bytes,
                Fourcc::Argb8888,
                (canvas.width as i32, canvas.height as i32),
                1,
                Transform::Normal,
                None,
            );
            *cache = Some((base_style, base_size, stamp, buffer));
        }
        let (_, _, _, buffer) = cache.as_ref()?;
        let origin = Point::<f64, Logical>::from((
            (content.loc.x - MARGIN.left) as f64,
            (content.loc.y - self.decoration_height(window) - MARGIN.top) as f64,
        ));
        let source: Size<i32, Logical> = decoration::canvas_size(base_size.w, base_size.h + self.decoration_height(window) - TITLEBAR_H).into();
        let target: Size<i32, Logical> = decoration::canvas_size(content.size.w, content.size.h + self.decoration_height(window) - TITLEBAR_H).into();
        let base = MemoryRenderBufferRenderElement::from_buffer(
            renderer, origin.to_physical(scale), buffer, None,
            Some(Rectangle::from_size(source.to_f64())), Some(target), Kind::Unspecified,
        ).ok()?;
        let base = if let Some(program) = program {
            FrameElement::sliced(base, program, source, target)
        } else {
            FrameElement::plain(base)
        };
        if style.bare {
            return Some(vec![base]);
        }
        let mut header = data.header.borrow_mut();
        let header_size = Size::from((content.size.w, self.decoration_height(window)));
        if !header.as_ref().is_some_and(|(s, size, t, _)| *s == style && *size == header_size && *t == stamp) {
            let canvas = with_text(|text| {
                let theme = prefs.as_ref().map(cairn_shell::preferences::theme).unwrap_or_else(|| {
                    theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true)
                });
                decoration::draw_header(content.size.w, &style, &theme, text)
            });
            let mut bytes = vec![0u8; canvas.width * canvas.height * 4];
            canvas.write_argb8888(&mut bytes);
            let buffer = MemoryRenderBuffer::from_slice(&bytes, Fourcc::Argb8888, (header_size.w, header_size.h), 1, Transform::Normal, None);
            *header = Some((style, header_size, stamp, buffer));
        }
        let (_, _, _, buffer) = header.as_ref()?;
        let origin = Point::<f64, Logical>::from((content.loc.x as f64, (content.loc.y - self.decoration_height(window)) as f64));
        let header = MemoryRenderBufferRenderElement::from_buffer(
            renderer, origin.to_physical(scale), buffer,
            (alpha < 1.0).then_some(alpha), None, None, Kind::Unspecified,
        ).ok()?;
        // Orden del renderer: de delante hacia atrás.
        Some(vec![FrameElement::plain(header), base])
    }

    /// Pulsación en la cabecera de `window`.
    pub fn decoration_press(&mut self, window: Window, hit: Hit, serial: Serial) {
        self.focus_window(&window, serial);
        match hit {
            Hit::Button(decoration::Button::Close) => {
                self.request_close(&window);
            }
            Hit::Button(decoration::Button::Maximize) => self.toggle_maximize(&window),
            Hit::Button(decoration::Button::Minimize) => self.minimize_window(&window),
            Hit::Tab(i) => self.show_tab(&window, i),
            Hit::TabClose(i) => self.close_tab(&window, i),
            Hit::Title => {
                let now = Instant::now();
                let double =
                    self.decorations.last_click.take().is_some_and(|(w, at)| {
                        w == window && now.duration_since(at) < DOUBLE_CLICK
                    });
                if double {
                    self.toggle_maximize(&window);
                } else {
                    self.decorations.last_click = Some((window.clone(), now));
                    self.start_drag(window);
                }
            }
        }
    }

    pub fn start_drag(&mut self, window: Window) {
        if super::stage::bare(&window) {
            return;
        }
        if let Some(content) = self.content_rect(&window) {
            let offset = self.pointer_location - content.loc.to_f64();
            let start = self.pointer_location;
            self.decorations.drag = Some(Drag { window, offset, start });
        }
    }

    /// Mueve la ventana arrastrada; devuelve `true` si hay arrastre en curso.
    pub fn update_drag(&mut self) -> bool {
        let Some(drag) = &self.decorations.drag else {
            return false;
        };
        let moved = self.pointer_location - drag.start;
        let window = drag.window.clone();
        let maximized = window.toplevel().is_some_and(|t| {
            t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized))
        });
        if maximized && moved.x.hypot(moved.y) > 6.0 {
            self.unmaximize_for_drag(&window);
        }
        let Some(drag) = &self.decorations.drag else {
            return false;
        };
        // En la principal la barra y el dock limitan; las demás no los tienen.
        let screen = self.area_at(self.pointer_location);
        let area = if screen == self.primary_area() { self.work_area() } else { screen };
        let target = self.pointer_location - drag.offset;
        let min_y = area.loc.y + self.decoration_height(&window);
        let max_y = (area.loc.y + area.size.h - 40).max(min_y);
        let loc: Point<i32, Logical> = (
            target.x.round() as i32,
            (target.y.round() as i32).clamp(min_y, max_y),
        )
            .into();
        let window = drag.window.clone();
        self.space.map_element(window, loc, false);
        true
    }

    /// Termina el arrastre y registra la posición final del contenido.
    pub fn end_drag(&mut self) {
        if let Some(drag) = self.decorations.drag.take() {
            let moved = self.pointer_location - drag.start;
            // Soltar arriba del todo maximiza en esa pantalla.
            let area = self.area_at(self.pointer_location);
            let at_top = self.pointer_location.y <= area.loc.y as f64 + 8.0;
            if at_top && moved.x.hypot(moved.y) > 6.0 {
                if let Some(top) = drag.window.toplevel() { self.maximize(&top.clone()); }
            } else if let Some(rect) = self.content_rect(&drag.window) {
                log_geometry("move", rect);
            }
        }
    }

    /// Actualiza el realce del semáforo según el puntero.
    pub fn update_decoration_hover(&mut self) {
        let hover = match self.window_under(self.pointer_location) {
            Some((window, Some(_))) => self.content_rect(&window).and_then(|content| {
                let local = self.pointer_location - content.loc.to_f64();
                decoration::over_lights(local.x as f32, (local.y + self.decoration_height(&window) as f64) as f32)
                    .then_some(window)
            }),
            _ => None,
        };
        self.decorations.hover_lights = hover;
    }

    /// Área para el contenido maximizado: la pantalla de la ventana menos la
    /// cabecera. El escritorio oculta el dock y las islas mientras la ventana
    /// activa está maximizada y los muestra al acercar el puntero al borde.
    fn maximized_rect(&self, window: Option<&Window>) -> Rectangle<i32, Logical> {
        let area = window.map_or_else(|| self.primary_area(), |w| self.area_of(w));
        self.maximized_in(area, window.map_or(TITLEBAR_H, |w| self.decoration_height(w)))
    }

    pub fn toggle_maximize(&mut self, window: &Window) {
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        let maximized =
            toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized));
        if maximized {
            self.unmaximize(&toplevel);
        } else {
            self.maximize(&toplevel);
        }
    }

    pub fn find_window(&self, surface: &ToplevelSurface) -> Option<Window> {
        self.space
            .elements()
            .chain(self.toplevels.minimized.iter().map(|(w, _)| w))
            .find(|w| w.toplevel().is_some_and(|t| t == surface))
            .cloned()
    }

    pub fn maximize(&mut self, surface: &ToplevelSurface) {
        if self.stage_keeps(self.find_window(surface).as_ref(), None) {
            return;
        }
        let rect = self.maximized_rect(self.find_window(surface).as_ref());
        if let Some(window) = self.find_window(surface) {
            if let Some(content) = self.content_rect(&window) {
                data(&window).restore.replace(Some(content));
                self.start_animation(
                    &window,
                    AnimationKind::Resize,
                    frame_of(content, self.decoration_height(&window)),
                    frame_of(rect, self.decoration_height(&window)),
                    content,
                );
            }
            self.place_window(window, rect.loc);
        }
        surface.with_pending_state(|state| {
            state.states.set(xdg_toplevel::State::Maximized);
            state.size = Some(rect.size);
        });
        surface.send_configure();
        log_geometry("maximize", rect);
    }

    /// Arrastrar una ventana maximizada la devuelve a su tamaño anterior bajo
    /// el puntero, en la misma proporción horizontal de la cabecera. Queda sin
    /// el estado maximizado, así que un doble clic vuelve a maximizarla.
    fn unmaximize_for_drag(&mut self, window: &Window) {
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        let (Some(content), Some(drag)) = (self.content_rect(window), self.decorations.drag.as_mut()) else {
            return;
        };
        let restore = data(window).restore.take().unwrap_or_else(|| {
            Rectangle::new(content.loc, (content.size.w * 2 / 3, content.size.h * 2 / 3).into())
        });
        let k = (drag.offset.x / content.size.w.max(1) as f64).clamp(0.0, 1.0);
        drag.offset.x = k * restore.size.w as f64;
        toplevel.with_pending_state(|state| {
            state.states.unset(xdg_toplevel::State::Maximized);
            state.size = Some(restore.size);
        });
        toplevel.send_configure();
        log_geometry("drag-restore", Rectangle::new(content.loc, restore.size));
    }

    pub fn unmaximize(&mut self, surface: &ToplevelSurface) {
        if self.stage_keeps(self.find_window(surface).as_ref(), None) {
            return;
        }
        let restore = self
            .find_window(surface)
            .and_then(|w| data(&w).restore.take().map(|r| (w, r)));
        surface.with_pending_state(|state| {
            state.states.unset(xdg_toplevel::State::Maximized);
            state.size = restore.as_ref().map(|(_, r)| r.size);
        });
        if let Some((window, rect)) = restore {
            if let Some(content) = self.content_rect(&window) {
                self.start_animation(
                    &window,
                    AnimationKind::Resize,
                    frame_of(content, self.decoration_height(&window)),
                    frame_of(rect, self.decoration_height(&window)),
                    content,
                );
            }
            self.place_window(window, rect.loc);
            log_geometry("restore", rect);
        }
        surface.send_configure();
    }

    /// Pantalla completa sin marco: el contenido ocupa toda la salida. La
    /// decoración se omite mientras la ventana tenga ese estado.
    pub fn fullscreen(&mut self, surface: &ToplevelSurface, on: Option<Rectangle<i32, Logical>>) {
        let window = self.find_window(surface);
        if self.stage_keeps(window.as_ref(), Some(true)) {
            return;
        }
        // En la pantalla que pide la app o, si no dice, en la que está la ventana.
        let area = on.unwrap_or_else(|| window.as_ref().map_or_else(|| self.primary_area(), |w| self.area_of(w)));
        if let Some(window) = window {
            if let Some(content) = self.content_rect(&window) {
                data(&window).full_restore.replace(Some(content));
            }
            self.place_window(window, area.loc);
        }
        surface.with_pending_state(|state| {
            state.states.set(xdg_toplevel::State::Fullscreen);
            state.size = Some(area.size);
        });
        surface.send_configure();
        log_geometry("fullscreen", area);
    }

    /// La salida cambió de modo (otra pantalla, otra resolución o la ventana
    /// del banco de pruebas redimensionada): las capas se recolocan y las
    /// ventanas a pantalla completa o maximizadas reciben el nuevo tamaño.
    pub fn output_resized(&mut self) {
        smithay::desktop::layer_map_for_output(&self.output).arrange();
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            let Some(top) = window.toplevel().cloned() else { continue };
            let area = self.area_of(&window);
            let maximized = self.maximized_in(area, self.decoration_height(&window));
            let rect = top.with_pending_state(|s| {
                if s.states.contains(xdg_toplevel::State::Fullscreen) {
                    Some(area)
                } else if s.states.contains(xdg_toplevel::State::Maximized) {
                    Some(maximized)
                } else {
                    None
                }
            });
            let Some(rect) = rect else { continue };
            self.space.map_element(window, rect.loc, false);
            top.with_pending_state(|s| s.size = Some(rect.size));
            top.send_configure();
            log_geometry("output-resized", rect);
        }
        self.wake();
    }

    pub fn unfullscreen(&mut self, surface: &ToplevelSurface) {
        if self.stage_keeps(self.find_window(surface).as_ref(), Some(false)) {
            return;
        }
        let restore = self
            .find_window(surface)
            .and_then(|w| data(&w).full_restore.take().map(|r| (w, r)));
        surface.with_pending_state(|state| {
            state.states.unset(xdg_toplevel::State::Fullscreen);
            state.size = restore.as_ref().map(|(_, r)| r.size);
        });
        if let Some((window, rect)) = restore {
            self.place_window(window, rect.loc);
            log_geometry("restore", rect);
        }
        surface.send_configure();
    }
}

/// `true` si la ventana pidió pantalla completa y aún no la abandonó.
pub fn is_fullscreen(window: &Window) -> bool {
    window.toplevel().is_some_and(|t| {
        t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Fullscreen))
    })
}

/// Registro JSON de acciones de ventana (lo comprueba el banco de pruebas).
fn log_geometry(action: &str, rect: Rectangle<i32, Logical>) {
    eprintln!(
        "{{\"window\":\"{action}\",\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
        rect.loc.x, rect.loc.y, rect.size.w, rect.size.h
    );
}

impl CairnState {
    /// Quita o pone la cabecera de Cairn. El marco no se mueve: el contenido sube a su
    /// sitio y, maximizado, crece lo que ella ocupaba.
    fn set_own_header(&mut self, toplevel: &ToplevelSurface, own: bool) {
        let Some(window) = self.find_window(toplevel) else { return };
        if data(&window).own_header.replace(own) == own {
            return;
        }
        let shift = if own { -TITLEBAR_H } else { TITLEBAR_H };
        self.adjust_tab_restore(&window, shift);
        if is_fullscreen(&window) {
            return;
        }
        let maximized = toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized));
        if maximized {
            let rect = self.maximized_rect(Some(&window));
            toplevel.with_pending_state(|s| s.size = Some(rect.size));
        }
        if let Some(mut location) = self.space.element_location(&window) {
            location.y += shift;
            self.space.map_element(window, location, false);
        }
    }
}

impl XdgDecorationHandler for CairnState {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| state.decoration_mode = Some(Mode::ServerSide));
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: Mode) {
        // Con dos cabeceras habría dos juegos de botones: manda la de la app.
        let mode = if mode == Mode::ClientSide { Mode::ClientSide } else { Mode::ServerSide };
        self.set_own_header(&toplevel, mode == Mode::ClientSide);
        toplevel.with_pending_state(|state| state.decoration_mode = Some(mode));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.request_mode(toplevel, Mode::ServerSide);
    }
}

delegate_xdg_decoration!(CairnState);

/// `org_kde_kwin_server_decoration`: el protocolo de decoración que entiende
/// GTK3. Por omisión y ante cualquier petición, el marco lo pone el servidor.
impl smithay::wayland::shell::kde::decoration::KdeDecorationHandler for CairnState {
    fn kde_decoration_state(
        &self,
    ) -> &smithay::wayland::shell::kde::decoration::KdeDecorationState {
        &self.kde_decoration_state
    }

    fn request_mode(
        &mut self,
        _surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
        decoration: &KdeDecoration,
        _mode: smithay::reexports::wayland_server::WEnum<KdeMode>,
    ) {
        decoration.mode(KdeMode::Server);
    }
}

use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::{
    Mode as KdeMode, OrgKdeKwinServerDecoration as KdeDecoration,
};

smithay::delegate_kde_decoration!(CairnState);
