//! Composición de escena del prototipo vertical (ventana + dock + isla dinámica + banners).

use crate::i18n::tr;
use cairn_theme::colors::{
    Accent, DEFAULT_TRANSPARENCY_PCT, Rgba, ThemeMode, ThemeTokens, theme_vars,
};
use cairn_theme::surfaces::{GLASS, ISLAND_GLASS, RADII};

use crate::dock::{DockMode, DockState};
use crate::island::DynamicIslandState;
use crate::notifications::{BANNER_WIDTH_PX, NotificationCenter};
use crate::spaces::SpacesState;
use crate::window::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    Window,
    Dock,
    DynamicIsland,
    NotificationBanner,
}

/// Primitiva de superficie de vidrio lista para entregar al renderizador (GLES/tiny-skia/vello).
#[derive(Debug, Clone, PartialEq)]
pub struct GlassSurface {
    pub id: String,
    pub layer: LayerKind,
    pub rect: Rect,
    pub radius_px: f32,
    pub blur_px: f32,
    pub saturate: f32,
    pub fill: Rgba,
    pub border: Rgba,
}

/// Prototipo vertical completo del escritorio Cairn.
#[derive(Debug, Clone)]
pub struct DesktopShell {
    pub output_width: f32,
    pub output_height: f32,
    pub reduced_motion: bool,
    pub theme: ThemeTokens,
    pub spaces: SpacesState,
    pub dock: DockState,
    pub island: DynamicIslandState,
    pub notifications: NotificationCenter,
}

impl DesktopShell {
    pub fn new(output_width: f32, output_height: f32, reduced_motion: bool) -> Self {
        let theme = theme_vars(
            ThemeMode::Dark,
            Accent::Indigo,
            DEFAULT_TRANSPARENCY_PCT,
            true,
        );
        let mut spaces = SpacesState::new();
        spaces.open_window(
            "welcome",
            "Cairn — Bienvenida",
            Rect::new(
                (output_width - 960.0) * 0.5,
                (output_height - 640.0) * 0.5,
                960.0,
                640.0,
            ),
            reduced_motion,
        );
        let dock = DockState::with_base(
            DockMode::Floating,
            // Aplicaciones del sistema en el orden de `SYSTEM_APPS` del prototipo.
            vec![
                ("archivos", tr("Archivos")),
                ("navegador", tr("Navegador")),
                ("tienda", tr("Tienda")),
                ("fotos", tr("Fotos")),
                ("codigo", tr("Código")),
                ("terminal", tr("Terminal")),
                ("notas", tr("Notas")),
                ("calculadora", tr("Calculadora")),
                ("monitor", tr("Monitor")),
                ("ajustes", tr("Ajustes")),
            ],
            DockState::base_for_output(output_width, 10),
        );


        Self {
            output_width,
            output_height,
            reduced_motion,
            theme,
            spaces,
            dock,
            island: DynamicIslandState::new(),
            notifications: NotificationCenter::default(),
        }
    }

    pub fn work_area(&self) -> Rect {
        let top_reserved = 48.0;
        let bottom_reserved = match self.dock.mode {
            DockMode::Floating => 92.0,
            DockMode::FullBar => 70.0,
            DockMode::Lateral => 12.0,
        };
        let left_reserved = if self.dock.mode == DockMode::Lateral {
            92.0
        } else {
            0.0
        };
        Rect::new(
            left_reserved,
            top_reserved,
            (self.output_width - left_reserved).max(320.0),
            (self.output_height - top_reserved - bottom_reserved).max(240.0),
        )
    }

    pub fn tick(&mut self, dt_ms: u32) {
        let dt_secs = dt_ms as f32 / 1000.0;
        self.spaces.tick(dt_secs, self.reduced_motion);
        self.dock.tick(dt_secs, self.reduced_motion);
        self.island.tick(dt_secs, self.reduced_motion);
        self.notifications.tick(dt_ms, self.reduced_motion);
    }

    /// Genera la lista ordenada de superficies de vidrio del cuadro actual.
    pub fn build_surfaces(&self) -> Vec<GlassSurface> {
        let mut out = Vec::new();
        let area = self.work_area();

        for win in self.spaces.visible_windows() {
            let mut r = win.effective_rect(area);
            r.y += win.offset_y.value;
            out.push(GlassSurface {
                id: format!("window:{}", win.id),
                layer: LayerKind::Window,
                rect: r,
                radius_px: RADII.window_px,
                blur_px: GLASS.blur_px,
                saturate: GLASS.saturate,
                fill: self.theme.surface,
                border: self.theme.edge,
            });
        }

        out.push(GlassSurface {
            id: String::from("dock"),
            layer: LayerKind::Dock,
            rect: self
                .dock
                .container_rect(self.output_width, self.output_height),
            radius_px: RADII.popover_px,
            blur_px: GLASS.blur_px,
            saturate: GLASS.saturate,
            fill: self.theme.surface,
            border: self.theme.edge,
        });

        out.push(GlassSurface {
            id: String::from("dynamic-island"),
            layer: LayerKind::DynamicIsland,
            rect: self.island.rect(self.output_width),
            radius_px: self.island.radius.value,
            blur_px: ISLAND_GLASS.blur_px,
            saturate: ISLAND_GLASS.saturate,
            fill: Rgba::new(10, 12, 32, 0.88),
            border: Rgba::new(255, 255, 255, 0.14),
        });

        let mut banner_y = 52.0;
        for banner in &self.notifications.banners {
            out.push(GlassSurface {
                id: format!("banner:{}", banner.notification.id),
                layer: LayerKind::NotificationBanner,
                rect: Rect::new(
                    self.output_width - BANNER_WIDTH_PX - 12.0 + banner.offset_x.value,
                    banner_y,
                    BANNER_WIDTH_PX,
                    72.0,
                ),
                radius_px: RADII.popover_px,
                blur_px: GLASS.blur_px,
                saturate: GLASS.saturate,
                fill: self.theme.surface,
                border: self.theme.edge,
            });
            banner_y += 80.0;
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_prototype_emits_window_dock_island_and_banner() {
        let mut shell = DesktopShell::new(1920.0, 1080.0, false);
        shell.notifications.push(
            "system",
            "Actualización lista",
            "Sin reinicio pendiente",
            false,
        );
        shell.island.click_open(false);
        for _ in 0..60 {
            shell.tick(16);
        }
        let surfaces = shell.build_surfaces();
        assert_eq!(surfaces.len(), 4);
        assert_eq!(surfaces[0].layer, LayerKind::Window);
        assert_eq!(surfaces[1].layer, LayerKind::Dock);
        assert_eq!(surfaces[2].layer, LayerKind::DynamicIsland);
        assert_eq!(surfaces[3].layer, LayerKind::NotificationBanner);
    }
}
