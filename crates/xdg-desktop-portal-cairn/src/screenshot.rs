//! `org.freedesktop.impl.portal.Screenshot`: captura de toda la pantalla.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use zbus::{ObjectPath, ObjectServer, OwnedVariant, Variant, interface};

use crate::dialog::{Dialogs, FAILED, OK, offload};
use crate::file_chooser::uri;
use crate::{Dict, app_name};

pub struct ScreenshotPortal {
    pub dialogs: Dialogs,
    pub program: PathBuf,
    pub home: PathBuf,
}

impl Default for ScreenshotPortal {
    fn default() -> Self {
        Self {
            dialogs: Dialogs::default(),
            program: "/usr/bin/cairn-screencast".into(),
            home: std::env::var_os("HOME").unwrap_or_default().into(),
        }
    }
}

/// `Captura.png`, `Captura 2.png`… en la carpeta de imágenes.
fn free_name(folder: &Path) -> PathBuf {
    (1u32..)
        .map(|n| folder.join(if n == 1 { "Captura.png".into() } else { format!("Captura {n}.png") }))
        .find(|p| !p.exists())
        .expect("queda algún número libre")
}

#[interface(name = "org.freedesktop.impl.portal.Screenshot")]
impl ScreenshotPortal {
    /// La 1: con la 2, el portal pide un permiso permanente en lugar de
    /// preguntar en cada captura.
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }

    async fn screenshot(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: ObjectPath<'_>,
        app_id: &str,
        _parent_window: &str,
        _options: Dict,
    ) -> (u32, Dict) {
        let body = format!("{} recibirá una imagen de todo lo que se ve ahora. También se guardará en Imágenes.", app_name(app_id));
        let args = [
            "ask", "--title", "Captura de pantalla", "--heading", "¿Permitir la captura de pantalla?",
            "--body", &body, "--icon", "Monitor",
        ]
        .map(OsString::from);
        let code = self.dialogs.run(server, handle, args.into()).await.code();
        if code != OK {
            return (code, Dict::new());
        }
        let folder = cairn_shell::user_dirs::get(&self.home, "XDG_PICTURES_DIR").unwrap_or_else(|| self.home.clone());
        let path = free_name(&folder);
        let (program, target) = (self.program.clone(), path.clone());
        let done = offload(move || Command::new(program).arg("--shot").arg(target).stdin(Stdio::null()).status()).await;
        match (done, OwnedVariant::try_from(Variant::from(uri(&path)))) {
            (Ok(status), Ok(address)) if status.success() => (OK, Dict::from([("uri".into(), address)])),
            _ => (FAILED, Dict::new()),
        }
    }
}
