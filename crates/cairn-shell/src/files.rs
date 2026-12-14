//! Gestor de archivos mínimo sobre el sistema de archivos real.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct FileManager {
    pub current_dir: PathBuf,
    pub entries: Vec<FileEntry>,
    pub selected: Option<PathBuf>,
}

impl FileManager {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, String> {
        let current_dir = dir.as_ref().to_path_buf();
        let mut fm = Self {
            current_dir,
            entries: Vec::new(),
            selected: None,
        };
        fm.refresh()?;
        Ok(fm)
    }

    pub fn refresh(&mut self) -> Result<(), String> {
        let mut list = Vec::new();
        let read = fs::read_dir(&self.current_dir)
            .map_err(|err| format!("no se pudo leer {}: {err}", self.current_dir.display()))?;
        for item in read.flatten() {
            let path = item.path();
            let meta = item.metadata().ok();
            let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
            let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            list.push(FileEntry {
                name: item.file_name().to_string_lossy().into_owned(),
                path,
                is_dir,
                size_bytes,
            });
        }
        list.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
        self.entries = list;
        Ok(())
    }

    pub fn create_folder(&mut self, name: &str) -> Result<PathBuf, String> {
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            return Err(format!("nombre de carpeta inválido: '{name}'"));
        }
        let target = self.current_dir.join(name);
        fs::create_dir(&target)
            .map_err(|err| format!("no se pudo crear carpeta {}: {err}", target.display()))?;
        self.refresh()?;
        Ok(target)
    }

    pub fn enter_dir(&mut self, name: &str) -> Result<(), String> {
        let next = self.current_dir.join(name);
        if !next.is_dir() {
            return Err(format!("'{}' no es un directorio", next.display()));
        }
        self.current_dir = next;
        self.selected = None;
        self.refresh()
    }

    pub fn go_parent(&mut self) -> Result<bool, String> {
        let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) else {
            return Ok(false);
        };
        self.current_dir = parent;
        self.selected = None;
        self.refresh()?;
        Ok(true)
    }

    pub fn delete_entry(&mut self, name: &str) -> Result<(), String> {
        let target = self.current_dir.join(name);
        if target.is_dir() {
            fs::remove_dir_all(&target)
        } else {
            fs::remove_file(&target)
        }
        .map_err(|err| format!("no se pudo eliminar {}: {err}", target.display()))?;
        self.refresh()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigates_creates_and_deletes_entries_on_filesystem() {
        let root = std::env::temp_dir().join(format!("cairn-fm-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("nota.txt"), b"hola cairn").unwrap();

        let mut fm = FileManager::open(&root).unwrap();
        assert_eq!(fm.entries.len(), 1);
        assert_eq!(fm.entries[0].name, "nota.txt");

        fm.create_folder("documentos").unwrap();
        assert_eq!(fm.entries[0].name, "documentos");
        assert!(fm.entries[0].is_dir);

        fm.enter_dir("documentos").unwrap();
        assert!(fm.entries.is_empty());
        assert!(fm.go_parent().unwrap());
        fm.delete_entry("documentos").unwrap();
        assert_eq!(fm.entries.len(), 1);

        let _ = fs::remove_dir_all(&root);
    }
}
