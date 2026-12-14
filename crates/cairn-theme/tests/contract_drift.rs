//! Prueba de deriva del contrato visual: compara los tokens de `cairn-theme` contra
//! `brand.mjs`, `styles.css`, `tailwind.config.js`, `App.jsx`, `DynamicIsland.jsx`
//! y `docs/design/visual-contract.md`.

use std::path::PathBuf;

use cairn_theme::colors::{Accent, BRAND, CSS_NIGHT_BG, DEFAULT_TRANSPARENCY_PCT, ThemeMode, theme_vars};
use cairn_theme::motion::MotionSpec;
use cairn_theme::surfaces::{BREAKPOINTS, GLASS, ISLAND_GLASS, POPOVER_GLASS, RADII};
use cairn_theme::typography::TYPOGRAPHY;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("crates/cairn-theme debe vivir dentro del workspace")
        .to_path_buf()
}

fn read_repo_file(rel: &str) -> String {
    let path = repo_root().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("no se pudo leer {}: {err}", path.display()))
}

#[test]
fn brand_palette_matches_brand_mjs() {
    let brand_mjs = read_repo_file("cairn-desktop-src/cairn/src/brand.mjs");
    for (name, hex) in [
        ("night", BRAND.night.to_hex()),
        ("indigo", BRAND.indigo.to_hex()),
        ("lavender", BRAND.lavender.to_hex()),
        ("mist", BRAND.mist.to_hex()),
        ("sun", BRAND.sun.to_hex()),
    ] {
        let needle = format!("{name}: \"{hex}\"");
        assert!(
            brand_mjs.contains(&needle),
            "deriva detectada en brand.mjs: falta `{needle}`"
        );
    }
}

#[test]
fn styles_css_matches_surface_radii_blur_and_typography() {
    let css = read_repo_file("cairn-desktop-src/cairn/src/styles.css");

    assert!(css.contains(&format!("--night: {};", CSS_NIGHT_BG.to_hex())));
    assert!(css.contains(&format!("--font-display: \"{}\"", TYPOGRAPHY.display_family)));
    assert!(css.contains(&format!("--font-body: \"{}\"", TYPOGRAPHY.body_family)));
    assert!(css.contains(&format!("font-size: {}px;", TYPOGRAPHY.base_size_px as u32)));
    assert!(css.contains(&format!("line-height: {};", TYPOGRAPHY.base_line_height)));
    assert!(css.contains(&format!("--radius-window: {}px;", RADII.window_px as u32)));
    assert!(css.contains(&format!("--radius-card: {}px;", RADII.card_px as u32)));
    assert!(css.contains(&format!(
        "backdrop-filter: blur({}px) saturate({});",
        GLASS.blur_px as u32, GLASS.saturate
    )));
    assert!(css.contains(&format!(
        "backdrop-filter: blur({}px) saturate({});",
        POPOVER_GLASS.blur_px as u32, POPOVER_GLASS.saturate
    )));
    assert!(css.contains(&format!("border-radius: {}px;", RADII.popover_px as u32)));
    assert!(css.contains("prefers-reduced-motion: reduce"));
}

#[test]
fn tailwind_config_matches_container_breakpoints() {
    let tw = read_repo_file("cairn-desktop-src/cairn/tailwind.config.js");
    for (label, px) in [
        ("sm", BREAKPOINTS.sm),
        ("md", BREAKPOINTS.md),
        ("lg", BREAKPOINTS.lg),
        ("xl", BREAKPOINTS.xl),
    ] {
        let needle = format!("{label}: \"{px}px\"");
        assert!(
            tw.contains(&needle),
            "deriva detectada en tailwind.config.js: falta `{needle}`"
        );
    }
}

#[test]
fn app_jsx_matches_accents_and_theme_vars() {
    let app = read_repo_file("cairn-desktop-src/cairn/src/App.jsx");
    for accent in Accent::ALL {
        let needle = format!("id: \"{}\"", accent.id());
        assert!(app.contains(&needle), "falta acento `{needle}` en App.jsx");
        let color_needle = format!("color: \"{}\"", accent.rgb().to_hex());
        assert!(app.contains(&color_needle), "deriva de color `{color_needle}` en App.jsx");
    }

    let dark = theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
    let light = theme_vars(ThemeMode::Light, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, false);
    assert!(app.contains("0.94 - (p.transparency / 100) * 0.44"));
    assert!(app.contains(&format!("\"--text\": \"{}\"", dark.text.to_hex())));
    assert!(app.contains(&format!("\"--text\": \"{}\"", light.text.to_hex())));
    assert!(app.contains(&format!(
        "rgba({}, {}, {}, ${{alpha}})",
        dark.surface.r, dark.surface.g, dark.surface.b
    )));
    assert!(app.contains(&format!(
        "rgba({}, {}, {}, ${{alpha}})",
        light.surface.r, light.surface.g, light.surface.b
    )));
    assert!(app.contains(&format!(
        "mass: {}, stiffness: {}, damping: {}",
        MotionSpec::DOCK_MAGNIFY.mass,
        MotionSpec::DOCK_MAGNIFY.stiffness as u32,
        MotionSpec::DOCK_MAGNIFY.damping as u32
    )));
}

#[test]
fn dynamic_island_and_visual_contract_match_motion_tokens() {
    let island = read_repo_file("cairn-desktop-src/cairn/src/islands/DynamicIsland.jsx");
    let contract = read_repo_file("docs/design/visual-contract.md");

    assert!(island.contains(&format!(
        "blur({}px) saturate({})",
        ISLAND_GLASS.blur_px as u32, ISLAND_GLASS.saturate
    )));
    assert!(island.contains(&format!(
        "borderRadius: open ? {} : {}",
        RADII.island_open_px as u32, RADII.island_closed_px as u32
    )));
    assert!(island.contains(&format!(
        "stiffness: {}, damping: {}",
        MotionSpec::DYNAMIC_ISLAND.stiffness as u32, MotionSpec::DYNAMIC_ISLAND.damping as u32
    )));

    assert!(contract.contains("spring stiffness 600, damping 34"));
    assert!(contract.contains("spring 500 / 36"));
    assert!(contract.contains("spring 260 / 28"));
    assert!(contract.contains("spring 420 / 32"));
    assert!(contract.contains("spring 380 / 34"));
    assert!(contract.contains("mass .1, stiffness 170, damping 14"));
    assert!(contract.contains("280 ms; curva [.22,1,.36,1]"));
    assert!(contract.contains("16.67 ms por cuadro"));
}
