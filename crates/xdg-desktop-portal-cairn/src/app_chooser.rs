//! `org.freedesktop.impl.portal.AppChooser`: con qué app abrir algo.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cairn_shell::mime;
use zbus::{ObjectPath, ObjectServer, OwnedVariant, Variant, interface};

use crate::dialog::{Dialogs, FAILED, Outcome};
use crate::{Dict, option};

pub struct AppChooserPortal {
    pub dialogs: Dialogs,
    /// `mimeapps.list` del usuario, donde se guarda «Usar siempre».
    pub defaults: PathBuf,
}

fn chosen(id: &str) -> Dict {
    OwnedVariant::try_from(Variant::from(id)).map(|v| Dict::from([("choice".into(), v)])).unwrap_or_default()
}

#[interface(name = "org.freedesktop.impl.portal.AppChooser")]
impl AppChooserPortal {
    #[zbus(property)]
    fn version(&self) -> u32 {
        1
    }

    async fn choose_application(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        choices: Vec<String>,
        options: Dict,
    ) -> (u32, Dict) {
        let kind: String = option(&options, "content_type").unwrap_or_default();
        // Lo que se eligió con «Usar siempre» no se vuelve a preguntar.
        if let Some(id) = mime::default_in(&self.defaults, &kind).filter(|id| choices.contains(id)) {
            return (crate::dialog::OK, chosen(&id));
        }
        let uri: String = option(&options, "uri").unwrap_or_default();
        let what = option::<String>(&options, "filename").unwrap_or_else(|| {
            if uri.starts_with("file://") {
                uri.rsplit('/').next().unwrap_or_default().to_string()
            } else {
                uri.clone()
            }
        });
        let mut args: Vec<OsString> = [
            "ask", "--title", "Abrir con", "--heading", "¿Con qué quieres abrirlo?", "--body", &what,
            "--icon", "ExternalLink", "--accept", "Abrir", "--deny", "Cancelar",
        ]
        .map(OsString::from)
        .into();
        for id in &choices {
            args.extend(["--app".into(), id.into()]);
        }
        let last = option::<String>(&options, "last_choice")
            .map(|l| l.trim_end_matches(".desktop").to_string())
            .filter(|l| choices.contains(l))
            .or_else(|| choices.first().cloned());
        if let Some(last) = last {
            args.extend(["--selected".into(), last.into()]);
        }
        if !kind.is_empty() {
            args.extend(["--remember".into(), "Usar siempre esta app".into()]);
        }
        let outcome = self.dialogs.run(server, handle, args).await;
        let code = outcome.code();
        let Outcome::Accepted(fields) = outcome else { return (code, Dict::new()) };
        let mut fields = fields.iter().filter_map(|f| f.to_str());
        let remember = fields.next() == Some("1");
        let Some(id) = fields.next().filter(|id| choices.iter().any(|c| c == id)) else {
            return (FAILED, Dict::new());
        };
        if remember && let Err(e) = mime::set_default(Path::new(&self.defaults), &kind, id) {
            eprintln!("xdg-desktop-portal-cairn: {}: {e}", self.defaults.display());
        }
        (code, chosen(id))
    }

    /// La lista de apps no cambia con el diálogo abierto.
    fn update_choices(&self, _handle: ObjectPath<'_>, _choices: Vec<String>) {}
}
