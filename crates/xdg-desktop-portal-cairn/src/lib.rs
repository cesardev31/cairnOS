//! Backend `xdg-desktop-portal-cairn` sobre D-Bus (`zbus`).
//!
//! `xdg-desktop-portal` recibe las peticiones de las apps y las reenvía aquí,
//! en `/org/freedesktop/portal/desktop`:
//! - `FileChooser`: abrir y guardar con el selector de archivos del sistema;
//! - `AppChooser`: con qué app abrir un enlace o un archivo;
//! - `Access`: preguntas de permiso;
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
pub mod settings;

pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.cairn";
pub const OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";

use std::collections::HashMap;
use zbus::OwnedVariant;

/// Opciones y resultados `a{sv}`.
pub type Dict = HashMap<String, OwnedVariant>;

/// Valor de una opción con el tipo pedido; `None` si falta o es de otro tipo.
pub(crate) fn option<T: TryFrom<OwnedVariant>>(options: &Dict, key: &str) -> Option<T> {
    T::try_from(options.get(key)?.try_clone().ok()?).ok()
}

/// Nombre visible de la app que pide algo.
pub(crate) fn app_name(app_id: &str) -> String {
    let id = app_id.trim_end_matches(".desktop");
    cairn_shell::apps::catalog()
        .into_iter()
        .find(|a| a.desktop_id == id)
        .map_or_else(|| "Una aplicación".into(), |a| a.name)
}
