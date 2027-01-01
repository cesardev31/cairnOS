//! Ratón de los juegos: quedarse quieto y mandar solo el movimiento
//! (`pointer-constraints` con bloqueo, para mirar en primera persona), no salirse de la
//! ventana (confinado) y `relative-pointer`. Xwayland los necesita también para mover el
//! cursor por su cuenta, que es lo que hacen los juegos de Windows con Proton.
//!
//! La ventana solo retiene el ratón mientras tiene el teclado: con Alt + Tab, la caja de
//! apps o el bloqueo de pantalla se suelta, y al volver se retiene otra vez.

use smithay::input::pointer::{CursorImageStatus, PointerHandle, RelativeMotionEvent};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::{RegionAttributes, get_parent};
use smithay::wayland::pointer_constraints::{
    PointerConstraint, PointerConstraintsHandler, with_pointer_constraint,
};

use super::CairnState;

/// Cómo retiene el ratón la ventana que lo tiene.
enum Hold {
    Locked,
    Confined(WlSurface, Option<RegionAttributes>),
}

/// La superficie de la que cuelga esta: la de la ventana.
pub fn root_of(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

/// Hasta dónde llega `from` moviéndose `step` sin salirse: resbala por el borde en vez de
/// pararse en seco. Si ya estaba fuera, no lo atrapa.
fn slide(
    from: Point<f64, Logical>,
    step: Point<f64, Logical>,
    inside: impl Fn(Point<f64, Logical>) -> bool,
) -> Point<f64, Logical> {
    if inside(from + step) || !inside(from) {
        return from + step;
    }
    let mut at = from;
    for axis in [Point::from((step.x, 0.0)), Point::from((0.0, step.y))] {
        if inside(at + axis) {
            at += axis;
            continue;
        }
        let (mut good, mut bad) = (0.0, 1.0);
        for _ in 0..12 {
            let middle = (good + bad) / 2.0;
            if inside(at + axis.upscale(middle)) { good = middle } else { bad = middle }
        }
        at += axis.upscale(good);
    }
    at
}

impl CairnState {
    /// La ventana de esta superficie es la que recibe el teclado.
    fn has_keyboard(&self, surface: &WlSurface) -> bool {
        self.seat
            .get_keyboard()
            .and_then(|k| k.current_focus())
            .is_some_and(|focus| root_of(&focus) == root_of(surface))
    }

    fn hold(&self) -> Option<Hold> {
        let pointer = self.seat.get_pointer()?;
        let surface = pointer.current_focus().filter(Resource::is_alive)?;
        with_pointer_constraint(&surface, &pointer, |constraint| {
            let constraint = constraint.filter(|c| c.is_active())?;
            Some(match &*constraint {
                PointerConstraint::Locked(_) => Hold::Locked,
                PointerConstraint::Confined(c) => Hold::Confined(surface.clone(), c.region().cloned()),
            })
        })
    }

    /// Una ventana retiene el ratón ahora mismo.
    pub fn pointer_held(&self) -> bool {
        self.hold().is_some()
    }

    /// Retiene o suelta el ratón según quién tenga el teclado.
    pub fn update_constraint(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else { return };
        let Some(surface) = pointer.current_focus().filter(Resource::is_alive) else { return };
        let allowed = !self.lock.active && !self.switching && self.has_keyboard(&surface);
        let local = self
            .surface_at(self.pointer_location)
            .filter(|(under, _)| *under == surface)
            .map(|(_, origin)| (self.pointer_location - origin).to_i32_floor());
        let change = with_pointer_constraint(&surface, &pointer, |constraint| {
            let constraint = constraint?;
            match (constraint.is_active(), allowed) {
                (true, false) => constraint.deactivate(),
                (false, true)
                    if local.is_some_and(|p| constraint.region().is_none_or(|r| r.contains(p))) =>
                {
                    constraint.activate()
                }
                _ => return None,
            }
            Some(allowed)
        });
        if let Some(held) = change {
            eprintln!("{{\"pointer\":\"{}\"}}", if held { "held" } else { "released" });
        }
    }

    /// `point` es de `surface` (sin nada del escritorio encima) y de su región.
    fn inside(&self, surface: &WlSurface, region: Option<&RegionAttributes>, point: Point<f64, Logical>) -> bool {
        self.clamp_pointer(point) == point
            && self.surface_at(point).is_some_and(|(under, origin)| {
                under == *surface && region.is_none_or(|r| r.contains((point - origin).to_i32_floor()))
            })
    }

    /// El ratón se movió `delta`; suelto quedaría en `target`.
    pub fn pointer_moved(
        &mut self,
        target: Point<f64, Logical>,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        utime: u64,
    ) {
        let hold = self.hold();
        if let Some(pointer) = self.seat.get_pointer() {
            let under = self.pointer_target().1;
            pointer.relative_motion(self, under, &RelativeMotionEvent { delta, delta_unaccel, utime });
            if let Some(Hold::Locked) = hold {
                pointer.frame(self);
                return;
            }
        }
        self.pointer_location = match &hold {
            Some(Hold::Confined(surface, region)) => {
                slide(self.pointer_location, delta, |p| self.inside(surface, region.as_ref(), p))
            }
            _ => target,
        };
        self.dispatch_pointer_motion((utime / 1000) as u32);
        self.update_constraint();
    }

    /// Una vez por vuelta: si cambió lo que hay bajo un ratón quieto (Alt + Tab, una
    /// ventana que se cierra), la ventana nueva se entera y pone su cursor. El escritorio
    /// no: para él, estar encima es elegir (una miniatura de Alt + Tab, abrir la isla), y
    /// eso solo cuenta si el ratón se mueve. La consola sí: lo primero que hace es esconderlo.
    pub fn pointer_tick(&mut self) {
        if self.lock.active {
            return;
        }
        self.focus_tick();
        self.update_constraint();
        let Some(pointer) = self.seat.get_pointer() else { return };
        let busy = self.resize.is_some()
            || self.decorations.drag.is_some()
            || pointer.is_grabbed()
            || self.pointer_held()
            || (self.pointer_over_top_layer() && !self.console_in_front());
        if busy || self.pointer_target().1.map(|(surface, _)| surface) == pointer.current_focus() {
            return;
        }
        self.dispatch_pointer_motion(self.clock.now().as_millis());
        self.update_constraint();
    }

    /// Avisa al programa de que su cursor ya se vio. Xwayland no pone otro hasta saberlo:
    /// sin esto, el cursor de un juego que lo esconde y lo saca no volvía.
    pub fn send_cursor_frame(&self) {
        if let CursorImageStatus::Surface(surface) = &self.cursor_status
            && surface.is_alive()
        {
            smithay::desktop::utils::send_frames_surface_tree(
                surface,
                &self.output,
                self.clock.now(),
                Some(std::time::Duration::ZERO),
                |_, _| Some(self.output.clone()),
            );
        }
    }
}

impl PointerConstraintsHandler for CairnState {
    fn new_constraint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<Self>) {
        self.update_constraint();
    }

    /// Con el ratón retenido, el juego dice dónde pinta su cursor: ahí aparece al soltarlo.
    fn cursor_position_hint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>, location: Point<f64, Logical>) {
        if !with_pointer_constraint(surface, pointer, |c| c.is_some_and(|c| c.is_active())) {
            return;
        }
        let Some((_, origin)) = self.surface_at(self.pointer_location).filter(|(under, _)| under == surface) else { return };
        let place = origin + location;
        if self.inside(surface, None, place) {
            self.pointer_location = place;
            pointer.set_location(place);
        }
    }
}
smithay::delegate_pointer_constraints!(CairnState);
smithay::delegate_relative_pointer!(CairnState);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confinado_resbala_por_el_borde() {
        let inside = |p: Point<f64, Logical>| (0.0..=100.0).contains(&p.x) && (0.0..=50.0).contains(&p.y);
        let go = |from: (f64, f64), step: (f64, f64)| slide(from.into(), step.into(), inside);
        assert_eq!(go((10.0, 10.0), (5.0, -5.0)), (15.0, 5.0).into());
        // Contra el borde derecho: se queda pegado a él y sigue bajando.
        let at = go((90.0, 10.0), (40.0, 7.0));
        assert!((at.x - 100.0).abs() < 0.1 && at.x <= 100.0 && at.y == 17.0, "{at:?}");
        // En la esquina, ni un paso más.
        assert_eq!(go((100.0, 50.0), (9.0, 9.0)), (100.0, 50.0).into());
        // El que ya estaba fuera no queda atrapado.
        assert_eq!(go((200.0, 10.0), (5.0, 0.0)), (205.0, 10.0).into());
    }
}
