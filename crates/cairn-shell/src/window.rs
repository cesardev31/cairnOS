//! Modelo de ventana del escritorio Cairn con animación de entrada y acoplamiento (snap).

use cairn_theme::motion::{MotionSpec, SpringIntegrator};

/// Rectángulo lógico en píxeles dentro del área del escritorio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
}

impl From<Rect> for crate::paint::Rect {
    fn from(r: Rect) -> Self {
        Self::new(r.x, r.y, r.w, r.h)
    }
}

/// Borde de acoplamiento de ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapEdge {
    Left,
    Right,
}

/// Estado de una ventana gestionada por el escritorio Cairn.
#[derive(Debug, Clone)]
pub struct ShellWindow {
    pub id: String,
    pub title: String,
    pub space_id: String,
    pub rect: Rect,
    pub minimized: bool,
    pub maximized: bool,
    pub snap: Option<SnapEdge>,
    pub z_order: u32,
    pub scale: SpringIntegrator,
    pub offset_y: SpringIntegrator,
}

impl ShellWindow {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        space_id: impl Into<String>,
        rect: Rect,
        z_order: u32,
        reduced_motion: bool,
    ) -> Self {
        let mut scale = SpringIntegrator::new(0.97, MotionSpec::WINDOW_ENTER);
        scale.set_target(1.0, reduced_motion);

        let mut offset_y = SpringIntegrator::new(12.0, MotionSpec::WINDOW_ENTER);
        offset_y.set_target(0.0, reduced_motion);

        Self {
            id: id.into(),
            title: title.into(),
            space_id: space_id.into(),
            rect,
            minimized: false,
            maximized: false,
            snap: None,
            z_order,
            scale,
            offset_y,
        }
    }

    pub fn tick(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        let a = self.scale.step(dt_secs, reduced_motion);
        let b = self.offset_y.step(dt_secs, reduced_motion);
        a || b
    }

    /// Calcula el rectángulo efectivo considerando maximizado o acoplamiento a mitades.
    pub fn effective_rect(&self, work_area: Rect) -> Rect {
        if self.maximized {
            return work_area;
        }
        match self.snap {
            Some(SnapEdge::Left) => Rect::new(
                work_area.x,
                work_area.y,
                work_area.w * 0.5,
                work_area.h,
            ),
            Some(SnapEdge::Right) => Rect::new(
                work_area.x + work_area.w * 0.5,
                work_area.y,
                work_area.w * 0.5,
                work_area.h,
            ),
            None => self.rect,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_enter_animation_respects_reduced_motion() {
        let area = Rect::new(0.0, 44.0, 1920.0, 960.0);
        let win = ShellWindow::new("welcome", "Bienvenida", "d1", Rect::new(200.0, 120.0, 960.0, 640.0), 1, true);
        assert_eq!(win.scale.value, 1.0);
        assert_eq!(win.offset_y.value, 0.0);

        let mut snapped = win.clone();
        snapped.snap = Some(SnapEdge::Left);
        assert_eq!(snapped.effective_rect(area), Rect::new(0.0, 44.0, 960.0, 960.0));
    }
}
