//! `org.freedesktop.impl.portal.Notification`: reenvía los avisos al servidor
//! de notificaciones del escritorio y devuelve los clics a la app.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use zbus::{Connection, ObjectPath, OwnedVariant, Variant, interface};

use crate::{Dict, OBJECT_PATH, app_name, desktop_entry, option};

pub(crate) const NAME: &str = "org.freedesktop.Notifications";
pub(crate) const PATH: &str = "/org/freedesktop/Notifications";

/// Un aviso mostrado y lo que la app espera al pulsarlo.
struct Shown {
    app: String,
    id: String,
    action: String,
    target: Option<OwnedVariant>,
}

#[derive(Clone, Default)]
pub struct NotificationPortal {
    /// Por identificador del servidor.
    shown: Arc<Mutex<HashMap<u32, Shown>>>,
}

impl NotificationPortal {
    fn server_id(&self, app: &str, id: &str) -> Option<u32> {
        self.shown.lock().ok()?.iter().find(|(_, s)| s.app == app && s.id == id).map(|(n, _)| *n)
    }

    async fn send(&self, connection: &Connection, app: &str, id: &str, data: &Dict) -> zbus::Result<u32> {
        let title: String = option(data, "title").unwrap_or_default();
        let body: String = option(data, "body").or_else(|| option(data, "markup-body")).unwrap_or_default();
        let hints: HashMap<&str, Variant<'_>> = HashMap::from([("desktop-entry", Variant::from(desktop_entry(app)))]);
        let replaces = self.server_id(app, id).unwrap_or(0);
        let reply = connection
            .call_method(
                Some(NAME),
                PATH,
                Some(NAME),
                "Notify",
                &(app_name(app), replaces, "", title, body, vec!["default", ""], hints, -1i32),
            )
            .await?;
        reply.body().deserialize()
    }

    /// Atiende los clics del escritorio mientras viva la conexión.
    pub fn watch(&self, connection: &Connection) -> zbus::Result<()> {
        let portal = self.clone();
        let connection = connection.clone();
        let (clicks, closed) = zbus::block_on(async {
            let proxy = zbus::Proxy::new(&connection, NAME, PATH, NAME).await?;
            Ok::<_, zbus::Error>((proxy.receive_signal("ActionInvoked").await?, proxy.receive_signal("NotificationClosed").await?))
        })?;
        let shown = portal.shown.clone();
        std::thread::spawn(move || {
            for message in Blocking(clicks) {
                let Ok((number, _)) = message.body().deserialize::<(u32, String)>() else { continue };
                let Some(s) = shown.lock().ok().and_then(|mut s| s.remove(&number)) else { continue };
                let target: Vec<OwnedVariant> = s.target.into_iter().collect();
                let sent = zbus::block_on(connection.emit_signal(
                    None::<()>,
                    OBJECT_PATH,
                    "org.freedesktop.impl.portal.Notification",
                    "ActionInvoked",
                    &(s.app, s.id, s.action, target),
                ));
                if let Err(e) = sent {
                    eprintln!("xdg-desktop-portal-cairn: ActionInvoked: {e}");
                }
            }
        });
        std::thread::spawn(move || {
            for message in Blocking(closed) {
                if let Ok((number, _)) = message.body().deserialize::<(u32, u32)>()
                    && let Ok(mut shown) = portal.shown.lock()
                {
                    shown.remove(&number);
                }
            }
        });
        Ok(())
    }
}

/// Recorre un flujo de señales desde un hilo propio.
pub(crate) struct Blocking<'a>(pub zbus::proxy::SignalStream<'a>);

impl Iterator for Blocking<'_> {
    type Item = zbus::Message;
    fn next(&mut self) -> Option<Self::Item> {
        use zbus::export::futures_core::Stream;
        zbus::block_on(std::future::poll_fn(|cx| std::pin::Pin::new(&mut self.0).poll_next(cx)))
    }
}

#[interface(name = "org.freedesktop.impl.portal.Notification")]
impl NotificationPortal {
    #[zbus(property)]
    fn version(&self) -> u32 {
        1
    }

    async fn add_notification(
        &self,
        #[zbus(connection)] connection: &Connection,
        app_id: &str,
        id: &str,
        notification: Dict,
    ) {
        match self.send(connection, app_id, id, &notification).await {
            Ok(number) => {
                if let Ok(mut shown) = self.shown.lock() {
                    shown.insert(
                        number,
                        Shown {
                            app: app_id.into(),
                            id: id.into(),
                            action: option(&notification, "default-action").unwrap_or_default(),
                            target: notification.get("default-action-target").and_then(|v| v.try_clone().ok()),
                        },
                    );
                }
            }
            Err(e) => eprintln!("xdg-desktop-portal-cairn: aviso de {app_id}: {e}"),
        }
    }

    async fn remove_notification(&self, #[zbus(connection)] connection: &Connection, app_id: &str, id: &str) {
        let Some(number) = self.server_id(app_id, id) else { return };
        if let Ok(mut shown) = self.shown.lock() {
            shown.remove(&number);
        }
        let path = ObjectPath::try_from(PATH).expect("ruta fija");
        if let Err(e) = connection.call_method(Some(NAME), path, Some(NAME), "CloseNotification", &(number,)).await {
            eprintln!("xdg-desktop-portal-cairn: cerrar aviso: {e}");
        }
    }
}
