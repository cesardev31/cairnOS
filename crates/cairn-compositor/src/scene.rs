//! Constantes visuales y política portable de colocación de ventanas.
//!
//! Referencia: `docs/design/visual-contract.md`.

/// Color de fondo base de CairnOS (`#0d0f26`) en formato RGBA normalizado.
pub const BACKGROUND_RGBA: [f32; 4] = [13.0 / 255.0, 15.0 / 255.0, 38.0 / 255.0, 1.0];

/// Radio de esquina de ventana del contrato visual (26 px).
pub const WINDOW_RADIUS_PX: f32 = 26.0;

/// Colocación inicial en cascada para ventanas `xdg-shell` recién mapeadas.
#[derive(Debug, Clone)]
pub struct WindowCascade {
    next_index: i32,
    origin_x: i32,
    origin_y: i32,
    step_x: i32,
    step_y: i32,
}

impl Default for WindowCascade {
    fn default() -> Self {
        Self {
            next_index: 0,
            origin_x: 72,
            origin_y: 64,
            step_x: 36,
            step_y: 32,
        }
    }
}

impl WindowCascade {
    /// Calcula la posición `(x, y)` de la siguiente ventana dentro del área de salida.
    pub fn next_position(&mut self, output_width: i32, output_height: i32) -> (i32, i32) {
        let max_steps_x = ((output_width - self.origin_x - 320).max(self.step_x)) / self.step_x;
        let max_steps_y = ((output_height - self.origin_y - 240).max(self.step_y)) / self.step_y;
        let slots = max_steps_x.min(max_steps_y).max(1);

        let slot = self.next_index % slots;
        self.next_index = self.next_index.wrapping_add(1);

        (
            self.origin_x + slot * self.step_x,
            self.origin_y + slot * self.step_y,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cascades_windows_and_wraps_inside_output() {
        let mut cascade = WindowCascade::default();
        let p0 = cascade.next_position(1920, 1080);
        let p1 = cascade.next_position(1920, 1080);
        assert_eq!(p0, (72, 64));
        assert_eq!(p1, (108, 96));

        // En una salida compacta debe envolver sin salirse del área útil.
        let mut small = WindowCascade::default();
        for _ in 0..20 {
            let (x, y) = small.next_position(800, 600);
            assert!(x >= 72 && x < 800);
            assert!(y >= 64 && y < 600);
        }
    }
}
