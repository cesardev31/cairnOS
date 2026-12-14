//! Popovers de la bandeja (`cairn-desktop-src/cairn/src/islands/TrayPopovers.jsx`).

use cairn_theme::surfaces::RADII;

pub const TRAY_MONITOR_WIDTH_PX: f32 = 270.0;
pub const TRAY_SYNC_WIDTH_PX: f32 = 270.0;
pub const TRAY_MEDIA_WIDTH_PX: f32 = 290.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTrayPopover {
    None,
    Monitor,
    Sync,
    Media,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayState {
    pub active: ActiveTrayPopover,
    pub cpu_pct: f32,
    pub mem_pct: f32,
    pub media_playing: bool,
    pub media_title: String,
    pub sync_busy: bool,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            active: ActiveTrayPopover::None,
            cpu_pct: 12.0,
            mem_pct: 34.0,
            media_playing: false,
            media_title: String::from("Sin reproducción"),
            sync_busy: false,
        }
    }
}

impl TrayState {
    pub fn toggle(&mut self, target: ActiveTrayPopover) {
        self.active = if self.active == target {
            ActiveTrayPopover::None
        } else {
            target
        };
    }

    pub fn active_width_px(&self) -> Option<f32> {
        match self.active {
            ActiveTrayPopover::None => None,
            ActiveTrayPopover::Monitor => Some(TRAY_MONITOR_WIDTH_PX),
            ActiveTrayPopover::Sync => Some(TRAY_SYNC_WIDTH_PX),
            ActiveTrayPopover::Media => Some(TRAY_MEDIA_WIDTH_PX),
        }
    }

    pub fn popover_radius_px(&self) -> f32 {
        RADII.popover_px
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_tray_popovers_with_contract_widths() {
        let mut tray = TrayState::default();
        assert_eq!(tray.active_width_px(), None);
        tray.toggle(ActiveTrayPopover::Media);
        assert_eq!(tray.active_width_px(), Some(290.0));
        assert_eq!(tray.popover_radius_px(), 22.0);
        tray.toggle(ActiveTrayPopover::Media);
        assert_eq!(tray.active_width_px(), None);
    }
}
