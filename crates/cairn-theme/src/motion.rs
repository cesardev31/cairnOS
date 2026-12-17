//! Especificaciones de movimiento (springs y curvas) e integrador con soporte `reduced-motion`.

/// Parámetros de un resorte amortiguado equivalente a Framer Motion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringSpec {
    pub mass: f32,
    pub stiffness: f32,
    pub damping: f32,
}

/// Curva cúbica de Bézier `[x1, y1, x2, y2]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier(pub f32, pub f32, pub f32, pub f32);

/// Transición con duración fija y curva de aceleración.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TweenSpec {
    pub duration_ms: u32,
    pub curve: CubicBezier,
}

/// Catálogo exacto de movimiento de `docs/design/visual-contract.md`.
pub struct MotionSpec;

impl MotionSpec {
    pub const TOGGLE: SpringSpec = SpringSpec {
        mass: 1.0,
        stiffness: 600.0,
        damping: 34.0,
    };
    pub const SEGMENTED: SpringSpec = SpringSpec {
        mass: 1.0,
        stiffness: 500.0,
        damping: 36.0,
    };
    pub const WINDOW_ENTER: SpringSpec = SpringSpec {
        mass: 1.0,
        stiffness: 260.0,
        damping: 28.0,
    };
    pub const WIZARD_STEP: TweenSpec = TweenSpec {
        duration_ms: 220,
        curve: CubicBezier(0.22, 0.8, 0.3, 1.0),
    };
    pub const DROPDOWN_DURATION_MS: u32 = 140;
    pub const DESKTOP_PANEL: SpringSpec = SpringSpec {
        mass: 1.0,
        stiffness: 420.0,
        damping: 32.0,
    };
    pub const DYNAMIC_ISLAND: SpringSpec = SpringSpec {
        mass: 1.0,
        stiffness: 380.0,
        damping: 34.0,
    };
    pub const ISLAND_CONTENT_COMPACT_MS: u32 = 160;
    pub const ISLAND_CONTENT_OPEN_MS: u32 = 180;
    pub const NOTIFICATION_BANNER: SpringSpec = SpringSpec {
        mass: 1.0,
        stiffness: 380.0,
        damping: 34.0,
    };
    pub const NOTIFICATION_EXIT_MS: u32 = 220;
    pub const DOCK_MAGNIFY: SpringSpec = SpringSpec {
        mass: 0.1,
        stiffness: 170.0,
        damping: 14.0,
    };
    /// Iconos del dock que se apartan o vuelven a su sitio.
    pub const DOCK_REORDER: SpringSpec = SpringSpec {
        mass: 1.0,
        stiffness: 340.0,
        damping: 32.0,
    };
    /// Caja de apps: entra y sale sin rebotar.
    pub const LAUNCHER: SpringSpec = SpringSpec {
        mass: 1.0,
        stiffness: 300.0,
        damping: 34.0,
    };
    pub const SPACE_SWITCH: TweenSpec = TweenSpec {
        duration_ms: 280,
        curve: CubicBezier(0.22, 1.0, 0.36, 1.0),
    };
    pub const CARD_HOVER_MS: u32 = 180;
    pub const BUTTON_PRESS_MS: u32 = 120;
    pub const BUTTON_PRESS_SCALE: f32 = 0.97;
}

/// Integrador numérico semi-implícito de Euler para animaciones de resorte.
///
/// Cuando `reduced_motion` está activo, salta directamente al valor objetivo sin oscilar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringIntegrator {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub spec: SpringSpec,
}

impl SpringIntegrator {
    pub const fn new(initial: f32, spec: SpringSpec) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            spec,
        }
    }

    pub fn set_target(&mut self, target: f32, reduced_motion: bool) {
        self.target = target;
        if reduced_motion {
            self.value = target;
            self.velocity = 0.0;
        }
    }

    /// Avanza `dt_secs` segundos mediante subpasos cortos estables y devuelve si sigue activa.
    pub fn step(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        if reduced_motion {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let mut remaining = dt_secs.clamp(0.0, 0.15);
        let mass = self.spec.mass.max(0.01);
        const MAX_SUBSTEP: f32 = 0.002;
        while remaining > 0.0 {
            let dt = remaining.min(MAX_SUBSTEP);
            let displacement = self.value - self.target;
            let spring_force = -self.spec.stiffness * displacement;
            let damping_force = -self.spec.damping * self.velocity;
            let accel = (spring_force + damping_force) / mass;

            self.velocity += accel * dt;
            self.value += self.velocity * dt;
            remaining -= dt;
        }

        if (self.value - self.target).abs() < 0.01 && self.velocity.abs() < 0.05 {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    /// Como [`Self::step`] para magnitudes en píxeles: termina al quedar a una
    /// fracción que no se ve, sin repintar durante toda la cola del muelle.
    pub fn step_px(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        let moving = self.step(dt_secs, reduced_motion);
        if moving && (self.value - self.target).abs() < 0.2 && self.velocity.abs() < 4.0 {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_springs_stop_when_the_rest_is_invisible() {
        let frames = |px: bool| {
            let mut spring = SpringIntegrator::new(200.0, MotionSpec::DYNAMIC_ISLAND);
            spring.set_target(420.0, false);
            let moving = |s: &mut SpringIntegrator| {
                if px { s.step_px(1.0 / 60.0, false) } else { s.step(1.0 / 60.0, false) }
            };
            let n = (0..600).take_while(|_| moving(&mut spring)).count();
            assert_eq!(spring.value, 420.0);
            n
        };
        assert!(frames(true) < frames(false));
    }

    #[test]
    fn spring_converges_and_respects_reduced_motion() {
        let mut spring = SpringIntegrator::new(34.0, MotionSpec::DYNAMIC_ISLAND);
        spring.set_target(214.0, false);
        for _ in 0..120 {
            spring.step(1.0 / 60.0, false);
        }
        assert!((spring.value - 214.0).abs() < 0.5);

        let mut reduced = SpringIntegrator::new(34.0, MotionSpec::DYNAMIC_ISLAND);
        reduced.set_target(214.0, true);
        assert_eq!(reduced.value, 214.0);
        assert!(!reduced.step(1.0 / 60.0, true));
    }
}
