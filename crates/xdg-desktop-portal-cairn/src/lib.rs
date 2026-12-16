//! Backend `xdg-desktop-portal-cairn` sobre D-Bus (`zbus`).
//!
//! `xdg-desktop-portal` recibe las peticiones de las apps y las reenvía aquí,
//! en `/org/freedesktop/portal/desktop`:
//! - `FileChooser`: abrir y guardar con el selector de archivos del sistema;
//! - `AppChooser`: con qué app abrir un enlace o un archivo;
//! - `Access`: preguntas de permiso;
//! - `ScreenCast`: compartir la pantalla o una ventana por PipeWire;
//! - `Screenshot`: guardar una captura en Imágenes;
//! - `Notification`: avisos en la isla dinámica;
//! - `Settings`: tema, acento y movimiento elegidos en Ajustes.
//!
//! Las ventanas son de `cairn-dialog`, un proceso por petición: si la app
//! cancela o el diálogo falla, el portal sigue atendiendo a las demás.

pub mod access;
pub mod app_chooser;
pub mod dialog;
pub mod file_chooser;
pub mod notification;
pub mod screencast;
pub mod screenshot;
pub mod settings;

pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.cairn";
pub const OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";

use std::collections::HashMap;

use cairn_shell::apps::{AppEntry, catalog, dock_id_for};
use zbus::OwnedVariant;

/// Opciones y resultados `a{sv}`.
pub type Dict = HashMap<String, OwnedVariant>;

/// Valor de una opción con el tipo pedido; `None` si falta o es de otro tipo.
pub(crate) fn option<T: TryFrom<OwnedVariant>>(options: &Dict, key: &str) -> Option<T> {
    T::try_from(options.get(key)?.try_clone().ok()?).ok()
}

/// App que pide algo: su id en el escritorio y su nombre visible.
///
/// Brave se registra con el id de Chromium; si no hay un Chromium instalado con
/// entrada propia, es el navegador del sistema.
pub(crate) fn identify(app_id: &str, catalog: &[AppEntry]) -> Option<(String, String)> {
    let id = app_id.trim_end_matches(".desktop");
    let find = |id: &str| {
        let known = dock_id_for(id, catalog);
        catalog.iter().find(|a| a.id == known).map(|a| (a.desktop_id.clone(), a.name.clone()))
    };
    find(id).or_else(|| if id == "org.chromium.Chromium" { find("brave-browser") } else { None })
}

/// Nombre visible de la app que pide algo.
pub(crate) fn app_name(app_id: &str) -> String {
    identify(app_id, &catalog()).map_or_else(|| "Una aplicación".into(), |(_, name)| name)
}

/// Id con el que el escritorio encuentra el icono de la app.
pub(crate) fn desktop_entry(app_id: &str) -> String {
    identify(app_id, &catalog()).map_or_else(|| app_id.into(), |(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brave_is_recognised_by_its_portal_identity() {
        let browser = cairn_shell::apps::parse(
            "org.cairnos.Browser",
            "[Desktop Entry]\nType=Application\nName=Navegador\nExec=brave\nStartupWMClass=brave-browser\n",
            "es_CO",
        )
        .unwrap();
        let expected = Some(("org.cairnos.Browser".to_string(), "Navegador".to_string()));
        assert_eq!(identify("org.chromium.Chromium", std::slice::from_ref(&browser)), expected);
        assert_eq!(identify("", &[browser]), None);
    }
}
