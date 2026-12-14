//! Paleta de marca, acentos y cálculo de variables de tema claro/oscuro (`themeVars`).

/// Color RGB de 8 bits por canal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn with_alpha(self, a: f32) -> Rgba {
        Rgba {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// Color RGBA con canales de 8 bits y opacidad `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn to_f32_array(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a.clamp(0.0, 1.0),
        ]
    }
}

/// Paleta de marca extraída de `brand.mjs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrandPalette {
    pub night: Rgb,
    pub indigo: Rgb,
    pub lavender: Rgb,
    pub mist: Rgb,
    pub sun: Rgb,
}

pub const BRAND: BrandPalette = BrandPalette {
    night: Rgb::new(0x14, 0x16, 0x3f),    // #14163f
    indigo: Rgb::new(0x54, 0x57, 0xd6),   // #5457d6
    lavender: Rgb::new(0xb8, 0xbc, 0xff), // #b8bcff
    mist: Rgb::new(0xf4, 0xee, 0xfc),     // #f4eefc
    sun: Rgb::new(0xff, 0xb8, 0x77),      // #ffb877
};

/// Fondo CSS base (`--night` en `styles.css`).
pub const CSS_NIGHT_BG: Rgb = Rgb::new(0x0d, 0x0f, 0x26); // #0d0f26

/// Transparencia inicial del contrato visual (45 -> alpha 0.742).
pub const DEFAULT_TRANSPARENCY_PCT: u8 = 45;

/// Seis colores de acento definidos en `App.jsx` (`ACCENTS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Indigo,
    Violeta,
    Azul,
    Turquesa,
    Rosa,
    Cobre,
}

impl Accent {
    pub const ALL: [Self; 6] = [
        Self::Indigo,
        Self::Violeta,
        Self::Azul,
        Self::Turquesa,
        Self::Rosa,
        Self::Cobre,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Indigo => "indigo",
            Self::Violeta => "violeta",
            Self::Azul => "azul",
            Self::Turquesa => "turquesa",
            Self::Rosa => "rosa",
            Self::Cobre => "cobre",
        }
    }

    pub const fn rgb(self) -> Rgb {
        match self {
            Self::Indigo => Rgb::new(0x54, 0x57, 0xd6),   // #5457d6
            Self::Violeta => Rgb::new(0x7c, 0x4d, 0xdb),  // #7c4ddb
            Self::Azul => Rgb::new(0x2f, 0x6f, 0xe0),     // #2f6fe0
            Self::Turquesa => Rgb::new(0x0f, 0x8f, 0x8a), // #0f8f8a
            Self::Rosa => Rgb::new(0xd1, 0x40, 0x8a),     // #d1408a
            Self::Cobre => Rgb::new(0xc9, 0x60, 0x1a),    // #c9601a
        }
    }
}

/// Modo de apariencia del escritorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
    Auto,
}

/// Conjunto resuelto de tokens cromáticos equivalente a `themeVars(p, dark)` en `App.jsx`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeTokens {
    pub dark: bool,
    pub alpha: f32,
    pub accent: Rgb,
    pub accent_soft: Rgba,
    pub surface: Rgba,
    pub pop: Rgba,
    pub side: Rgba,
    pub menu: Rgba,
    pub hi: Rgba,
    pub text: Rgb,
    pub muted: Rgba,
    pub card: Rgba,
    pub card_hover: Rgba,
    pub line: Rgba,
    pub line_strong: Rgba,
    pub edge: Rgba,
    pub track: Rgba,
    pub pill: Rgba,
    pub accent_text: Rgb,
}

/// Fórmula exacta de opacidad de superficie: `alpha = 0.94 - (transparency / 100) * 0.44`.
pub fn surface_alpha(transparency_pct: u8) -> f32 {
    let clamped = transparency_pct.min(100) as f32;
    0.94 - (clamped / 100.0) * 0.44
}

fn mix_rgb(a: Rgb, b: Rgb, weight_a: f32) -> Rgb {
    let wb = 1.0 - weight_a;
    Rgb::new(
        (a.r as f32 * weight_a + b.r as f32 * wb).round() as u8,
        (a.g as f32 * weight_a + b.g as f32 * wb).round() as u8,
        (a.b as f32 * weight_a + b.b as f32 * wb).round() as u8,
    )
}

/// Calcula los tokens de color según modo, acento y transparencia (`0..=100`).
pub fn theme_vars(mode: ThemeMode, accent: Accent, transparency_pct: u8, system_dark: bool) -> ThemeTokens {
    let dark = match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => system_dark,
    };
    let alpha = surface_alpha(transparency_pct);
    let accent_rgb = accent.rgb();
    let white = Rgb::new(255, 255, 255);
    let black = Rgb::new(0, 0, 0);

    if dark {
        ThemeTokens {
            dark: true,
            alpha,
            accent: accent_rgb,
            accent_soft: accent_rgb.with_alpha(0.24),
            surface: Rgba::new(22, 24, 54, alpha),
            pop: Rgba::new(26, 28, 62, (alpha - 0.04).max(0.5)),
            side: Rgba::new(12, 14, 36, (alpha * 0.4).min(0.5)),
            menu: Rgba::new(30, 32, 66, 0.98),
            hi: Rgba::new(255, 255, 255, 0.22),
            text: Rgb::new(0xee, 0xf0, 0xff), // #eef0ff
            muted: Rgba::new(228, 230, 255, 0.66),
            card: Rgba::new(255, 255, 255, 0.06),
            card_hover: Rgba::new(255, 255, 255, 0.11),
            line: Rgba::new(255, 255, 255, 0.11),
            line_strong: Rgba::new(255, 255, 255, 0.28),
            edge: Rgba::new(255, 255, 255, 0.14),
            track: Rgba::new(255, 255, 255, 0.13),
            pill: Rgba::new(255, 255, 255, 0.16),
            accent_text: mix_rgb(accent_rgb, white, 0.45),
        }
    } else {
        ThemeTokens {
            dark: false,
            alpha,
            accent: accent_rgb,
            accent_soft: accent_rgb.with_alpha(0.13),
            surface: Rgba::new(250, 250, 255, alpha),
            pop: Rgba::new(248, 248, 255, (alpha - 0.04).max(0.5)),
            side: Rgba::new(232, 232, 252, (alpha * 0.5).min(0.6)),
            menu: Rgba::new(255, 255, 255, 0.98),
            hi: Rgba::new(255, 255, 255, 0.95),
            text: Rgb::new(0x1a, 0x1c, 0x3d), // #1a1c3d
            muted: Rgba::new(26, 28, 61, 0.68),
            card: Rgba::new(255, 255, 255, 0.62),
            card_hover: Rgba::new(255, 255, 255, 0.92),
            line: Rgba::new(40, 44, 110, 0.12),
            line_strong: Rgba::new(40, 44, 110, 0.30),
            edge: Rgba::new(255, 255, 255, 0.70),
            track: Rgba::new(40, 44, 110, 0.12),
            pill: Rgba::new(255, 255, 255, 1.0),
            accent_text: mix_rgb(accent_rgb, black, 0.82),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparency_formula_matches_visual_contract() {
        let alpha = surface_alpha(DEFAULT_TRANSPARENCY_PCT);
        assert!((alpha - 0.742).abs() < 1e-4, "alpha esperado 0.742, obtenido {alpha}");
        assert!((surface_alpha(0) - 0.94).abs() < 1e-4);
        assert!((surface_alpha(100) - 0.50).abs() < 1e-4);
    }

    #[test]
    fn dark_and_light_surface_colors_match_contract() {
        let dark = theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
        assert_eq!(dark.text.to_hex(), "#eef0ff");
        assert_eq!((dark.surface.r, dark.surface.g, dark.surface.b), (22, 24, 54));

        let light = theme_vars(ThemeMode::Light, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, false);
        assert_eq!(light.text.to_hex(), "#1a1c3d");
        assert_eq!((light.surface.r, light.surface.g, light.surface.b), (250, 250, 255));
    }
}
