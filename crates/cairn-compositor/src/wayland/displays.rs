//! Pantallas además de la principal.
//!
//! La principal (`CairnState::output`) está en (0, 0) y lleva la barra, el dock y
//! la isla. Las demás amplían el escritorio a su lado o repiten lo que muestra la
//! principal. Qué se enciende y dónde va lo decide `cairn_shell::displays::arrange`
//! con lo elegido en Ajustes; el backend pone el modo y llama a [`CairnState::place_extras`].
use smithay::desktop::{Window, WindowSurfaceType, layer_map_for_output};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size, Transform};

use super::CairnState;

/// Una pantalla más.
pub struct Extra {
    pub output: Output,
    global: GlobalId,
    /// Parte del escritorio que muestra (en espejo, la de la principal).
    pub area: Rectangle<i32, Logical>,
    /// Muestra lo mismo que la principal, escalado.
    pub mirror: bool,
}

/// Lo que el backend pide para una pantalla más.
pub struct ExtraWanted {
    pub connector: String,
    pub name: String,
    pub size_mm: (i32, i32),
    pub mode: Mode,
    pub location: Point<i32, Logical>,
    pub mirror: bool,
}

impl CairnState {
    /// Área de la principal.
    pub fn primary_area(&self) -> Rectangle<i32, Logical> {
        Rectangle::from_size(self.output_size)
    }

    /// Partes del escritorio que se ven: la principal y las que lo amplían.
    pub fn desktop_areas(&self) -> Vec<Rectangle<i32, Logical>> {
        let mut areas = vec![self.primary_area()];
        areas.extend(self.extras.iter().filter(|e| !e.mirror).map(|e| e.area));
        areas
    }

    /// Área en la que está `point`; fuera de todas, la principal.
    pub fn area_at(&self, point: Point<f64, Logical>) -> Rectangle<i32, Logical> {
        self.desktop_areas()
            .into_iter()
            .find(|a| a.to_f64().contains(point))
            .unwrap_or_else(|| self.primary_area())
    }

    /// Pantallas del escritorio y dónde empieza cada una; la principal, primero. Cada una tiene
    /// sus propias capas (paneles, menús…).
    pub fn desktop_outputs(&self) -> Vec<(Output, Point<i32, Logical>)> {
        let mut outputs = vec![(self.output.clone(), Point::default())];
        outputs.extend(self.extras.iter().filter(|e| !e.mirror).map(|e| (e.output.clone(), e.area.loc)));
        outputs
    }

    /// Pantalla y sitio de la capa `surface`.
    pub fn layer_home(&self, surface: &WlSurface) -> Option<(Output, Point<i32, Logical>)> {
        self.desktop_outputs()
            .into_iter()
            .find(|(output, _)| layer_map_for_output(output).layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some())
    }

    /// Dónde se abre lo nuevo: en la pantalla del puntero, sin lo que ocupan la barra y el dock.
    pub fn opening_area(&self) -> Rectangle<i32, Logical> {
        let area = self.area_at(self.pointer_location);
        if area == self.primary_area() { self.work_area() } else { area }
    }

    /// Una pantalla que se va se lleva sus capas: quien las puso las pondrá en otra.
    fn close_layers(output: &Output) {
        let layers: Vec<_> = layer_map_for_output(output).layers().cloned().collect();
        for layer in layers {
            layer.layer_surface().send_close();
            layer_map_for_output(output).unmap_layer(&layer);
        }
    }

    /// La pantalla añadida que pide una app para ponerse a pantalla completa.
    pub fn requested_area(&self, output: Option<&WlOutput>) -> Option<Rectangle<i32, Logical>> {
        let output = Output::from_resource(output?)?;
        self.extras.iter().find(|e| e.output == output && !e.mirror).map(|e| e.area)
    }

    /// Área en la que está la mayor parte de la ventana.
    pub fn area_of(&self, window: &Window) -> Rectangle<i32, Logical> {
        let Some(content) = self.content_rect(window) else {
            return self.primary_area();
        };
        let center = content.loc.to_f64() + content.size.to_f64().downscale(2.0).to_point();
        self.area_at(center)
    }

    /// El puntero no sale del escritorio: si cae en un hueco entre pantallas de
    /// distinto tamaño, va al punto más cercano de la pantalla más cercana.
    pub fn clamp_pointer(&self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        let mut best = point;
        let mut distance = f64::INFINITY;
        for area in self.desktop_areas() {
            let x = point.x.clamp(area.loc.x as f64, (area.loc.x + area.size.w - 1).max(area.loc.x) as f64);
            let y = point.y.clamp(area.loc.y as f64, (area.loc.y + area.size.h - 1).max(area.loc.y) as f64);
            let d = (x - point.x).hypot(y - point.y);
            if d < distance {
                (best, distance) = ((x, y).into(), d);
            }
        }
        best
    }

    /// Rectángulo que abarca todas las pantallas que amplían el escritorio. Los
    /// punteros absolutos (tabletas) lo recorren entero.
    pub fn desktop_bounds(&self) -> Rectangle<i32, Logical> {
        self.desktop_areas()
            .into_iter()
            .reduce(|a, b| a.merge(b))
            .unwrap_or_else(|| self.primary_area())
    }

    /// Contenido maximizado en `area`: en la principal, todo menos la cabecera
    /// (el escritorio esconde el dock y las islas); en las demás, igual.
    pub fn maximized_in(&self, area: Rectangle<i32, Logical>, header: i32) -> Rectangle<i32, Logical> {
        Rectangle::new(
            (area.loc.x, area.loc.y + header).into(),
            (area.size.w, (area.size.h - header).max(1)).into(),
        )
    }

    /// Enciende, mueve o apaga las pantallas además de la principal. Las
    /// ventanas que se quedan sin pantalla vuelven a la principal.
    pub fn place_extras(&mut self, wanted: Vec<ExtraWanted>) {
        let before: Vec<(String, Rectangle<i32, Logical>, bool)> =
            self.extras.iter().map(|e| (e.output.name(), e.area, e.mirror)).collect();
        let mut kept = Vec::new();
        for extra in std::mem::take(&mut self.extras) {
            if wanted.iter().any(|w| w.connector == extra.output.name()) {
                kept.push(extra);
            } else {
                Self::close_layers(&extra.output);
                self.space.unmap_output(&extra.output);
                self.display_handle.remove_global::<Self>(extra.global);
            }
        }
        for item in wanted {
            let size: Size<i32, Logical> = item.mode.size.to_logical(1);
            let area = if item.mirror { self.primary_area() } else { Rectangle::new(item.location, size) };
            let index = kept.iter().position(|e| e.output.name() == item.connector);
            let extra = match index {
                Some(i) => &mut kept[i],
                None => {
                    let output = Output::new(
                        item.connector.clone(),
                        PhysicalProperties {
                            size: item.size_mm.into(),
                            subpixel: Subpixel::Unknown,
                            make: item.name.clone(),
                            model: item.name.clone(),
                        },
                    );
                    let global = output.create_global::<Self>(&self.display_handle);
                    kept.push(Extra { output, global, area, mirror: item.mirror });
                    kept.last_mut().expect("recién añadida")
                }
            };
            extra.area = area;
            extra.mirror = item.mirror;
            extra.output.change_current_state(Some(item.mode), Some(Transform::Normal), Some(Scale::Integer(1)), Some(area.loc));
            extra.output.set_preferred(item.mode);
            // Las capas a pantalla completa toman el tamaño nuevo.
            layer_map_for_output(&extra.output).arrange();
            if item.mirror {
                Self::close_layers(&extra.output);
                // En espejo no es parte del escritorio: las ventanas no entran en ella.
                self.space.unmap_output(&extra.output);
            } else {
                self.space.map_output(&extra.output, area.loc);
            }
        }
        self.extras = kept;
        let after: Vec<(String, Rectangle<i32, Logical>, bool)> =
            self.extras.iter().map(|e| (e.output.name(), e.area, e.mirror)).collect();
        if before != after {
            for (name, area, mirror) in &after {
                eprintln!(
                    "{{\"displays\":\"extra\",\"connector\":{name:?},\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"mirror\":{mirror}}}",
                    area.loc.x, area.loc.y, area.size.w, area.size.h
                );
            }
            self.stage_lost();
            self.rescue_windows();
            self.pointer_location = self.clamp_pointer(self.pointer_location);
            self.wake();
        }
    }

    /// Ventanas que ya no se ven en ninguna pantalla: a la principal. Las
    /// maximizadas o a pantalla completa toman el tamaño de la suya.
    fn rescue_windows(&mut self) {
        let areas = self.desktop_areas();
        let primary = self.primary_area();
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            let Some(content) = self.content_rect(&window) else { continue };
            let center = content.loc + Point::from((content.size.w / 2, content.size.h / 2));
            let visible = areas.iter().any(|a| a.contains(center));
            let area = if visible { self.area_of(&window) } else { primary };
            let Some(top) = window.toplevel().cloned() else { continue };
            let state = top.with_pending_state(|s| {
                (s.states.contains(xdg_toplevel::State::Fullscreen), s.states.contains(xdg_toplevel::State::Maximized))
            });
            let rect = match state {
                (true, _) => area,
                (_, true) => self.maximized_in(area, self.decoration_height(&window)),
                _ if visible => continue,
                _ => {
                    let work = self.work_area();
                    let w = content.size.w.min(work.size.w);
                    let h = content.size.h.min(work.size.h - self.decoration_height(&window));
                    let loc = (work.loc.x + (work.size.w - w) / 2, work.loc.y + self.decoration_height(&window) + (work.size.h - self.decoration_height(&window) - h).max(0) / 2);
                    self.space.map_element(window, loc, false);
                    eprintln!("{{\"displays\":\"rescued\",\"x\":{},\"y\":{}}}", loc.0, loc.1);
                    continue;
                }
            };
            self.space.map_element(window, rect.loc, false);
            top.with_pending_state(|s| s.size = Some(rect.size));
            top.send_configure();
            eprintln!("{{\"displays\":\"rescued\",\"x\":{},\"y\":{}}}", rect.loc.x, rect.loc.y);
        }
    }

    /// Super + Mayús + ← / →: la ventana activa pasa a la pantalla de al lado,
    /// en el mismo sitio relativo y con el mismo estado.
    pub fn move_focused_to_display(&mut self, direction: i32) {
        let areas = self.desktop_areas();
        if areas.len() < 2 {
            return;
        }
        let Some(window) = self.focused_window() else { return };
        let Some(content) = self.content_rect(&window) else { return };
        let from = self.area_of(&window);
        let mut order = areas.clone();
        order.sort_by_key(|a| (a.loc.x, a.loc.y));
        let at = order.iter().position(|a| *a == from).unwrap_or(0) as i32;
        let to = order[(at + direction).rem_euclid(order.len() as i32) as usize];
        if to == from {
            return;
        }
        let Some(top) = window.toplevel().cloned() else { return };
        let (full, maxed) = top.with_pending_state(|s| {
            (s.states.contains(xdg_toplevel::State::Fullscreen), s.states.contains(xdg_toplevel::State::Maximized))
        });
        let rect = if full {
            to
        } else if maxed {
            self.maximized_in(to, self.decoration_height(&window))
        } else {
            let fx = (content.loc.x - from.loc.x) as f64 / from.size.w.max(1) as f64;
            let fy = (content.loc.y - from.loc.y) as f64 / from.size.h.max(1) as f64;
            let w = content.size.w.min(to.size.w);
            let h = content.size.h.min(to.size.h - self.decoration_height(&window));
            let x = (to.loc.x + (fx * to.size.w as f64) as i32).clamp(to.loc.x, to.loc.x + to.size.w - w);
            let y = (to.loc.y + (fy * to.size.h as f64) as i32).clamp(to.loc.y + self.decoration_height(&window), (to.loc.y + to.size.h - h).max(to.loc.y + self.decoration_height(&window)));
            Rectangle::new((x, y).into(), (w, h).into())
        };
        let crosses = self.stage_area().is_some_and(|a| a == from || a == to);
        self.space.map_element(window.clone(), rect.loc, true);
        if full || maxed || rect.size != content.size {
            top.with_pending_state(|s| s.size = Some(rect.size));
            top.send_configure();
        }
        if crosses {
            self.stage_crossed(&window, to);
        }
        eprintln!(
            "{{\"displays\":\"moved\",\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
            rect.loc.x, rect.loc.y, rect.size.w, rect.size.h
        );
        self.wake();
    }

    /// Ventana con el foco del teclado.
    fn focused_window(&self) -> Option<Window> {
        let focus = self.seat.get_keyboard()?.current_focus()?;
        self.space
            .elements()
            .find(|w| w.toplevel().is_some_and(|t| *t.wl_surface() == focus))
            .cloned()
    }
}
