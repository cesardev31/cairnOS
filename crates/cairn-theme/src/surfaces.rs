//! Radios, vidrio (blur/saturación), sombras y puntos de corte de contenedor.

use crate::colors::Rgba;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Radii {
    pub window_px: f32,
    pub card_px: f32,
    pub popover_px: f32,
    pub button_px: f32,
    pub button_lg_px: f32,
    pub field_px: f32,
    pub island_closed_px: f32,
    pub island_open_px: f32,
}

pub const RADII: Radii = Radii {
    window_px: 26.0,
    card_px: 18.0,
    popover_px: 22.0,
    button_px: 13.0,
    button_lg_px: 16.0,
    field_px: 14.0,
    island_closed_px: 17.0,
    island_open_px: 28.0,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassSpec {
    pub blur_px: f32,
    pub saturate: f32,
}

/// Vidrio estándar (`.glass` en `styles.css`).
pub const GLASS: GlassSpec = GlassSpec {
    blur_px: 38.0,
    saturate: 1.9,
};

/// Vidrio de popovers (`.pop` en `styles.css`).
pub const POPOVER_GLASS: GlassSpec = GlassSpec {
    blur_px: 40.0,
    saturate: 1.9,
};

/// Vidrio de la isla dinámica (`DynamicIsland.jsx`).
pub const ISLAND_GLASS: GlassSpec = GlassSpec {
    blur_px: 22.0,
    saturate: 1.4,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowSpec {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Rgba,
    pub inset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadows {
    pub window_primary: ShadowSpec,
    pub window_secondary: ShadowSpec,
    pub popover: ShadowSpec,
    pub island: ShadowSpec,
    pub banner: ShadowSpec,
}

pub const SHADOWS: Shadows = Shadows {
    window_primary: ShadowSpec {
        offset_x: 0.0,
        offset_y: 44.0,
        blur: 90.0,
        spread: -34.0,
        color: Rgba::new(8, 10, 40, 0.70),
        inset: false,
    },
    window_secondary: ShadowSpec {
        offset_x: 0.0,
        offset_y: 10.0,
        blur: 26.0,
        spread: -12.0,
        color: Rgba::new(8, 10, 40, 0.35),
        inset: false,
    },
    popover: ShadowSpec {
        offset_x: 0.0,
        offset_y: 30.0,
        blur: 60.0,
        spread: -24.0,
        color: Rgba::new(8, 10, 40, 0.60),
        inset: false,
    },
    island: ShadowSpec {
        offset_x: 0.0,
        offset_y: 16.0,
        blur: 40.0,
        spread: -14.0,
        color: Rgba::new(0, 0, 0, 0.60),
        inset: false,
    },
    banner: ShadowSpec {
        offset_x: 0.0,
        offset_y: 18.0,
        blur: 40.0,
        spread: -16.0,
        color: Rgba::new(0, 0, 0, 0.50),
        inset: false,
    },
};

/// Puntos de corte de contenedor definidos en `tailwind.config.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breakpoints {
    pub sm: u32,
    pub md: u32,
    pub lg: u32,
    pub xl: u32,
}

pub const BREAKPOINTS: Breakpoints = Breakpoints {
    sm: 480,
    md: 768,
    lg: 1024,
    xl: 1500,
};
