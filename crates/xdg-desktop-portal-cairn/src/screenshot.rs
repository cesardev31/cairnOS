//! Interfaz `org.freedesktop.impl.portal.Screenshot` (stub documentado).
//!
//! La captura real del framebuffer y la selección de color requieren la integración
//! en Linux entre `cairn-compositor` (DRM/KMS / winit) y un flujo PipeWire de captura
//! de pantalla con consentimiento explícito del usuario. Hasta que esa ruta esté
//! conectada en Linux, ambos métodos devuelven respuesta `2` (no disponible) con una
//! explicación explícita en el diccionario de resultados.

use std::collections::HashMap;

use zbus::{ObjectPath, OwnedVariant, Variant, interface};

pub struct ScreenshotPortal;

#[interface(name = "org.freedesktop.impl.portal.Screenshot")]
impl ScreenshotPortal {
    fn screenshot(
        &self,
        _handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        _options: HashMap<String, Variant<'_>>,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        let mut out = HashMap::new();
        out.insert(
            String::from("reason"),
            OwnedVariant::try_from(Variant::from(
                "captura pendiente de integración Linux con cairn-compositor y PipeWire",
            ))
            .unwrap(),
        );
        (2, out)
    }

    fn pick_color(
        &self,
        _handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        _options: HashMap<String, Variant<'_>>,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        let mut out = HashMap::new();
        out.insert(
            String::from("reason"),
            OwnedVariant::try_from(Variant::from(
                "selector de color pendiente de integración Linux con cairn-compositor",
            ))
            .unwrap(),
        );
        (2, out)
    }
}
