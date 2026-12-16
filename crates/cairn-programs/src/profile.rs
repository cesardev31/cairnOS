//! Programas de una cuenta. Cada cambio crea una versión nueva, con enlaces al
//! almacén, y se activa de golpe cambiando el enlace `current`.
use crate::narinfo::{STORE, valid_name};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

pub const RELATIVE: &str = ".local/state/cairn/programs";

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// Nombre con el que se instaló.
    pub name: String,
    pub version: String,
    /// Rutas del almacén (programa y, si la hay, su ayuda).
    pub paths: Vec<String>,
}

pub struct Profile {
    root: PathBuf,
}

fn text<T>(r: std::io::Result<T>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}

impl Profile {
    pub fn open() -> Result<Self, String> {
        let home = std::env::var_os("HOME").filter(|h| Path::new(h).is_absolute());
        Self::at(Path::new(&home.ok_or("falta HOME")?).join(RELATIVE))
    }

    fn at(root: PathBuf) -> Result<Self, String> {
        text(fs::create_dir_all(root.join("generations")))?;
        Ok(Self { root })
    }

    pub fn generations_path(&self) -> PathBuf {
        self.root.join("generations")
    }

    pub fn bin(&self) -> PathBuf {
        self.root.join("current/bin")
    }

    fn current(&self) -> Option<u64> {
        fs::read_link(self.root.join("current")).ok()?.file_name()?.to_str()?.parse().ok()
    }

    fn generations(&self) -> Vec<u64> {
        let mut list: Vec<u64> = fs::read_dir(self.root.join("generations"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
        list.sort();
        list
    }

    pub fn programs(&self) -> Result<Vec<Program>, String> {
        let Some(n) = self.current() else { return Ok(Vec::new()) };
        let manifest = text(fs::read_to_string(self.root.join(format!("generations/{n}/manifest"))))?;
        Ok(manifest
            .lines()
            .filter_map(|line| {
                let mut words = line.split(' ');
                let (name, version) = (words.next()?.to_owned(), words.next()?.to_owned());
                let paths = words.map(str::to_owned).collect();
                Some(Program { name, version, paths })
            })
            .collect())
    }

    /// Crea y activa una versión con exactamente estos programas.
    pub fn activate(&self, programs: &[Program]) -> Result<(), String> {
        let n = self.generations().last().unwrap_or(&0) + 1;
        let temporary = self.root.join(".nueva");
        let _ = fs::remove_dir_all(&temporary);
        text(fs::create_dir(&temporary))?;
        for program in programs {
            for path in &program.paths {
                for directory in ["bin", "share"] {
                    link(&Path::new(path).join(directory), &temporary.join(directory), directory == "share")?;
                }
            }
        }
        let manifest: String = programs
            .iter()
            .map(|p| format!("{} {} {}\n", p.name, p.version, p.paths.join(" ")))
            .collect();
        text(fs::write(temporary.join("manifest"), manifest))?;
        text(fs::rename(&temporary, self.root.join(format!("generations/{n}"))))?;
        self.switch(n)
    }

    fn switch(&self, n: u64) -> Result<(), String> {
        let temporary = self.root.join(".current");
        let _ = fs::remove_file(&temporary);
        text(symlink(format!("generations/{n}"), &temporary))?;
        text(fs::rename(&temporary, self.root.join("current")))
    }

    /// Vuelve a la versión anterior a la actual.
    pub fn rollback(&self) -> Result<(), String> {
        let current = self.current().ok_or("todavía no hay programas instalados")?;
        let previous = self.generations().into_iter().rfind(|n| *n < current);
        self.switch(previous.ok_or("no hay una versión anterior")?)
    }

    /// Olvida las versiones que no son la actual.
    pub fn forget(&self) -> Result<(), String> {
        let current = self.current();
        for n in self.generations() {
            if Some(n) != current {
                text(fs::remove_dir_all(self.root.join(format!("generations/{n}"))))?;
            }
        }
        Ok(())
    }
}

/// Enlaza el contenido de `source` en `target`. Las carpetas de `share` que
/// comparten varios programas se mezclan; si dos traen el mismo archivo gana el
/// que se instaló primero.
fn link(source: &Path, target: &Path, recursive: bool) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(source) else { return Ok(()) };
    text(fs::create_dir_all(target))?;
    for entry in entries.flatten() {
        let (from, to) = (entry.path(), target.join(entry.file_name()));
        if recursive && from.is_dir() {
            link(&from, &to, true)?;
        } else if to.symlink_metadata().is_err() {
            text(symlink(&from, &to))?;
        }
    }
    Ok(())
}

pub fn store_name(path: &str) -> Option<&str> {
    path.strip_prefix(STORE)?.strip_prefix('/').filter(|n| valid_name(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versiones_y_vuelta_atras() {
        let root = std::env::temp_dir().join(format!("cairn-perfil-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (package, content) in [("a", "uno"), ("b", "dos")] {
            fs::create_dir_all(root.join(package).join("bin")).unwrap();
            fs::write(root.join(package).join("bin/x"), content).unwrap();
        }
        let program = |name: &str| Program {
            name: name.into(),
            version: "1".into(),
            paths: vec![root.join(name).display().to_string()],
        };
        let p = Profile::at(root.join("perfil")).unwrap();
        assert!(p.programs().unwrap().is_empty() && p.rollback().is_err());
        p.activate(&[program("a")]).unwrap();
        p.activate(&[program("b")]).unwrap();
        assert_eq!(fs::read_to_string(p.bin().join("x")).unwrap(), "dos");
        p.rollback().unwrap();
        assert_eq!(fs::read_to_string(p.bin().join("x")).unwrap(), "uno");
        assert_eq!(p.programs().unwrap(), [program("a")]);
        assert!(p.rollback().is_err());
        p.activate(&[program("b"), program("a")]).unwrap();
        assert_eq!(fs::read_to_string(p.bin().join("x")).unwrap(), "dos");
        p.forget().unwrap();
        assert_eq!(p.generations().len(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
