//! Redimensionar ventanas desde el borde del marco: una franja invisible de
//! `BAND` píxeles alrededor de la ventana, con las esquinas más anchas. El
//! cursor muestra la dirección (`ew-resize`, `nwse-resize`…). También atiende
//! `xdg_toplevel.resize` cuando lo pide la aplicación.

use smithay::desktop::Window;
use smithay::input::pointer::CursorIcon;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::utils::{Logical, Point, Rectangle};

use super::CairnState;

/// Franja exterior sensible al redimensionado.
const BAND: f64 = 8.0;
/// Extensión de las esquinas a lo largo de cada borde.
const CORNER: f64 = 20.0;
/// Contenido mínimo al redimensionar.
const MIN_SIZE: (i32, i32) = (320, 160);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Edges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Edges {
    pub fn cursor(self) -> CursorIcon {
        match (self.left, self.right, self.top, self.bottom) {
            (true, _, true, _) | (_, true, _, true) => CursorIcon::NwseResize,
            (true, _, _, true) | (_, true, true, _) => CursorIcon::NeswResize,
            (true, _, _, _) | (_, true, _, _) => CursorIcon::EwResize,
            _ => CursorIcon::NsResize,
        }
    }

    fn from_xdg(edge: xdg_toplevel::ResizeEdge) -> Self {
        use xdg_toplevel::ResizeEdge as E;
        Self {
            left: matches!(edge, E::Left | E::TopLeft | E::BottomLeft),
            right: matches!(edge, E::Right | E::TopRight | E::BottomRight),
            top: matches!(edge, E::Top | E::TopLeft | E::TopRight),
            bottom: matches!(edge, E::Bottom | E::BottomLeft | E::BottomRight),
        }
    }
}

/// Bordes que toca `point` respecto al marco `frame` (contenido más cabecera),
/// o `None` si está dentro del marco o lejos de él.
pub fn edges_at(frame: Rectangle<f64, Logical>, point: Point<f64, Logical>) -> Option<Edges> {
    let (x, y) = (point.x, point.y);
    let (l, t) = (frame.loc.x, frame.loc.y);
    let (r, b) = (l + frame.size.w, t + frame.size.h);
    let outer = x >= l - BAND && x < r + BAND && y >= t - BAND && y < b + BAND;
    let inside = x >= l && x < r && y >= t && y < b;
    if !outer || inside {
        return None;
    }
    let mut edges = Edges {
        left: x < l,
        right: x >= r,
        top: y < t,
        bottom: y >= b,
    };
    if edges.top || edges.bottom {
        edges.left |= x < l + CORNER;
        edges.right |= x >= r - CORNER;
    }
    if edges.left || edges.right {
        edges.top |= y < t + CORNER;
        edges.bottom |= y >= b - CORNER;
    }
    Some(edges)
}

pub struct Resize {
    pub window: Window,
    pub edges: Edges,
    start_pointer: Point<f64, Logical>,
    start: Rectangle<i32, Logical>,
}

impl CairnState {
    fn frame_rect(&self, window: &Window) -> Option<Rectangle<f64, Logical>> {
        let content = self.content_rect(window)?;
        Some(Rectangle::new(
            (content.loc.x as f64, (content.loc.y - self.decoration_height(window)) as f64).into(),
            (content.size.w as f64, (content.size.h + self.decoration_height(window)) as f64).into(),
        ))
    }

    fn maximized(window: &Window) -> bool {
        window.toplevel().is_some_and(|t| {
            t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized))
        })
    }

    /// Ventana y bordes bajo `point`. Una ventana encima tapa a las de debajo.
    pub fn resize_edge_at(&self, point: Point<f64, Logical>) -> Option<(Window, Edges)> {
        for window in self.space.elements().rev() {
            let Some(frame) = self.frame_rect(window) else {
                continue;
            };
            if frame.contains(point) {
                return None;
            }
            if Self::maximized(window) || super::stage::staged(window) {
                continue;
            }
            if let Some(edges) = edges_at(frame, point) {
                return Some((window.clone(), edges));
            }
        }
        None
    }

    pub fn start_resize(&mut self, window: Window, edges: Edges) {
        if edges == Edges::default() || Self::maximized(&window) || super::stage::staged(&window) {
            return;
        }
        let Some(start) = self.content_rect(&window) else {
            return;
        };
        if let Some(toplevel) = window.toplevel() {
            toplevel.with_pending_state(|s| {
                s.states.set(xdg_toplevel::State::Resizing);
            });
        }
        self.cursor_status = smithay::input::pointer::CursorImageStatus::Named(edges.cursor());
        eprintln!("{{\"cursor\":\"{}\"}}", edges.cursor().name());
        self.resize = Some(Resize {
            window,
            edges,
            start_pointer: self.pointer_location,
            start,
        });
    }

    /// `xdg_toplevel.resize` de la aplicación.
    pub fn resize_request_edges(&mut self, window: Window, edge: xdg_toplevel::ResizeEdge) {
        self.start_resize(window, Edges::from_xdg(edge));
    }

    /// Aplica el movimiento del puntero; devuelve `true` si hay redimensionado.
    pub fn update_resize(&mut self) -> bool {
        let Some(resize) = &self.resize else {
            return false;
        };
        let delta = self.pointer_location - resize.start_pointer;
        let (dx, dy) = (delta.x.round() as i32, delta.y.round() as i32);
        let start = resize.start;
        let e = resize.edges;
        let (min, max) = resize
            .window
            .toplevel()
            .map(|top| {
                smithay::wayland::compositor::with_states(top.wl_surface(), |states| {
                    let mut cached = states
                        .cached_state
                        .get::<smithay::wayland::shell::xdg::SurfaceCachedState>();
                    let current = cached.current();
                    (current.min_size, current.max_size)
                })
            })
            .unwrap_or_default();
        let constrain = |value: i32, floor: i32, min: i32, max: i32| {
            let lower = min.max(if max > 0 { floor.min(max) } else { floor });
            value.clamp(lower, if max > 0 { max.max(lower) } else { i32::MAX })
        };
        let w = (start.size.w
            + if e.right {
                dx
            } else if e.left {
                -dx
            } else {
                0
            })
        .max(MIN_SIZE.0);
        let h = (start.size.h
            + if e.bottom {
                dy
            } else if e.top {
                -dy
            } else {
                0
            })
        .max(MIN_SIZE.1);
        let w = constrain(w, MIN_SIZE.0, min.w, max.w);
        let h = constrain(h, MIN_SIZE.1, min.h, max.h);
        let x = if e.left {
            start.loc.x + start.size.w - w
        } else {
            start.loc.x
        };
        let y = if e.top {
            start.loc.y + start.size.h - h
        } else {
            start.loc.y
        };
        let window = resize.window.clone();
        if let Some(toplevel) = window.toplevel() {
            toplevel.with_pending_state(|s| s.size = Some((w, h).into()));
            toplevel.send_pending_configure();
        }
        self.space.map_element(window, (x, y), false);
        true
    }

    pub fn end_resize(&mut self) {
        let Some(resize) = self.resize.take() else {
            return;
        };
        if let Some(toplevel) = resize.window.toplevel() {
            toplevel.with_pending_state(|s| {
                s.states.unset(xdg_toplevel::State::Resizing);
            });
            toplevel.send_pending_configure();
        }
        if let Some(rect) = self.content_rect(&resize.window) {
            eprintln!(
                "{{\"window\":\"resize\",\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
                rect.loc.x, rect.loc.y, rect.size.w, rect.size.h
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Rectangle<f64, Logical> {
        Rectangle::new((100.0, 100.0).into(), (400.0, 300.0).into())
    }

    #[test]
    fn bordes_y_esquinas() {
        let at = |x: f64, y: f64| edges_at(frame(), (x, y).into());
        assert_eq!(at(300.0, 200.0), None, "dentro");
        assert_eq!(at(80.0, 200.0), None, "lejos");
        assert_eq!(
            at(95.0, 250.0),
            Some(Edges {
                left: true,
                ..Default::default()
            })
        );
        assert_eq!(
            at(504.0, 250.0),
            Some(Edges {
                right: true,
                ..Default::default()
            })
        );
        assert_eq!(
            at(300.0, 404.0),
            Some(Edges {
                bottom: true,
                ..Default::default()
            })
        );
        assert_eq!(
            at(110.0, 96.0),
            Some(Edges {
                left: true,
                top: true,
                ..Default::default()
            })
        );
        assert_eq!(
            at(503.0, 395.0),
            Some(Edges {
                right: true,
                bottom: true,
                ..Default::default()
            })
        );
    }

    #[test]
    fn cursores_por_borde() {
        let e = |l, r, t, b| {
            Edges {
                left: l,
                right: r,
                top: t,
                bottom: b,
            }
            .cursor()
        };
        assert_eq!(e(true, false, false, false), CursorIcon::EwResize);
        assert_eq!(e(false, false, true, false), CursorIcon::NsResize);
        assert_eq!(e(true, false, true, false), CursorIcon::NwseResize);
        assert_eq!(e(false, true, true, false), CursorIcon::NeswResize);
    }
}
