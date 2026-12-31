//! Papelera de freedesktop: la de la cuenta (`~/.local/share/Trash`) y, en otros
//! discos, `.Trash-<uid>` en su raíz, para no copiar gigas al tirar algo.

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trashed {
    /// Dónde está ahora (`…/files/nombre`).
    pub file: PathBuf,
    pub info: PathBuf,
    /// De dónde salió.
    pub original: PathBuf,
    /// `AAAA-MM-DDThh:mm:ss`, hora local.
    pub deleted: String,
}

pub fn home_trash(home: &Path) -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map_or_else(|| home.join(".local/share"), PathBuf::from).join("Trash")
}

/// Raíz del disco donde está `path`.
pub fn mount_root(path: &Path) -> io::Result<PathBuf> {
    let dev = std::fs::symlink_metadata(path)?.dev();
    let mut root = path.to_path_buf();
    while let Some(parent) = root.parent().filter(|p| std::fs::metadata(p).is_ok_and(|m| m.dev() == dev)) {
        root = parent.to_path_buf();
    }
    Ok(root)
}

fn make_dir(path: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// Papelera que toca a `path` y, si no es la de la cuenta, la raíz de su disco.
fn place_for(path: &Path, home: &Path) -> io::Result<(PathBuf, Option<PathBuf>)> {
    let own = home_trash(home);
    make_dir(&own)?;
    let dev = std::fs::symlink_metadata(path)?.dev();
    if std::fs::metadata(&own)?.dev() == dev {
        return Ok((own, None));
    }
    let root = mount_root(path)?;
    let dir = root.join(format!(".Trash-{}", rustix::process::getuid().as_raw()));
    make_dir(&dir)?;
    // Otra persona pudo dejar ahí un enlace: solo vale una carpeta propia.
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.uid() != rustix::process::getuid().as_raw() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok((dir, Some(root)))
}

fn decode(text: &str) -> PathBuf {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| bytes.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()) {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    PathBuf::from(OsString::from_vec(out))
}

fn now() -> String {
    let t = crate::clock::local_time();
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

/// Manda `path` a la papelera. Nunca copia: si no se puede mover, falla y no toca nada.
pub fn put(path: &Path, home: &Path) -> io::Result<Trashed> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let (dir, root) = place_for(path, home)?;
    let (files, infos) = (dir.join("files"), dir.join("info"));
    make_dir(&files)?;
    make_dir(&infos)?;
    let shown = root.as_ref().and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path);
    let deleted = now();
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={deleted}\n", crate::launch::encode(shown));
    for n in 1..10_000 {
        let candidate: OsString = if n == 1 {
            name.into()
        } else {
            let mut c = name.to_os_string();
            c.push(format!(".{n}"));
            c
        };
        let mut info_name = candidate.clone();
        info_name.push(".trashinfo");
        let info = infos.join(info_name);
        // Crear el `.trashinfo` reserva el nombre; así lo pide el estándar.
        let mut handle = match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info) {
            Ok(h) => h,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let file = files.join(&candidate);
        let moved = handle.write_all(text.as_bytes()).and_then(|()| super::ops::rename_new(path, &file));
        match moved {
            Ok(()) => return Ok(Trashed { file, info, original: path.into(), deleted }),
            Err(e) => {
                let _ = std::fs::remove_file(&info);
                if e.kind() != io::ErrorKind::AlreadyExists {
                    return Err(e);
                }
            }
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn read_one(dir: &Path, root: Option<&Path>, info: &Path) -> Option<Trashed> {
    let name: &OsStr = Path::new(info.file_name()?).file_stem()?;
    let file = dir.join("files").join(name);
    std::fs::symlink_metadata(&file).ok()?;
    let text = std::fs::read_to_string(info).ok()?;
    let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    let path = decode(value("Path")?);
    // Una ruta relativa parte de la raíz de su disco y no puede salirse de él.
    let original = if path.is_absolute() { path } else { root?.join(path) };
    if original.components().any(|c| c == std::path::Component::ParentDir) {
        return None;
    }
    Some(Trashed { file, info: info.into(), original, deleted: value("DeletionDate").unwrap_or_default().into() })
}

/// Todo lo que hay en las papeleras de la cuenta y de `mounts`, lo último primero.
pub fn list(home: &Path, mounts: &[PathBuf]) -> Vec<Trashed> {
    let uid = rustix::process::getuid().as_raw();
    let mut out = Vec::new();
    let own = std::iter::once((home_trash(home), None));
    for (dir, root) in own.chain(mounts.iter().map(|m| (m.join(format!(".Trash-{uid}")), Some(m.as_path())))) {
        for item in std::fs::read_dir(dir.join("info")).into_iter().flatten().flatten() {
            out.extend(read_one(&dir, root, &item.path()));
        }
    }
    out.sort_by(|a, b| b.deleted.cmp(&a.deleted).then_with(|| a.file.cmp(&b.file)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn va_y_vuelve_con_nombres_raros_y_repetidos() {
        let home = super::super::ops::tests::scratch("papelera");
        let odd = home.join("año 100% #1.txt");
        for text in ["uno", "dos"] {
            std::fs::write(&odd, text).unwrap();
            let t = put(&odd, &home).unwrap();
            assert!(!odd.exists());
            assert_eq!(std::fs::read_to_string(&t.file).unwrap(), text);
        }
        let all = list(&home, &[]);
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|t| t.original == odd), "{all:?}");
        assert_ne!(all[0].file, all[1].file);
        assert_eq!(decode(&crate::launch::encode(&odd)), odd);
        // Un `.trashinfo` que apunta fuera de su disco no se cree.
        let disk = home.join("disco");
        let uid = rustix::process::getuid().as_raw();
        let bin = disk.join(format!(".Trash-{uid}"));
        std::fs::create_dir_all(bin.join("files")).unwrap();
        std::fs::create_dir_all(bin.join("info")).unwrap();
        for (name, path) in [("bien", "notas/a.txt"), ("mal", "../../etc/passwd")] {
            std::fs::write(bin.join("files").join(name), "x").unwrap();
            std::fs::write(bin.join("info").join(format!("{name}.trashinfo")), format!("[Trash Info]\nPath={path}\nDeletionDate=2026-01-01T00:00:00\n")).unwrap();
        }
        let extra: Vec<_> = list(&home, &[disk.clone()]).into_iter().filter(|t| t.file.starts_with(&disk)).collect();
        assert_eq!(extra.len(), 1);
        assert_eq!(extra[0].original, disk.join("notas/a.txt"));
        let _ = std::fs::remove_dir_all(home);
    }
}
