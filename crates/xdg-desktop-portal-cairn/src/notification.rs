//! Interfaz `org.freedesktop.impl.portal.Notification` conectada a `cairn-shell::notifications`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cairn_shell::notifications::NotificationCenter;
use zbus::{Variant, interface};

pub struct NotificationPortal {
    pub center: Arc<Mutex<NotificationCenter>>,
    pub reduced_motion: bool,
    portal_ids: Mutex<HashMap<(String, String), u64>>,
}

impl NotificationPortal {
    pub fn new(center: Arc<Mutex<NotificationCenter>>, reduced_motion: bool) -> Self {
        Self {
            center,
            reduced_motion,
            portal_ids: Mutex::new(HashMap::new()),
        }
    }
}

#[interface(name = "org.freedesktop.impl.portal.Notification")]
impl NotificationPortal {
    fn add_notification(
        &self,
        app_id: &str,
        id: &str,
        notification: HashMap<String, Variant<'_>>,
    ) {
        let title = notification
            .get("title")
            .and_then(|v| v.downcast_ref::<&str>().ok())
            .unwrap_or("Notificación");
        let body = notification
            .get("body")
            .and_then(|v| v.downcast_ref::<&str>().ok())
            .unwrap_or("");

        let internal_id = {
            let mut center = self.center.lock().unwrap();
            center.push(app_id, title, body, self.reduced_motion)
        };
        self.portal_ids
            .lock()
            .unwrap()
            .insert((app_id.to_owned(), id.to_owned()), internal_id);
    }

    fn remove_notification(&self, app_id: &str, id: &str) {
        let removed = self
            .portal_ids
            .lock()
            .unwrap()
            .remove(&(app_id.to_owned(), id.to_owned()));
        if let Some(internal_id) = removed {
            self.center.lock().unwrap().dismiss_banner(internal_id);
        }
    }
}
