//! Modelo del Dock (flotante, barra completa y lateral) con magnificación por resorte.

use cairn_theme::motion::{MotionSpec, SpringIntegrator};

use crate::window::Rect;

/// Tres variantes del dock definidas en `App.jsx` (`DOCKS`) y `visual-contract.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockMode {
    Floating,
    FullBar,
    Lateral,
}

#[derive(Debug, Clone)]
pub struct DockItem {
    pub id: String,
    pub label: String,
    pub running: bool,
    pub minimized: bool,
    pub size: SpringIntegrator,
}

impl DockItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>, base_size: f32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            running: false,
            minimized: false,
            size: SpringIntegrator::new(base_size, MotionSpec::DOCK_MAGNIFY),
        }
    }
}

/// Estado del dock con magnificación reactiva al puntero y respeto por `reduced-motion`.
#[derive(Debug, Clone)]
pub struct DockState {
    pub mode: DockMode,
    pub magnify: bool,
    pub base_icon_px: f32,
    pub max_icon_px: f32,
    pub items: Vec<DockItem>,
}

impl DockState {
    pub fn new(mode: DockMode, items: Vec<(&str, &str)>) -> Self {
        let base_icon_px = 46.0;
        Self {
            mode,
            magnify: true,
            base_icon_px,
            max_icon_px: 68.0,
            items: items
                .into_iter()
                .map(|(id, label)| DockItem::new(id, label, base_icon_px))
                .collect(),
        }
    }

    /// Actualiza los tamaños objetivo según la posición del puntero en el eje principal del dock.
    pub fn set_pointer_axis(&mut self, pointer_pos: Option<f32>, reduced_motion: bool) {
        let gap = 10.0;
        let stride = self.base_icon_px + gap;
        for (idx, item) in self.items.iter_mut().enumerate() {
            let target = match pointer_pos {
                Some(pos) if self.magnify && !reduced_motion => {
                    let center = idx as f32 * stride + self.base_icon_px * 0.5;
                    let dist = (pos - center).abs();
                    let influence = (1.0 - (dist / 130.0)).clamp(0.0, 1.0);
                    let smooth = influence * influence * (3.0 - 2.0 * influence);
                    self.base_icon_px + (self.max_icon_px - self.base_icon_px) * smooth
                }
                _ => self.base_icon_px,
            };
            item.size.set_target(target, reduced_motion);
        }
    }

    pub fn tick(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        let mut active = false;
        for item in &mut self.items {
            if item.size.step(dt_secs, reduced_motion) {
                active = true;
            }
        }
        active
    }

    /// Índice del icono bajo `axis` (posición a lo largo del dock medida desde
    /// el borde interior del relleno, como en `set_pointer_axis`).
    pub fn item_at(&self, axis: f32) -> Option<usize> {
        let gap = 10.0;
        let mut start = 0.0;
        for (index, item) in self.items.iter().enumerate() {
            let end = start + item.size.value;
            // La mitad del hueco a cada lado también cuenta para el icono.
            if axis >= start - gap * 0.5 && axis < end + gap * 0.5 {
                return Some(index);
            }
            start = end + gap;
        }
        None
    }

    /// Calcula el rectángulo contenedor del dock sobre una salida de tamaño `(output_w, output_h)`.
    pub fn container_rect(&self, output_w: f32, output_h: f32) -> Rect {
        let gap = 10.0;
        let padding = 12.0;
        let sum_sizes: f32 = self.items.iter().map(|i| i.size.value).sum();
        let gaps = (self.items.len().saturating_sub(1) as f32) * gap;
        let primary = sum_sizes + gaps + padding * 2.0;
        let thickness = self.base_icon_px + padding * 2.0;

        match self.mode {
            DockMode::Floating => Rect::new(
                (output_w - primary) * 0.5,
                output_h - thickness - 12.0,
                primary,
                thickness,
            ),
            DockMode::FullBar => Rect::new(0.0, output_h - thickness, output_w, thickness),
            DockMode::Lateral => Rect::new(
                12.0,
                (output_h - primary) * 0.5,
                thickness,
                primary,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_magnifies_under_pointer_and_disables_under_reduced_motion() {
        let mut dock = DockState::new(
            DockMode::Floating,
            vec![("files", "Archivos"), ("settings", "Ajustes"), ("terminal", "Terminal")],
        );
        dock.set_pointer_axis(Some(23.0), false);
        for _ in 0..90 {
            dock.tick(1.0 / 60.0, false);
        }
        assert!(dock.items[0].size.value > dock.base_icon_px + 15.0);
        assert!(dock.items[0].size.value > dock.items[2].size.value);

        // Con reduced-motion no se magnifica y vuelve de inmediato al tamaño base.
        dock.set_pointer_axis(Some(23.0), true);
        assert_eq!(dock.items[0].size.value, dock.base_icon_px);
    }

    #[test]
    fn icono_bajo_el_puntero() {
        let dock = DockState::new(
            DockMode::Floating,
            vec![("files", "Archivos"), ("settings", "Ajustes"), ("terminal", "Terminal")],
        );
        let step = dock.base_icon_px + 10.0;
        assert_eq!(dock.item_at(1.0), Some(0));
        assert_eq!(dock.item_at(step + 1.0), Some(1));
        assert_eq!(dock.item_at(2.0 * step + 1.0), Some(2));
        assert_eq!(dock.item_at(3.0 * step + 1.0), None);
        assert_eq!(dock.item_at(-20.0), None);
    }
}
