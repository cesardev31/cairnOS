//! `org.freedesktop.impl.portal.Access`: pregunta a la persona si permite algo.

use std::ffi::OsString;

use zbus::{ObjectPath, ObjectServer, interface};

use crate::dialog::{Dialogs, plain_label};
use crate::{Dict, app_name, option};

pub struct AccessPortal {
    pub dialogs: Dialogs,
}

/// Glifo según el icono simbólico que sugiere el portal.
fn glyph(icon: &str) -> &'static str {
    match icon {
        i if i.contains("camera") => "Aperture",
        i if i.contains("microphone") || i.contains("audio") => "AudioLines",
        i if i.contains("location") || i.contains("mark-location") => "MapPin",
        i if i.contains("screen") || i.contains("display") || i.contains("desktop") => "Monitor",
        i if i.contains("usb") || i.contains("drive") => "Usb",
        i if i.contains("keyboard") || i.contains("input") => "Keyboard",
        _ => "ShieldCheck",
    }
}

#[interface(name = "org.freedesktop.impl.portal.Access")]
impl AccessPortal {
    #[allow(clippy::too_many_arguments)]
    async fn access_dialog(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: ObjectPath<'_>,
        app_id: &str,
        _parent_window: &str,
        title: &str,
        subtitle: &str,
        body: &str,
        options: Dict,
    ) -> (u32, Dict) {
        let icon: String = option(&options, "icon").unwrap_or_default();
        let text = [subtitle, body].iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        let mut args: Vec<OsString> = vec!["ask".into(), "--title".into(), app_name(app_id).into()];
        args.extend(["--heading".into(), title.into(), "--body".into(), text.into(), "--icon".into(), glyph(&icon).into()]);
        for (key, flag) in [("grant_label", "--accept"), ("deny_label", "--deny")] {
            if let Some(label) = option::<String>(&options, key).filter(|l| !l.is_empty()) {
                args.extend([flag.into(), plain_label(&label).into()]);
            }
        }
        (self.dialogs.run(server, handle, args).await.code(), Dict::new())
    }
}
