//! Icono que se lleva con el puntero: del dock a fuera, dentro del dock para
//! reordenar o de la caja de apps al dock. Vive en su propia superficie, así
//! que puede ir por toda la pantalla, y al soltarlo vuela a su sitio.

use crate::paint::Rect;
use cairn_theme::motion::{MotionSpec, SpringIntegrator};

/// Cuánto crece el icono al levantarlo.
const LIFT: f32 = 1.18;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Goal {
    Follow,
    Land,
    Vanish,
}

#[derive(Debug, Clone)]
pub struct Ghost {
    pub id: String,
    pub label: String,
    /// Punto al que tiende: el puntero o el centro del sitio donde cae.
    anchor: (f32, f32),
    /// Distancia que falta hasta ese punto.
    offset: [SpringIntegrator; 2],
    size: SpringIntegrator,
    alpha: SpringIntegrator,
    goal: Goal,
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

impl Ghost {
    /// Levanta el icono que está en `from`. `base` es el tamaño del dock.
    pub fn lift(id: &str, label: &str, from: Rect, pointer: (f32, f32), base: f32, reduced: bool) -> Self {
        let (cx, cy) = center(from);
        let spring = |value| SpringIntegrator::new(value, MotionSpec::DOCK_REORDER);
        let mut ghost = Self {
            id: id.into(),
            label: label.into(),
            anchor: pointer,
            offset: [spring(cx - pointer.0), spring(cy - pointer.1)],
            size: spring(from.w),
            alpha: spring(1.0),
            goal: Goal::Follow,
        };
        ghost.offset.iter_mut().for_each(|o| o.set_target(0.0, reduced));
        ghost.size.set_target(base * LIFT, reduced);
        ghost
    }

    pub fn center(&self) -> (f32, f32) {
        (self.anchor.0 + self.offset[0].value, self.anchor.1 + self.offset[1].value)
    }

    pub fn size(&self) -> f32 {
        self.size.value.max(1.0)
    }

    pub fn alpha(&self) -> f32 {
        self.alpha.value.clamp(0.0, 1.0)
    }

    pub fn held(&self) -> bool {
        self.goal == Goal::Follow
    }

    pub fn landing(&self) -> bool {
        self.goal == Goal::Land
    }

    pub fn follow(&mut self, pointer: (f32, f32)) {
        if self.held() {
            self.anchor = pointer;
        }
    }

    /// Soltado: vuela hasta `to`. Se puede repetir si el sitio se mueve.
    pub fn land(&mut self, to: Rect, reduced: bool) {
        let (from, to_center) = (self.center(), center(to));
        self.goal = Goal::Land;
        self.anchor = to_center;
        self.offset[0].value = from.0 - to_center.0;
        self.offset[1].value = from.1 - to_center.1;
        self.offset.iter_mut().for_each(|o| o.set_target(0.0, reduced));
        self.size.set_target(to.w, reduced);
    }

    /// Soltado fuera: encoge y se desvanece donde está.
    pub fn vanish(&mut self, reduced: bool) {
        self.goal = Goal::Vanish;
        self.size.set_target(self.size.value * 0.55, reduced);
        self.alpha.set_target(0.0, reduced);
    }

    /// Avanza y dice si queda algo por mover.
    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let mut active = self.size.step_px(dt, reduced);
        active |= self.alpha.step(dt, reduced) && self.alpha.value > 0.02;
        for axis in &mut self.offset {
            active |= axis.step_px(dt, reduced);
        }
        active
    }

    /// Ya llegó o desapareció: se puede quitar.
    pub fn finished(&self) -> bool {
        let still = |s: &SpringIntegrator| s.value == s.target;
        match self.goal {
            Goal::Follow => false,
            Goal::Land => self.offset.iter().all(still) && still(&self.size),
            Goal::Vanish => self.alpha.value <= 0.02,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_levanta_sigue_al_puntero_y_aterriza() {
        let from = Rect::new(100.0, 700.0, 48.0, 48.0);
        let mut g = Ghost::lift("notas", "Notas", from, (110.0, 705.0), 48.0, false);
        assert_eq!(g.center(), (124.0, 724.0), "sale de donde estaba, sin saltar al puntero");
        for step in 0..60 {
            g.follow((110.0 + step as f32 * 5.0, 705.0 - step as f32 * 10.0));
            g.tick(1.0 / 60.0, false);
        }
        assert_eq!(g.center(), (405.0, 115.0));
        assert!(g.size() > 55.0 && !g.finished());
        let to = Rect::new(300.0, 732.0, 48.0, 48.0);
        g.land(to, false);
        assert_eq!(g.center(), (405.0, 115.0), "al soltar tampoco salta");
        let frames = (0..200).take_while(|_| g.tick(1.0 / 60.0, false)).count();
        assert!(g.finished() && frames < 70, "{frames}");
        assert_eq!((g.center(), g.size()), ((324.0, 756.0), 48.0));
    }

    #[test]
    fn fuera_se_desvanece() {
        let from = Rect::new(0.0, 0.0, 48.0, 48.0);
        let mut g = Ghost::lift("notas", "Notas", from, (24.0, 24.0), 48.0, false);
        g.vanish(false);
        (0..60).for_each(|_| { g.tick(1.0 / 60.0, false); });
        assert!(g.finished());
        let mut g = Ghost::lift("notas", "Notas", from, (24.0, 24.0), 48.0, true);
        g.vanish(true);
        assert!(g.finished());
    }
}
