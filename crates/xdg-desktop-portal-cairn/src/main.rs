use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use cairn_settingsd::auth::{AuthPolicy, PeerIdentity};
use cairn_shell::notifications::NotificationCenter;
use xdg_desktop_portal_cairn::access::AccessPortal;
use xdg_desktop_portal_cairn::file_chooser::FileChooserPortal;
use xdg_desktop_portal_cairn::notification::NotificationPortal;
use xdg_desktop_portal_cairn::screenshot::ScreenshotPortal;
use xdg_desktop_portal_cairn::settings::{AppearanceState, SettingsPortal};
use xdg_desktop_portal_cairn::{BUS_NAME, OBJECT_PATH};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Uso: xdg-desktop-portal-cairn [--settingsd-socket <ruta>]\n\
             \n\
             Registra `{BUS_NAME}` en el bus D-Bus de sesión bajo `{OBJECT_PATH}`."
        );
        return ExitCode::SUCCESS;
    }

    let settingsd_socket = args
        .windows(2)
        .find(|w| w[0] == "--settingsd-socket")
        .map(|w| PathBuf::from(&w[1]));

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));

    let appearance = Arc::new(Mutex::new(AppearanceState::default()));
    let notifications = Arc::new(Mutex::new(NotificationCenter::default()));

    let res = zbus::block_on(async move {
        let _conn = zbus::connection::Builder::session()
            .name(BUS_NAME)
            .serve_at(OBJECT_PATH, SettingsPortal::new(appearance))
            .serve_at(OBJECT_PATH, FileChooserPortal::new(home))
            .serve_at(OBJECT_PATH, NotificationPortal::new(notifications, false))
            .serve_at(OBJECT_PATH, ScreenshotPortal)
            .serve_at(
                OBJECT_PATH,
                AccessPortal::new(
                    AuthPolicy::default(),
                    PeerIdentity::desktop_user(1000, 1000),
                    settingsd_socket,
                ),
            )
            .build()
            .await?;

        eprintln!("xdg-desktop-portal-cairn: activo en {BUS_NAME} ({OBJECT_PATH})");
        std::future::pending::<()>().await;
        Ok::<(), zbus::Error>(())
    });

    if let Err(err) = res {
        eprintln!("xdg-desktop-portal-cairn: error D-Bus: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
