//! «Mostrar en la carpeta» de los navegadores y demás apps: la interfaz
//! `org.freedesktop.FileManager1` en el bus de sesión. La atiende el
//! escritorio, que siempre está en marcha, y abre Archivos.

use std::ffi::OsString;

use zbus::interface;

const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";

struct Service;

/// Argumentos de `cairn-files`; `None` si no hay nada local que enseñar.
fn arguments(uris: &[String], select: bool) -> Option<Vec<OsString>> {
    let paths: Vec<OsString> = uris.iter().filter_map(|u| crate::thumbnails::uri_path(u)).map(Into::into).collect();
    (!paths.is_empty()).then(|| select.then(|| "--select".into()).into_iter().chain(paths).collect())
}

fn open(uris: &[String], select: bool) {
    let Some(args) = arguments(uris, select) else { return };
    let command: Vec<OsString> = std::iter::once("/usr/bin/cairn-files".into()).chain(args).collect();
    if let Err(e) = crate::launch::run_args("archivos", &command) {
        eprintln!("{{\"shell\":\"files\",\"error\":{e:?}}}");
    }
}

#[interface(name = "org.freedesktop.FileManager1")]
impl Service {
    fn show_folders(&self, uris: Vec<String>, _startup_id: String) {
        open(&uris, false);
    }

    fn show_items(&self, uris: Vec<String>, _startup_id: String) {
        open(&uris, true);
    }

    fn show_item_properties(&self, uris: Vec<String>, _startup_id: String) {
        open(&uris, true);
    }
}

pub fn spawn() {
    std::thread::spawn(|| {
        let result: zbus::Result<()> = zbus::block_on(async {
            let _connection = zbus::connection::Builder::session().name(NAME).serve_at(PATH, Service).build().await?;
            eprintln!("{{\"shell\":\"files\",\"bus\":true}}");
            std::future::pending::<()>().await;
            Ok(())
        });
        if let Err(error) = result {
            eprintln!("{{\"shell\":\"files\",\"bus\":false,\"error\":{:?}}}", error.to_string());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_argumentos_de_mostrar_en_la_carpeta() {
        let uris = ["file:///home/a/Descargas/foto%20uno.png".to_string(), "https://x.org".into()];
        assert_eq!(arguments(&uris, true).unwrap(), ["--select", "/home/a/Descargas/foto uno.png"]);
        assert_eq!(arguments(&uris[..1], false).unwrap(), ["/home/a/Descargas/foto uno.png"]);
        assert!(arguments(&uris[1..], true).is_none());
    }
}
