//! Contenido de una carpeta, su orden y los ajustes de la vista.

use std::collections::HashMap;
use std::cmp::Ordering;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::mime;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    /// Carpeta, o enlace a una.
    pub is_dir: bool,
    pub link: bool,
    /// Enlace a algo que ya no existe.
    pub broken: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub mode: u32,
    /// Clave para ordenar por nombre: natural, sin tildes ni mayúsculas.
    key: Vec<(u64, String)>,
}

impl Entry {
    pub fn read(path: PathBuf) -> Option<Self> {
        let own = fs::symlink_metadata(&path).ok()?;
        let link = own.file_type().is_symlink();
        let target = if link { fs::metadata(&path).ok() } else { None };
        let meta = target.as_ref().unwrap_or(&own);
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some(Self {
            key: mime::natural_key(&name),
            is_dir: meta.is_dir(),
            broken: link && target.is_none(),
            size: if meta.is_file() { meta.len() } else { 0 },
            modified: meta.modified().ok(),
            mode: meta.permissions().mode(),
            name,
            path,
            link,
        })
    }

    pub fn hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    pub fn kind(&self) -> &'static str {
        if self.is_dir { "inode/directory" } else { mime::of(&self.name) }
    }
}

pub fn read(dir: &Path) -> std::io::Result<Vec<Entry>> {
    Ok(fs::read_dir(dir)?.flatten().filter_map(|e| Entry::read(e.path())).collect())
}

/// Tipo de archivo en palabras: «Imagen PNG», «Carpeta»…
pub fn kind_label(e: &Entry) -> String {
    use crate::i18n::{tr, trf};
    if e.broken {
        return tr("Enlace roto").into();
    }
    if e.is_dir {
        return tr("Carpeta").into();
    }
    let (_, ext) = super::ops::split_name(&e.name);
    let ext = ext.trim_start_matches('.').to_uppercase();
    let family = match mime::glyph(&e.name) {
        "FileImage" => "Imagen {}",
        "FileVideo" => "Vídeo {}",
        "FileAudio" => "Audio {}",
        "FileArchive" => "Comprimido {}",
        "FileCode" | "FileTerminal" => "Código {}",
        _ if e.kind() == "text/plain" || ext.is_empty() => return tr(if ext.is_empty() { "Archivo" } else { "Texto" }).into(),
        _ => "Documento {}",
    };
    trf(family, &[&ext])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Grid,
    List,
    Columns,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Modified,
    Size,
    Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub view: View,
    pub sort: Sort,
    pub descending: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self { view: View::Grid, sort: Sort::Name, descending: false }
    }
}

impl Look {
    fn render(self) -> String {
        let view = match self.view { View::Grid => "grid", View::List => "list", View::Columns => "columns" };
        let sort = match self.sort { Sort::Name => "name", Sort::Modified => "modified", Sort::Size => "size", Sort::Kind => "kind" };
        format!("{view},{sort},{}", if self.descending { "down" } else { "up" })
    }

    fn parse(text: &str) -> Self {
        let mut parts = text.split(',');
        Self {
            view: match parts.next() { Some("list") => View::List, Some("columns") => View::Columns, _ => View::Grid },
            sort: match parts.next() { Some("modified") => Sort::Modified, Some("size") => Sort::Size, Some("kind") => Sort::Kind, _ => Sort::Name },
            descending: parts.next() == Some("down"),
        }
    }
}

/// Ordena: siempre las carpetas primero. `sizes`: lo que pesan las ya medidas.
pub fn sort(entries: &mut [Entry], look: Look, sizes: &HashMap<PathBuf, u64>) {
    let size = |e: &Entry| if e.is_dir { sizes.get(&e.path).copied().unwrap_or(0) } else { e.size };
    entries.sort_by(|a, b| {
        let by = match look.sort {
            Sort::Name => Ordering::Equal,
            Sort::Modified => a.modified.cmp(&b.modified),
            Sort::Size => size(a).cmp(&size(b)),
            Sort::Kind => a.kind().cmp(b.kind()),
        };
        let by = by.then_with(|| a.key.cmp(&b.key)).then_with(|| a.name.cmp(&b.name));
        b.is_dir.cmp(&a.is_dir).then(if look.descending { by.reverse() } else { by })
    });
}

/// `~/.config/cairn/files.conf`. Las preferencias viven aquí y no en cada carpeta.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    /// La misma vista en todas partes…
    pub look: Look,
    /// …salvo en las carpetas donde se pidió otra.
    pub special: HashMap<PathBuf, Look>,
    pub hidden: bool,
    /// Carpetas fijadas en la barra lateral.
    pub pinned: Vec<PathBuf>,
}

impl Settings {
    pub fn path(home: &Path) -> PathBuf {
        std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map_or_else(|| home.join(".config"), PathBuf::from).join("cairn/files.conf")
    }

    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match key {
                "look" => s.look = Look::parse(value),
                "hidden" => s.hidden = value == "1",
                "pinned" if value.starts_with('/') => s.pinned.push(value.into()),
                "folder" => {
                    if let Some((look, path)) = value.split_once(' ') {
                        s.special.insert(path.into(), Look::parse(look));
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn render(&self) -> String {
        let mut out = format!("look={}\nhidden={}\n", self.look.render(), u8::from(self.hidden));
        // Un nombre con salto de línea no cabe en este formato: no se recuerda.
        let plain = |p: &&PathBuf| p.to_str().is_some_and(|t| !t.contains('\n'));
        for p in self.pinned.iter().filter(plain) {
            out.push_str(&format!("pinned={}\n", p.display()));
        }
        let mut special: Vec<_> = self.special.iter().filter(|(p, _)| plain(p)).collect();
        special.sort_by_key(|(p, _)| *p);
        for (p, look) in special {
            out.push_str(&format!("folder={} {}\n", look.render(), p.display()));
        }
        out
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::clipboard::write_atomic(path, self.render().as_bytes())
    }

    pub fn look_for(&self, dir: &Path) -> Look {
        self.special.get(dir).copied().unwrap_or(self.look)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    pub path: PathBuf,
    pub label: String,
    /// Se conecta y desconecta (`/run/media`, `/media`).
    pub removable: bool,
}

/// Discos montados con archivos de la persona; ni la ESP ni los de los contenedores.
pub fn disks(mountinfo: &str) -> Vec<Disk> {
    let mut out: Vec<Disk> = Vec::new();
    for line in mountinfo.lines() {
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let fields: Vec<&str> = left.split(' ').collect();
        let (Some(root), Some(at)) = (fields.get(3), fields.get(4)) else { continue };
        if *root != "/" || !right.split(' ').nth(1).is_some_and(|s| s.starts_with("/dev/")) {
            continue;
        }
        let path = PathBuf::from(at.replace("\\040", " "));
        let removable = path.starts_with("/run/media") || path.starts_with("/media");
        if (removable || path.starts_with("/mnt") || path.starts_with("/home")) && !out.iter().any(|d| d.path == path) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut letters = name.chars();
            let label = letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or(name.clone());
            out.push(Disk { path, label, removable });
        }
    }
    out
}

/// Libre y total del disco de `path`, para quien no es root.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let s = rustix::fs::statvfs(path).ok()?;
    Some((s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize))
}

/// Quién es el dueño, por nombre.
pub fn owner(path: &Path) -> Option<String> {
    let uid = fs::symlink_metadata(path).ok()?.uid();
    let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let name = passwd.lines().find_map(|l| {
        let mut f = l.split(':');
        let name = f.next()?;
        (f.nth(1)? == uid.to_string()).then(|| name.to_string())
    });
    Some(name.unwrap_or_else(|| uid.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carpetas_primero_en_cualquier_orden() {
        let d = super::super::ops::tests::scratch("orden");
        for (name, size) in [("b10.txt", 5), ("b2.txt", 50), ("Árbol.txt", 9)] {
            fs::write(d.join(name), vec![0; size]).unwrap();
        }
        fs::create_dir(d.join("zeta")).unwrap();
        fs::create_dir(d.join("alfa")).unwrap();
        let names = |look: Look, sizes: &HashMap<PathBuf, u64>| {
            let mut all = read(&d).unwrap();
            sort(&mut all, look, sizes);
            all.into_iter().map(|e| e.name).collect::<Vec<_>>()
        };
        let none = HashMap::new();
        assert_eq!(names(Look::default(), &none), ["alfa", "zeta", "Árbol.txt", "b2.txt", "b10.txt"]);
        let look = Look { sort: Sort::Size, descending: true, ..Look::default() };
        let sizes = HashMap::from([(d.join("alfa"), 10), (d.join("zeta"), 900)]);
        assert_eq!(names(look, &sizes), ["zeta", "alfa", "b2.txt", "Árbol.txt", "b10.txt"]);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn los_ajustes_van_y_vuelven() {
        let mut s = Settings { hidden: true, pinned: vec!["/home/ana/Mis cosas".into()], ..Settings::default() };
        s.look = Look { view: View::Columns, sort: Sort::Modified, descending: true };
        s.special.insert("/home/ana/Descargas nuevas".into(), Look { view: View::List, sort: Sort::Size, descending: false });
        assert_eq!(Settings::parse(&s.render()), s);
        assert_eq!(s.look_for(Path::new("/tmp")), s.look);
        assert_eq!(s.look_for(Path::new("/home/ana/Descargas nuevas")).view, View::List);
        assert_eq!(Settings::parse("basura\nlook=raro\n"), Settings::default());
    }

    #[test]
    fn solo_los_discos_de_la_persona() {
        let info = "25 1 259:2 / / rw - ext4 /dev/nvme0n1p2 rw\n\
                    40 25 259:2 /var/lib/docker /var/lib/docker rw - ext4 /dev/nvme0n1p2 rw\n\
                    41 25 8:1 / /mnt/juegos rw - ext4 /dev/sda1 rw\n\
                    42 25 8:17 / /run/media/ana/Mi\\040USB rw - vfat /dev/sdb1 rw\n\
                    43 25 259:1 / /boot/efi rw - vfat /dev/nvme0n1p1 rw\n\
                    44 25 0:30 / /mnt/red rw - tmpfs tmpfs rw\n";
        let found = disks(info);
        assert_eq!(found.iter().map(|d| (d.label.as_str(), d.removable)).collect::<Vec<_>>(), [("Juegos", false), ("Mi USB", true)]);
    }
}
