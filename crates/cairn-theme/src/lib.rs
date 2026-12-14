//! Tokens del contrato visual de CairnOS.
//!
//! Fuente autoritativa: `cairn-desktop-src/cairn/src/{brand.mjs,styles.css,App.jsx}`,
//! `cairn-desktop-src/cairn/tailwind.config.js` y `docs/design/visual-contract.md`.

pub mod colors;
pub mod motion;
pub mod surfaces;
pub mod typography;

pub use colors::{Accent, BRAND, CSS_NIGHT_BG, DEFAULT_TRANSPARENCY_PCT, Rgb, Rgba, ThemeMode, ThemeTokens, theme_vars};
pub use motion::{CubicBezier, MotionSpec, SpringIntegrator, SpringSpec, TweenSpec};
pub use surfaces::{BREAKPOINTS, GLASS, POPOVER_GLASS, RADII, SHADOWS, ShadowSpec};
pub use typography::TYPOGRAPHY;
