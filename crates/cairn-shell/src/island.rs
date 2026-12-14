//! Modelo de la Isla Dinámica (`cairn-desktop-src/cairn/src/islands/DynamicIsland.jsx`).

use cairn_theme::motion::{MotionSpec, SpringIntegrator};
use cairn_theme::surfaces::RADII;

use crate::window::Rect;

pub const ISLAND_CLOSED_HEIGHT: f32 = 34.0;
pub const ISLAND_OPEN_HEIGHT: f32 = 214.0;
pub const ISLAND_OPEN_WIDTH: f32 = 448.0;
pub const ISLAND_IDLE_WIDTH: f32 = 190.0;
pub const ISLAND_ACTIVITY_WIDTH: f32 = 276.0;
pub const ISLAND_TOP_MARGIN: f32 = 7.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandTab {
    Ahora,
    Timer,
    Bandeja,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IslandMode {
    Idle,
    Media { title: String, playing: bool },
    Timer { left_secs: u32, total_secs: u32, done: bool },
    Flash { text: String },
}

/// Estado completo de la isla dinámica con resortes `380 / 34` y soporte `reduced-motion`.
#[derive(Debug, Clone)]
pub struct DynamicIslandState {
    pub hover: bool,
    pub pinned: bool,
    pub suppressed: bool,
    pub tab: IslandTab,
    pub mode: IslandMode,
    pub width: SpringIntegrator,
    pub height: SpringIntegrator,
    pub radius: SpringIntegrator,
}

impl Default for DynamicIslandState {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicIslandState {
    pub fn new() -> Self {
        Self {
            hover: false,
            pinned: false,
            suppressed: false,
            tab: IslandTab::Ahora,
            mode: IslandMode::Idle,
            width: SpringIntegrator::new(ISLAND_IDLE_WIDTH, MotionSpec::DYNAMIC_ISLAND),
            height: SpringIntegrator::new(ISLAND_CLOSED_HEIGHT, MotionSpec::DYNAMIC_ISLAND),
            radius: SpringIntegrator::new(RADII.island_closed_px, MotionSpec::DYNAMIC_ISLAND),
        }
    }

    pub fn is_open(&self) -> bool {
        (self.hover || self.pinned) && !self.suppressed
    }

    /// Ancho objetivo exacto de `DynamicIsland.jsx`:
    /// `open ? 448 : idle ? 190 : flash ? min(360, 96 + len * 7.4) : 276`.
    pub fn target_width(&self) -> f32 {
        if self.is_open() {
            return ISLAND_OPEN_WIDTH;
        }
        match &self.mode {
            IslandMode::Idle => ISLAND_IDLE_WIDTH,
            IslandMode::Flash { text } => (96.0 + (text.chars().count() as f32) * 7.4).min(360.0),
            IslandMode::Media { .. } | IslandMode::Timer { .. } => ISLAND_ACTIVITY_WIDTH,
        }
    }

    fn sync_targets(&mut self, reduced_motion: bool) {
        let open = self.is_open();
        self.width.set_target(self.target_width(), reduced_motion);
        self.height.set_target(
            if open { ISLAND_OPEN_HEIGHT } else { ISLAND_CLOSED_HEIGHT },
            reduced_motion,
        );
        self.radius.set_target(
            if open { RADII.island_open_px } else { RADII.island_closed_px },
            reduced_motion,
        );
    }

    pub fn set_mode(&mut self, mode: IslandMode, reduced_motion: bool) {
        if matches!(mode, IslandMode::Timer { done: true, .. }) {
            self.tab = IslandTab::Timer;
        }
        self.mode = mode;
        self.sync_targets(reduced_motion);
    }

    pub fn click_open(&mut self, reduced_motion: bool) {
        if !self.is_open() && !self.suppressed {
            self.pinned = true;
            self.hover = true;
            self.sync_targets(reduced_motion);
        }
    }

    pub fn escape_close(&mut self, reduced_motion: bool) {
        self.pinned = false;
        self.hover = false;
        self.sync_targets(reduced_motion);
    }

    pub fn set_suppressed(&mut self, suppressed: bool, reduced_motion: bool) {
        self.suppressed = suppressed;
        if suppressed {
            self.pinned = false;
            self.hover = false;
        }
        self.sync_targets(reduced_motion);
    }

    pub fn tick(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        let a = self.width.step(dt_secs, reduced_motion);
        let b = self.height.step(dt_secs, reduced_motion);
        let c = self.radius.step(dt_secs, reduced_motion);
        a || b || c
    }

    /// Rectángulo centrado en la parte superior de la pantalla (`top = 7`).
    pub fn rect(&self, output_w: f32) -> Rect {
        Rect::new(
            (output_w - self.width.value) * 0.5,
            ISLAND_TOP_MARGIN,
            self.width.value,
            self.height.value,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_expands_and_collapses_matching_jsx_geometry() {
        let mut island = DynamicIslandState::new();
        assert_eq!(island.target_width(), 190.0);
        assert_eq!(island.height.value, 34.0);

        island.set_mode(
            IslandMode::Flash {
                text: String::from("Wi-Fi conectado"),
            },
            false,
        );
        assert!((island.target_width() - (96.0 + 15.0 * 7.4)).abs() < 1e-4);

        island.click_open(false);
        assert!(island.is_open());
        assert_eq!(island.target_width(), 448.0);
        for _ in 0..120 {
            island.tick(1.0 / 60.0, false);
        }
        assert!((island.height.value - 214.0).abs() < 0.5);
        assert!((island.radius.value - 28.0).abs() < 0.5);

        // Reduced motion salta de inmediato al cerrar.
        island.escape_close(true);
        assert!(!island.is_open());
        assert_eq!(island.height.value, 34.0);
        assert_eq!(island.radius.value, 17.0);
    }

    #[test]
    fn timer_done_switches_tab_to_timer() {
        let mut island = DynamicIslandState::new();
        island.set_mode(
            IslandMode::Timer {
                left_secs: 0,
                total_secs: 300,
                done: true,
            },
            true,
        );
        assert_eq!(island.tab, IslandTab::Timer);
    }
}
