//! Pruebas de integración D-Bus P2P sobre un par de sockets Unix reales (`UnixStream::pair`)
//! ejercitando las cinco interfaces del portal sin necesidad de `dbus-daemon` en macOS.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::thread;

use cairn_settingsd::auth::{AuthPolicy, PeerIdentity};
use cairn_settingsd::backends::BackendSet;
use cairn_settingsd::server::SettingsService;
use cairn_shell::notifications::NotificationCenter;
use cairn_theme::colors::{Accent, ThemeMode};
use xdg_desktop_portal_cairn::OBJECT_PATH;
use xdg_desktop_portal_cairn::access::AccessPortal;
use xdg_desktop_portal_cairn::file_chooser::FileChooserPortal;
use xdg_desktop_portal_cairn::notification::NotificationPortal;
use xdg_desktop_portal_cairn::screenshot::ScreenshotPortal;
use xdg_desktop_portal_cairn::settings::{AppearanceState, SettingsPortal};
use zbus::{ObjectPath, OwnedVariant, Variant};

#[test]
fn all_five_portal_interfaces_work_over_p2p_dbus() {
    let temp_dir = std::env::temp_dir().join(format!("cairn-portal-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::fs::write(temp_dir.join("informe.txt"), b"contenido cairn").unwrap();

    let settingsd_sock = temp_dir.join("settingsd.sock");
    let settingsd_sock_srv = settingsd_sock.clone();
    let settingsd_thread = thread::spawn(move || {
        let mut srv = SettingsService::new(AuthPolicy::default(), BackendSet::mock());
        srv.bind_and_serve(&settingsd_sock_srv, PeerIdentity::desktop_user(1000, 1000), Some(1))
            .expect("settingsd debe atender 1 conexión");
    });
    for _ in 0..50 {
        if settingsd_sock.exists() {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    }

    let appearance = Arc::new(Mutex::new(AppearanceState {
        mode: ThemeMode::Dark,
        accent: Accent::Indigo,
        reduced_motion: true,
        ..AppearanceState::default()
    }));
    let notifications = Arc::new(Mutex::new(NotificationCenter::default()));
    let notifications_check = notifications.clone();

    let (server_stream, client_stream) = UnixStream::pair().expect("debe crear par de sockets Unix");
    let guid = zbus::Guid::generate();

    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let server_dir = temp_dir.clone();
    let server_sock = settingsd_sock.clone();
    let server_handle = thread::spawn(move || {
        let _server_conn = zbus::block_on(async move {
            zbus::connection::Builder::unix_stream(server_stream)
                .server(guid)
                .p2p()
                .serve_at(OBJECT_PATH, SettingsPortal::new(appearance))
                .serve_at(OBJECT_PATH, FileChooserPortal::new(server_dir))
                .serve_at(OBJECT_PATH, NotificationPortal::new(notifications, true))
                .serve_at(OBJECT_PATH, ScreenshotPortal)
                .serve_at(
                    OBJECT_PATH,
                    AccessPortal::new(
                        AuthPolicy::default(),
                        PeerIdentity::desktop_user(1000, 1000),
                        Some(server_sock),
                    ),
                )
                .build()
                .await
                .expect("debe levantar conexión servidor P2P")
        });
        // Fuera de block_on, el hilo auxiliar de zruntime atiende las llamadas hasta done_rx.
        let _ = done_rx.recv();
    });

    zbus::block_on(async move {
        let client_conn = zbus::connection::Builder::unix_stream(client_stream)
            .p2p()
            .build()
            .await
            .expect("cliente P2P debe conectar");

        // 1. Settings: color-scheme=1 (oscuro), accent-color=(r,g,b) y reduced-motion=1
        let settings_proxy = zbus::Proxy::new(
            &client_conn,
            "org.freedesktop.impl.portal.desktop.cairn",
            OBJECT_PATH,
            "org.freedesktop.impl.portal.Settings",
        )
        .await
        .unwrap();

        let scheme: OwnedVariant = settings_proxy
            .call("ReadOne", &("org.freedesktop.appearance", "color-scheme"))
            .await
            .unwrap();
        assert_eq!(u32::try_from(scheme).unwrap(), 1);

        let reduced: OwnedVariant = settings_proxy
            .call("ReadOne", &("org.freedesktop.appearance", "reduced-motion"))
            .await
            .unwrap();
        assert_eq!(u32::try_from(reduced).unwrap(), 1);

        let all: HashMap<String, HashMap<String, OwnedVariant>> = settings_proxy
            .call("ReadAll", &(vec!["org.freedesktop.appearance", "org.cairn.theme"],))
            .await
            .unwrap();
        assert!(all.contains_key("org.freedesktop.appearance"));
        assert!(all.contains_key("org.cairn.theme"));

        // 2. FileChooser: OpenFile y SaveFile conectados a cairn-shell::files
        let fc_proxy = zbus::Proxy::new(
            &client_conn,
            "org.freedesktop.impl.portal.desktop.cairn",
            OBJECT_PATH,
            "org.freedesktop.impl.portal.FileChooser",
        )
        .await
        .unwrap();
        let req_handle = ObjectPath::try_from("/org/freedesktop/portal/desktop/request/1/fc").unwrap();
        let empty_opts: HashMap<&str, Variant<'_>> = HashMap::new();
        let (code, res): (u32, HashMap<String, OwnedVariant>) = fc_proxy
            .call("OpenFile", &(&req_handle, "org.cairn.Notes", "", "Abrir", &empty_opts))
            .await
            .unwrap();
        assert_eq!(code, 0);
        let uris: Vec<String> = res.get("uris").unwrap().try_clone().unwrap().try_into().unwrap();
        assert!(uris[0].ends_with("informe.txt"));

        let mut save_opts: HashMap<&str, Variant<'_>> = HashMap::new();
        save_opts.insert("current_name", Variant::from("salida.md"));
        let (save_code, save_res): (u32, HashMap<String, OwnedVariant>) = fc_proxy
            .call("SaveFile", &(&req_handle, "org.cairn.Notes", "", "Guardar", &save_opts))
            .await
            .unwrap();
        assert_eq!(save_code, 0);
        let save_uris: Vec<String> = save_res.get("uris").unwrap().try_clone().unwrap().try_into().unwrap();
        assert!(save_uris[0].ends_with("salida.md"));

        // 3. Notification: AddNotification y RemoveNotification conectados a NotificationCenter
        let notif_proxy = zbus::Proxy::new(
            &client_conn,
            "org.freedesktop.impl.portal.desktop.cairn",
            OBJECT_PATH,
            "org.freedesktop.impl.portal.Notification",
        )
        .await
        .unwrap();
        let mut payload: HashMap<&str, Variant<'_>> = HashMap::new();
        payload.insert("title", Variant::from("Descarga completa"));
        payload.insert("body", Variant::from("archivo.tar.xz listo"));
        let (): () = notif_proxy
            .call("AddNotification", &("org.cairn.Files", "dl-1", &payload))
            .await
            .unwrap();
        assert_eq!(notifications_check.lock().unwrap().banners.len(), 1);

        let (): () = notif_proxy
            .call("RemoveNotification", &("org.cairn.Files", "dl-1"))
            .await
            .unwrap();
        assert!(notifications_check.lock().unwrap().banners.is_empty());

        // 4. Screenshot: stub documentado devuelve código 2 con razón
        let shot_proxy = zbus::Proxy::new(
            &client_conn,
            "org.freedesktop.impl.portal.desktop.cairn",
            OBJECT_PATH,
            "org.freedesktop.impl.portal.Screenshot",
        )
        .await
        .unwrap();
        let (shot_code, shot_res): (u32, HashMap<String, OwnedVariant>) = shot_proxy
            .call("Screenshot", &(&req_handle, "org.cairn.Test", "", &empty_opts))
            .await
            .unwrap();
        assert_eq!(shot_code, 2);
        assert!(shot_res.contains_key("reason"));

        // 5. Access: conectado a AuthPolicy y cairn-settingsd
        let access_proxy = zbus::Proxy::new(
            &client_conn,
            "org.freedesktop.impl.portal.desktop.cairn",
            OBJECT_PATH,
            "org.freedesktop.impl.portal.Access",
        )
        .await
        .unwrap();
        let mut acc_opts: HashMap<&str, Variant<'_>> = HashMap::new();
        acc_opts.insert("resource", Variant::from("network"));
        let (acc_code, acc_res): (u32, HashMap<String, OwnedVariant>) = access_proxy
            .call(
                "AccessDialog",
                &(&req_handle, "org.cairn.Settings", "", "Red", "Permiso", "Gestionar Wi-Fi", &acc_opts),
            )
            .await
            .unwrap();
        assert_eq!(acc_code, 0);
        assert_eq!(bool::try_from(acc_res.get("granted").unwrap().try_clone().unwrap()).unwrap(), true);
        let settingsd_pong: String = acc_res.get("settingsd").unwrap().try_clone().unwrap().try_into().unwrap();
        assert_eq!(settingsd_pong, "pong");
    });

    let _ = done_tx.send(());
    server_handle.join().unwrap();
    settingsd_thread.join().unwrap();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn access_portal_denies_restricted_user_over_p2p_dbus() {
    let (server_stream, client_stream) = UnixStream::pair().unwrap();
    let guid = zbus::Guid::generate();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();

    let server_handle = thread::spawn(move || {
        let restricted = PeerIdentity {
            uid: 1001,
            gid: 1001,
            groups: vec![String::from("seat")],
        };
        let _conn = zbus::block_on(async move {
            zbus::connection::Builder::unix_stream(server_stream)
                .server(guid)
                .p2p()
                .serve_at(OBJECT_PATH, AccessPortal::new(AuthPolicy::default(), restricted, None))
                .build()
                .await
                .unwrap()
        });
        let _ = done_rx.recv();
    });

    zbus::block_on(async move {
        let client_conn = zbus::connection::Builder::unix_stream(client_stream)
            .p2p()
            .build()
            .await
            .unwrap();
        let proxy = zbus::Proxy::new(
            &client_conn,
            "org.freedesktop.impl.portal.desktop.cairn",
            OBJECT_PATH,
            "org.freedesktop.impl.portal.Access",
        )
        .await
        .unwrap();
        let req_handle = ObjectPath::try_from("/org/freedesktop/portal/desktop/request/2/acc").unwrap();
        let mut opts: HashMap<&str, Variant<'_>> = HashMap::new();
        opts.insert("resource", Variant::from("storage"));
        let (code, res): (u32, HashMap<String, OwnedVariant>) = proxy
            .call(
                "AccessDialog",
                &(&req_handle, "org.cairn.Guest", "", "Disco", "Montar", "Permiso", &opts),
            )
            .await
            .unwrap();
        assert_eq!(code, 2);
        assert_eq!(bool::try_from(res.get("granted").unwrap().try_clone().unwrap()).unwrap(), false);
    });

    let _ = done_tx.send(());
    server_handle.join().unwrap();
}
