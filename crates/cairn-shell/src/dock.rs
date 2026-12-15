//! Modelo del Dock (flotante, barra completa y lateral) con magnificación por resorte.
//!
//! Geometría y movimiento de `DockItem` en `App.jsx`: mosaicos de `base` px con
//! 8 px de separación y de relleno, magnificación lineal hasta `base * 1.65` a
//! menos de 120 px del puntero, resorte `0.1 / 170 / 14`, rebote al abrir una
//! aplicación (`y: [0, -18, 0, -9, 0]` en 0,75 s) y escala 0,92 al pulsar.

use cairn_theme::motion::{MotionSpec, SpringIntegrator};

use crate::window::Rect;

/// Tres variantes del dock definidas en `App.jsx` (`DOCKS`) y `visual-contract.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockMode {
    Floating,
    FullBar,
    Lateral,
}

/// Separación entre iconos y relleno del contenedor (`gap-2`, `px-2`, `pb-2`).
pub const DOCK_GAP: f32 = 8.0;
pub const DOCK_PADDING: f32 = 8.0;
/// Distancia al borde de la pantalla (`bottom-3`).
pub const DOCK_MARGIN: f32 = 12.0;
/// Factor y alcance de la magnificación (`useTransform(dist, [-120, 0, 120], …)`).
pub const MAGNIFY_FACTOR: f32 = 1.65;
pub const MAGNIFY_REACH: f32 = 120.0;
/// Rebote al abrir: fotogramas clave en px y duración.
const BOUNCE_KEYS: [f32; 5] = [0.0, -18.0, 0.0, -9.0, 0.0];
const BOUNCE_SECS: f32 = 0.75;
/// Escala del icono pulsado (`whileTap={{ scale: 0.92 }}`).
pub const PRESS_SCALE: f32 = 0.92;

#[derive(Debug, Clone)]
pub struct DockItem {
    pub id: String,
    pub label: String,
    pub running: bool,
    pub minimized: bool,
    pub size: SpringIntegrator,
    /// Segundos transcurridos del rebote de apertura, si está en curso.
    pub bounce: Option<f32>,
    pub pressed: bool,
}

impl DockItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>, base_size: f32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            running: false,
            minimized: false,
            size: SpringIntegrator::new(base_size, MotionSpec::DOCK_MAGNIFY),
            bounce: None,
            pressed: false,
        }
    }

    /// Desplazamiento del rebote hacia fuera del dock (negativo = hacia arriba).
    pub fn bounce_offset(&self) -> f32 {
        let Some(t) = self.bounce else {
            return 0.0;
        };
        let segments = (BOUNCE_KEYS.len() - 1) as f32;
        let progress = (t / BOUNCE_SECS).clamp(0.0, 1.0) * segments;
        let index = (progress.floor() as usize).min(BOUNCE_KEYS.len() - 2);
        let local = progress - index as f32;
        // `ease: "easeOut"` en cada tramo.
        let eased = 1.0 - (1.0 - local).powi(3);
        BOUNCE_KEYS[index] + (BOUNCE_KEYS[index + 1] - BOUNCE_KEYS[index]) * eased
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
    /// Icono bajo el puntero: muestra su nombre (`.tip`).
    pub hover: Option<usize>,
}

impl DockState {
    pub fn new(mode: DockMode, items: Vec<(&str, &str)>) -> Self {
        Self::with_base(mode, items, 48.0)
    }

    pub fn with_base(mode: DockMode, items: Vec<(&str, &str)>, base_icon_px: f32) -> Self {
        Self {
            mode,
            magnify: mode == DockMode::Floating,
            base_icon_px,
            max_icon_px: (base_icon_px * MAGNIFY_FACTOR).round(),
            items: items
                .into_iter()
                .map(|(id, label)| DockItem::new(id, label, base_icon_px))
                .collect(),
            hover: None,
        }
    }

    /// Tamaño base del prototipo según el ancho de la salida:
    /// `max(30, min(48, floor((w - 120) / (n * 1.15))))`.
    pub fn base_for_output(output_w: f32, count: usize) -> f32 {
        ((output_w - 120.0) / (count.max(1) as f32 * 1.15))
            .floor()
            .clamp(30.0, 48.0)
    }

    /// Actualiza los tamaños objetivo según la posición del puntero en el eje principal del dock.
    pub fn set_pointer_axis(&mut self, pointer_pos: Option<f32>, reduced_motion: bool) {
        let stride = self.base_icon_px + DOCK_GAP;
        self.hover = pointer_pos.and_then(|pos| self.item_at(pos));
        for (idx, item) in self.items.iter_mut().enumerate() {
            let target = match pointer_pos {
                Some(pos) if self.magnify && !reduced_motion => {
                    let center = idx as f32 * stride + self.base_icon_px * 0.5;
                    let dist = (pos - center).abs();
                    let influence = (1.0 - dist / MAGNIFY_REACH).clamp(0.0, 1.0);
                    self.base_icon_px + (self.max_icon_px - self.base_icon_px) * influence
                }
                _ => self.base_icon_px,
            };
            item.size.set_target(target, reduced_motion);
        }
    }

    /// Empieza el rebote de apertura del icono `id`.
    pub fn bounce(&mut self, id: &str, reduced_motion: bool) {
        if reduced_motion {
            return;
        }
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.bounce = Some(0.0);
        }
    }

    /// Marca el icono pulsado (o ninguno al soltar). Devuelve si cambió.
    pub fn set_pressed(&mut self, index: Option<usize>) -> bool {
        let mut changed = false;
        for (i, item) in self.items.iter_mut().enumerate() {
            let pressed = Some(i) == index;
            changed |= item.pressed != pressed;
            item.pressed = pressed;
        }
        changed
    }

    pub fn tick(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        let mut active = false;
        for item in &mut self.items {
            if item.size.step(dt_secs, reduced_motion) {
                active = true;
            }
            if let Some(t) = item.bounce {
                let t = t + dt_secs;
                item.bounce = (t < BOUNCE_SECS && !reduced_motion).then_some(t);
                active = true;
            }
        }
        active
    }

    /// Índice del icono bajo `axis` (posición a lo largo del dock medida desde
    /// el borde interior del relleno, como en `set_pointer_axis`).
    pub fn item_at(&self, axis: f32) -> Option<usize> {
        let mut start = 0.0;
        for (index, item) in self.items.iter().enumerate() {
            let end = start + item.size.value;
            // La mitad del hueco a cada lado también cuenta para el icono.
            if axis >= start - DOCK_GAP * 0.5 && axis < end + DOCK_GAP * 0.5 {
                return Some(index);
            }
            start = end + DOCK_GAP;
        }
        None
    }

    /// Calcula el rectángulo contenedor del dock sobre una salida de tamaño `(output_w, output_h)`.
    pub fn container_rect(&self, output_w: f32, output_h: f32) -> Rect {
        let sum_sizes: f32 = self.items.iter().map(|i| i.size.value).sum();
        let gaps = (self.items.len().saturating_sub(1) as f32) * DOCK_GAP;
        let primary = sum_sizes + gaps + DOCK_PADDING * 2.0;
        let thickness = self.base_icon_px + DOCK_PADDING * 2.0;

        match self.mode {
            DockMode::Floating => Rect::new(
                (output_w - primary) * 0.5,
                output_h - thickness - DOCK_MARGIN,
                primary,
                thickness,
            ),
            DockMode::FullBar => Rect::new(0.0, output_h - thickness, output_w, thickness),
            DockMode::Lateral => Rect::new(
                DOCK_MARGIN,
                (output_h - primary) * 0.5,
                thickness,
                primary,
            ),
        }
    }

    /// Posición del puntero a lo largo del dock, medida como en `item_at`.
    pub fn axis(&self, output: (f32, f32), x: f32, y: f32) -> f32 {
        let r = self.container_rect(output.0, output.1);
        match self.mode {
            DockMode::Lateral => y - r.y - DOCK_PADDING,
            _ => x - r.x - DOCK_PADDING,
        }
    }

    /// Altura que ocupa el dock desde el borde inferior de la salida, con los
    /// iconos magnificados y la etiqueta: tamaño mínimo de su superficie.
    pub fn reach(&self) -> f32 {
        DOCK_MARGIN + DOCK_PADDING + self.max_icon_px + 12.0 + 30.0 - BOUNCE_KEYS[1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dock() -> DockState {
        DockState::new(
            DockMode::Floating,
            vec![("files", "Archivos"), ("settings", "Ajustes"), ("terminal", "Terminal")],
        )
    }

    #[test]
    fn dock_magnifies_under_pointer_and_disables_under_reduced_motion() {
        let mut dock = dock();
        dock.set_pointer_axis(Some(24.0), false);
        for _ in 0..90 {
            dock.tick(1.0 / 60.0, false);
        }
        // Justo debajo del puntero llega a `base * 1.65`.
        assert!((dock.items[0].size.value - 79.0).abs() < 0.5);
        assert!(dock.items[0].size.value > dock.items[2].size.value);
        assert_eq!(dock.hover, Some(0));

        // Con reduced-motion no se magnifica y vuelve de inmediato al tamaño base.
        dock.set_pointer_axis(Some(24.0), true);
        assert_eq!(dock.items[0].size.value, dock.base_icon_px);
    }

    #[test]
    fn icono_bajo_el_puntero() {
        let dock = dock();
        let step = dock.base_icon_px + DOCK_GAP;
        assert_eq!(dock.item_at(1.0), Some(0));
        assert_eq!(dock.item_at(step + 1.0), Some(1));
        assert_eq!(dock.item_at(2.0 * step + 1.0), Some(2));
        assert_eq!(dock.item_at(3.0 * step + 1.0), None);
        assert_eq!(dock.item_at(-20.0), None);
    }

    #[test]
    fn tamano_base_segun_la_salida() {
        assert_eq!(DockState::base_for_output(1920.0, 9), 48.0);
        assert_eq!(DockState::base_for_output(1366.0, 9), 48.0);
        assert_eq!(DockState::base_for_output(800.0, 9), 48.0);
        assert_eq!(DockState::base_for_output(400.0, 9), 30.0);
    }

    #[test]
    fn rebote_al_abrir_sube_y_vuelve() {
        let mut dock = dock();
        dock.bounce("terminal", false);
        let mut lowest: f32 = 0.0;
        for _ in 0..60 {
            dock.tick(1.0 / 60.0, false);
            lowest = lowest.min(dock.items[2].bounce_offset());
        }
        assert!(lowest < -15.0, "{lowest}");
        assert!(dock.items[2].bounce.is_none());
        assert_eq!(dock.items[2].bounce_offset(), 0.0);
        // Sin movimiento no hay rebote.
        dock.bounce("terminal", true);
        assert!(dock.items[2].bounce.is_none());
    }

    #[test]
    fn pulsacion_marca_un_solo_icono() {
        let mut dock = dock();
        assert!(dock.set_pressed(Some(1)));
        assert!(dock.items[1].pressed && !dock.items[0].pressed);
        assert!(!dock.set_pressed(Some(1)));
        assert!(dock.set_pressed(None));
        assert!(dock.items.iter().all(|i| !i.pressed));
    }
}
