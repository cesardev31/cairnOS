//! Backend `xdg-desktop-portal-cairn` sobre D-Bus (`zbus`).
//!
//! Expone en `/org/freedesktop/portal/desktop` las interfaces:
//! - `org.freedesktop.impl.portal.Settings` (tokens de `cairn-theme`)
//! - `org.freedesktop.impl.portal.FileChooser` (conectado a `cairn-shell::files`)
//! - `org.freedesktop.impl.portal.Notification` (conectado a `cairn-shell::notifications`)
//! - `org.freedesktop.impl.portal.Screenshot` (stub documentado hasta captura PipeWire/KMS)
//! - `org.freedesktop.impl.portal.Access` (autorización explícita vía `cairn-settingsd::auth`)

pub mod access;
pub mod file_chooser;
pub mod notification;
pub mod screenshot;
pub mod settings;

pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.cairn";
pub const OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
