//! Tokens tipográficos extraídos de `styles.css` y `docs/design/visual-contract.md`.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypographyTokens {
    pub display_family: &'static str,
    pub body_family: &'static str,
    pub base_size_px: f32,
    pub base_line_height: f32,
    pub display_letter_spacing_em: f32,
}

pub const TYPOGRAPHY: TypographyTokens = TypographyTokens {
    display_family: "Bricolage Grotesque",
    body_family: "Onest",
    base_size_px: 14.0,
    base_line_height: 1.45,
    display_letter_spacing_em: -0.02,
};
