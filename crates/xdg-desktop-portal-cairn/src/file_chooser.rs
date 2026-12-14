//! Interfaz `org.freedesktop.impl.portal.FileChooser` conectada a `cairn-shell::files`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cairn_shell::files::FileManager;
use zbus::{ObjectPath, OwnedVariant, Variant, interface};

pub struct FileChooserPortal {
    pub root_dir: Arc<Mutex<PathBuf>>,
}

impl FileChooserPortal {
    pub fn new(root_dir: PathBuf) -> Self {
        Self {
            root_dir: Arc::new(Mutex::new(root_dir)),
        }
    }
}

#[interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl FileChooserPortal {
    fn open_file(
        &self,
        _handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        _title: &str,
        options: HashMap<String, Variant<'_>>,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        let dir = self.root_dir.lock().unwrap().clone();
        let Ok(fm) = FileManager::open(&dir) else {
            return (2, HashMap::new());
        };
        let directory_only = options
            .get("directory")
            .and_then(|v| v.downcast_ref::<bool>().ok())
            .unwrap_or(false);

        let uris: Vec<String> = fm
            .entries
            .iter()
            .filter(|e| if directory_only { e.is_dir } else { !e.is_dir })
            .take(1)
            .map(|e| format!("file://{}", e.path.display()))
            .collect();

        if uris.is_empty() {
            return (1, HashMap::new());
        }

        let mut results = HashMap::new();
        results.insert(
            String::from("uris"),
            OwnedVariant::try_from(Variant::from(uris)).unwrap(),
        );
        (0, results)
    }

    fn save_file(
        &self,
        _handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        _title: &str,
        options: HashMap<String, Variant<'_>>,
    ) -> (u32, HashMap<String, OwnedVariant>) {
        let dir = self.root_dir.lock().unwrap().clone();
        let filename = options
            .get("current_name")
            .and_then(|v| v.downcast_ref::<&str>().ok())
            .filter(|name| !name.is_empty() && !name.contains('/'))
            .unwrap_or("sin-titulo.txt");

        let target = dir.join(filename);
        let uri = format!("file://{}", target.display());
        let mut results = HashMap::new();
        results.insert(
            String::from("uris"),
            OwnedVariant::try_from(Variant::from(vec![uri])).unwrap(),
        );
        (0, results)
    }
}
