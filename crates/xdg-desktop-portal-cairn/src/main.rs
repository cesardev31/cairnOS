use std::path::PathBuf;
use std::process::ExitCode;

use xdg_desktop_portal_cairn::access::AccessPortal;
use xdg_desktop_portal_cairn::app_chooser::AppChooserPortal;
use xdg_desktop_portal_cairn::dialog::Dialogs;
use xdg_desktop_portal_cairn::file_chooser::FileChooserPortal;
use xdg_desktop_portal_cairn::notification::NotificationPortal;
use xdg_desktop_portal_cairn::screencast::ScreenCastPortal;
use xdg_desktop_portal_cairn::screenshot::ScreenshotPortal;
use xdg_desktop_portal_cairn::settings::SettingsPortal;
use xdg_desktop_portal_cairn::{BUS_NAME, OBJECT_PATH};

fn main() -> ExitCode {
    if std::env::args().any(|a| a == "-h" || a == "--help") {
        println!("Uso: xdg-desktop-portal-cairn\n\nAtiende `{BUS_NAME}` en el bus de sesión. Lo arranca D-Bus.");
        return ExitCode::SUCCESS;
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_default();
    let dialogs = Dialogs::default();
    let settings = SettingsPortal::default();
    let notifications = NotificationPortal::default();
    let casts = ScreenCastPortal::new(dialogs.clone());
    let connection = zbus::block_on(async {
        zbus::connection::Builder::session()
            .serve_at(OBJECT_PATH, settings.clone())
            .serve_at(OBJECT_PATH, notifications.clone())
            .serve_at(OBJECT_PATH, FileChooserPortal { dialogs: dialogs.clone() })
            .serve_at(OBJECT_PATH, AccessPortal { dialogs: dialogs.clone() })
            .serve_at(OBJECT_PATH, casts.clone())
            .serve_at(OBJECT_PATH, ScreenshotPortal { dialogs: dialogs.clone(), ..Default::default() })
            .serve_at(OBJECT_PATH, AppChooserPortal { dialogs, defaults: config.join("mimeapps.list") })
            .name(BUS_NAME)
            .build()
            .await
    });
    let connection = match connection {
        Ok(c) => c,
        Err(e) => {
            eprintln!("xdg-desktop-portal-cairn: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = settings.watch(&connection) {
        eprintln!("xdg-desktop-portal-cairn: los cambios de Ajustes no se anunciarán: {e}");
    }
    if let Err(e) = notifications.watch(&connection) {
        eprintln!("xdg-desktop-portal-cairn: los clics en avisos no se devolverán: {e}");
    }
    if let Err(e) = casts.watch(&connection) {
        eprintln!("xdg-desktop-portal-cairn: no se podrá dejar de compartir desde el aviso: {e}");
    }
    // Termina cuando se cierra el bus de la sesión.
    zbus::block_on(connection.closed());
    ExitCode::SUCCESS
}
