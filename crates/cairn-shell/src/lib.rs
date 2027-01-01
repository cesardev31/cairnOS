//! Prototipo vertical del escritorio Cairn (`cairn-shell`).
//!
//! ## Decisión de arquitectura: cliente Wayland de capa (`wlr-layer-shell`)
//!
//! `cairn-shell` se diseña como un **cliente Wayland de capa (`wlr-layer-shell`)** separado de
//! `cairn-compositor`, en lugar de incrustar el dock, la isla dinámica y las notificaciones
//! dentro del proceso del compositor:
//!
//! 1. **Aislamiento de fallos**: un reinicio o actualización del shell no interrumpe la sesión
//!    Wayland ni cierra las aplicaciones del usuario.
//! 2. **Separación de responsabilidades**: el compositor gestiona DRM/KMS, entrada y `xdg-shell`;
//!    `cairn-shell` consume `cairn-theme` y posiciona sus superficies en capas (`Top` para la isla
//!    dinámica y avisos, `Top`/`Bottom` con zona exclusiva para el dock).
//! 3. **Portabilidad y pruebas**: toda la lógica de layout, animaciones con `reduced-motion`,
//!    espacios y notificaciones es portable y verificable con `cargo test` en macOS y Linux.

/// `app_id` de las ventanas de `cairn-dialog`.
pub const DIALOG_APP_ID: &str = "org.cairnos.Dialog";
/// Capa del modo consola.
pub const CONSOLE_LAYER: &str = "cairn-console";
/// Su portada: ocupa el sitio del fondo en la pantalla que se queda.
pub const CONSOLE_HOME_LAYER: &str = "cairn-console-home";

pub mod app_icons;
pub mod app_categories;
pub mod apps;
pub mod battery_alerts;
pub mod bluetooth;
pub mod mime;
pub mod media;
pub mod monitor;
pub mod user_dirs;
pub mod calc;
pub mod calculator;
pub mod text_edit;
pub mod notes_store;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod notes;
pub mod clipboard;
pub mod clock;
pub mod control_panel;
pub mod controls;
pub mod cursor_theme;
pub mod decoration;
pub mod desktop_render;
pub mod displays;
pub mod dock;
pub mod formats;
pub mod game_meter;
#[cfg(target_os = "linux")]
pub mod gamepad;
pub mod ghost;
pub mod greeter;
pub mod hotkeys;
pub mod i18n;
pub mod icon;
pub mod icon_theme;
pub mod island;
pub mod keyboards;
pub mod launch;
pub mod launcher;
pub mod lucide;
pub mod notifications;
pub mod paint;
pub mod pending_apps;
pub mod preferences;
pub mod previews;
pub mod recent;
pub mod scene;
pub mod settings_panel;
pub mod spaces;
pub mod spaces_panel;
pub mod window_overview;
pub mod switcher;
pub mod timezones;
pub mod topbar;
pub mod tray;
pub mod welcome;
pub mod wifi;
pub mod window;

#[cfg(all(target_os = "linux", feature = "fonts"))]
pub mod text;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod notify_server;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod thumbnails;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod snip;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod indicators;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod wayland;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod terminal;
pub mod terminal_close;

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod greeter_wayland;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod onboarding;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod onboarding_wayland;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod settings;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod settings_wayland;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod wallpaper;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod app_window;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod file_dialog;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod explorer;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod games;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod console;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod prompt;
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub mod store;

pub mod session_restore;
