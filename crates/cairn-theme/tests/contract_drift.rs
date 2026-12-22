//! Prueba de deriva: los tokens de `cairn-theme` deben coincidir con los valores
//! escritos en `docs/design/visual-contract.md`.

use cairn_theme::colors::{Accent, BRAND, CSS_NIGHT_BG, DEFAULT_TRANSPARENCY_PCT, ThemeMode, theme_vars};
use cairn_theme::motion::MotionSpec;
use cairn_theme::surfaces::{BREAKPOINTS, GLASS, ISLAND_GLASS, POPOVER_GLASS, RADII};
use cairn_theme::typography::TYPOGRAPHY;

/// El contrato usa coma o punto y el cero a la izquierda según la frase: se
/// compara siempre con el texto tal como está escrito.
fn assert_written(expected: &[String]) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/design/visual-contract.md");
    let contract = std::fs::read_to_string(path).expect("falta docs/design/visual-contract.md");
    for text in expected {
        assert!(contract.contains(text), "deriva: el contrato no dice `{text}`");
    }
}

#[test]
fn palette_and_accents() {
    assert_written(&[
        format!("night {}", BRAND.night.to_hex()),
        format!("indigo {}", BRAND.indigo.to_hex()),
        format!("lavender {}", BRAND.lavender.to_hex()),
        format!("mist {}", BRAND.mist.to_hex()),
        format!("sun {}", BRAND.sun.to_hex()),
        format!("Fondo CSS {}", CSS_NIGHT_BG.to_hex()),
    ]);
    assert_written(&Accent::ALL.map(|accent| format!("{} {}", accent.id(), accent.rgb().to_hex())));
}

#[test]
fn themes_and_transparency() {
    let dark = theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
    let light = theme_vars(ThemeMode::Light, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, false);
    assert_written(&[
        format!(
            "oscuro usa texto {} y superficies RGB {},{},{}",
            dark.text.to_hex(),
            dark.surface.r,
            dark.surface.g,
            dark.surface.b
        ),
        format!(
            "claro texto {} y superficies RGB {},{},{}",
            light.text.to_hex(),
            light.surface.r,
            light.surface.g,
            light.surface.b
        ),
        format!("Transparencia inicial {} → alpha {:.3}", DEFAULT_TRANSPARENCY_PCT, dark.surface.a),
    ]);
}

#[test]
fn surfaces_and_typography() {
    assert_written(&[
        format!("radio {} px", RADII.window_px),
        format!("tarjeta {} px", RADII.card_px),
        format!("popover {} px", RADII.popover_px),
        format!("radio {} → {}", RADII.island_closed_px, RADII.island_open_px),
        format!("Vidrio: blur {} px y saturación {}", GLASS.blur_px, GLASS.saturate),
        format!("popover: blur {} px", POPOVER_GLASS.blur_px),
        format!("Isla: blur {} px y saturación {}", ISLAND_GLASS.blur_px, ISLAND_GLASS.saturate),
        format!(
            "sm {} px, md {} px, lg {} px, xl {} px",
            BREAKPOINTS.sm, BREAKPOINTS.md, BREAKPOINTS.lg, BREAKPOINTS.xl
        ),
        format!("{} para títulos y {} para cuerpo", TYPOGRAPHY.display_family, TYPOGRAPHY.body_family),
        format!("tamaño base {} px, interlineado {}", TYPOGRAPHY.base_size_px, TYPOGRAPHY.base_line_height),
    ]);
}

#[test]
fn motion() {
    let dock = MotionSpec::DOCK_MAGNIFY;
    let island = MotionSpec::DYNAMIC_ISLAND;
    assert_written(&[
        format!("mass .1, stiffness {}, damping {}", dock.stiffness, dock.damping),
        format!("spring {} / {}; altura 34 → 214", island.stiffness, island.damping),
        "spring stiffness 600, damping 34".into(),
        "spring 500 / 36".into(),
        "spring 260 / 28".into(),
        "spring 420 / 32".into(),
        "280 ms; curva [.22,1,.36,1]".into(),
        "16.67 ms por cuadro".into(),
    ]);
    assert_eq!(dock.mass, 0.1);
}
