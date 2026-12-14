//! Conexión cliente Wayland de capa (`wlr-layer-shell`, solo Linux).
//!
//! Registra dos superficies de capa desacopladas del compositor:
//! - `cairn-dock`: anclada al borde inferior (o izquierdo en modo lateral) con zona exclusiva.
//! - `cairn-island`: anclada arriba y centrada en la capa `Top`.

use wayland_client::Connection;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

use crate::dock::DockMode;
use crate::scene::DesktopShell;

/// Descriptor de una superficie `wlr-layer-shell` derivada del estado del shell.
#[derive(Debug, Clone, Copy)]
pub struct LayerSurfacePlan {
    pub namespace: &'static str,
    pub layer: Layer,
    pub anchor: Anchor,
    pub exclusive_zone: i32,
}

pub fn build_layer_plan(dock_mode: DockMode) -> [LayerSurfacePlan; 2] {
    let (dock_anchor, dock_zone) = match dock_mode {
        DockMode::Floating => (Anchor::Bottom, 82),
        DockMode::FullBar => (Anchor::Bottom | Anchor::Left | Anchor::Right, 70),
        DockMode::Lateral => (Anchor::Left, 82),
    };
    [
        LayerSurfacePlan {
            namespace: "cairn-dock",
            layer: Layer::Top,
            anchor: dock_anchor,
            exclusive_zone: dock_zone,
        },
        LayerSurfacePlan {
            namespace: "cairn-island",
            layer: Layer::Top,
            anchor: Anchor::Top,
            exclusive_zone: 0,
        },
    ]
}

/// Verifica la conexión al servidor Wayland (`WAYLAND_DISPLAY`) y prepara el plan de capas.
pub fn connect_and_inspect(shell: &DesktopShell) -> Result<[LayerSurfacePlan; 2], String> {
    let _conn = Connection::connect_to_env()
        .map_err(|err| format!("no se pudo conectar al compositor Wayland: {err}"))?;
    Ok(build_layer_plan(shell.dock.mode))
}
