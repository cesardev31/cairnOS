//! `org.freedesktop.impl.portal.FileChooser`: abrir, guardar y elegir carpeta.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use zbus::{ObjectPath, ObjectServer, OwnedVariant, Variant, interface};

use crate::dialog::{Dialogs, FAILED, Outcome, plain_label};
use crate::{Dict, option};

/// Filtro del portal: nombre y pares (0 = glob, 1 = MIME, patrón).
type Filter = (String, Vec<(u32, String)>);

pub struct FileChooserPortal {
    pub dialogs: Dialogs,
}

fn arg(args: &mut Vec<OsString>, flag: &str, value: impl AsRef<OsStr>) {
    args.push(flag.into());
    args.push(value.as_ref().to_os_string());
}

/// Ruta en bytes, terminada en NUL según la especificación.
fn bytes_path(options: &Dict, key: &str) -> Option<PathBuf> {
    let mut bytes: Vec<u8> = option(options, key)?;
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    (!bytes.is_empty()).then(|| PathBuf::from(OsString::from_vec(bytes)))
}

fn filters(options: &Dict) -> (Vec<Filter>, usize) {
    let mut filters: Vec<Filter> = option(options, "filters").unwrap_or_default();
    let current: Option<Filter> = option(options, "current_filter");
    let index = match current {
        Some(c) => filters.iter().position(|f| *f == c).unwrap_or_else(|| {
            filters.push(c);
            filters.len() - 1
        }),
        None => 0,
    };
    (filters, index)
}

fn filter_arg((name, rules): &Filter) -> String {
    let clean = |s: &str| s.replace(['\t', '\0'], " ");
    let mut out = clean(name);
    for (kind, pattern) in rules {
        out.push_str(if *kind == 0 { "\tglob:" } else { "\tmime:" });
        out.push_str(&clean(pattern));
    }
    out
}

/// `file://` con los bytes reservados en porcentaje.
pub fn uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.as_os_str().as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Las listas extra de la app no se muestran: se responde su valor inicial.
fn choices(options: &Dict) -> Option<Vec<(String, String)>> {
    let given: Vec<(String, String, Vec<(String, String)>, String)> = option(options, "choices")?;
    Some(
        given
            .into_iter()
            .map(|(id, _, values, initial)| {
                let value = if !initial.is_empty() {
                    initial
                } else {
                    values.first().map_or_else(|| "false".into(), |v| v.0.clone())
                };
                (id, value)
            })
            .collect(),
    )
}

fn put<'a>(results: &mut Dict, key: &str, value: impl Into<Variant<'a>>) {
    if let Ok(v) = OwnedVariant::try_from(value.into()) {
        results.insert(key.into(), v);
    }
}

fn common(title: &str, fallback: &str, options: &Dict) -> Vec<OsString> {
    let mut args = Vec::new();
    arg(&mut args, "--title", if title.trim().is_empty() { fallback } else { title });
    if let Some(label) = option::<String>(options, "accept_label").filter(|l| !l.is_empty()) {
        arg(&mut args, "--accept", plain_label(&label));
    }
    args
}

impl FileChooserPortal {
    async fn ask(
        &self,
        server: &ObjectServer,
        handle: ObjectPath<'_>,
        args: Vec<OsString>,
        options: &Dict,
        filters: &[Filter],
        to_paths: impl Fn(Vec<PathBuf>) -> Vec<PathBuf>,
    ) -> (u32, Dict) {
        let outcome = self.dialogs.run(server, handle, args).await;
        let code = outcome.code();
        let Outcome::Accepted(fields) = outcome else { return (code, Dict::new()) };
        let mut fields = fields.into_iter();
        let filter: usize = fields.next().and_then(|f| f.to_str()?.parse().ok()).unwrap_or(0);
        let paths: Vec<PathBuf> = fields.map(PathBuf::from).filter(|p| p.is_absolute()).collect();
        if paths.is_empty() {
            return (FAILED, Dict::new());
        }
        let mut results = Dict::new();
        put(&mut results, "uris", to_paths(paths).iter().map(|p| uri(p)).collect::<Vec<_>>());
        if let Some(f) = filters.get(filter) {
            put(&mut results, "current_filter", f.clone());
        }
        if let Some(c) = choices(options) {
            put(&mut results, "choices", c);
        }
        (code, results)
    }
}

#[interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl FileChooserPortal {
    async fn open_file(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        title: &str,
        options: Dict,
    ) -> (u32, Dict) {
        let directory = option(&options, "directory").unwrap_or(false);
        let mut args = vec![OsString::from("open")];
        args.extend(common(title, if directory { "Elegir carpeta" } else { "Abrir" }, &options));
        if directory {
            args.push("--directory".into());
            if !options.contains_key("accept_label") {
                arg(&mut args, "--accept", "Elegir");
            }
        }
        if option(&options, "multiple").unwrap_or(false) {
            args.push("--multiple".into());
        }
        let (filters, current) = filters(&options);
        for f in &filters {
            arg(&mut args, "--filter", filter_arg(f));
        }
        arg(&mut args, "--current-filter", current.to_string());
        if let Some(dir) = bytes_path(&options, "current_folder") {
            arg(&mut args, "--folder", dir);
        }
        let (code, mut results) = self.ask(server, handle, args, &options, &filters, |p| p).await;
        if code == crate::dialog::OK {
            put(&mut results, "writable", true);
        }
        (code, results)
    }

    async fn save_file(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        title: &str,
        options: Dict,
    ) -> (u32, Dict) {
        let mut args = vec![OsString::from("save")];
        args.extend(common(title, "Guardar", &options));
        let file = bytes_path(&options, "current_file");
        let name = option::<String>(&options, "current_name")
            .or_else(|| Some(file.as_ref()?.file_name()?.to_string_lossy().into_owned()));
        if let Some(name) = name {
            // Solo el último componente: la app sugiere el nombre, no la ruta.
            arg(&mut args, "--name", name.rsplit('/').next().unwrap_or_default());
        }
        let folder = bytes_path(&options, "current_folder").or_else(|| Some(file.as_ref()?.parent()?.to_path_buf()));
        if let Some(dir) = folder {
            arg(&mut args, "--folder", dir);
        }
        let (filters, current) = filters(&options);
        for f in &filters {
            arg(&mut args, "--filter", filter_arg(f));
        }
        arg(&mut args, "--current-filter", current.to_string());
        self.ask(server, handle, args, &options, &filters, |p| p).await
    }

    async fn save_files(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        handle: ObjectPath<'_>,
        _app_id: &str,
        _parent_window: &str,
        title: &str,
        options: Dict,
    ) -> (u32, Dict) {
        let names: Vec<OsString> = option::<Vec<Vec<u8>>>(&options, "files")
            .unwrap_or_default()
            .into_iter()
            .map(|mut b| {
                b.retain(|c| *c != 0);
                OsString::from_vec(b)
            })
            .collect();
        let mut args = vec![OsString::from("open"), "--directory".into()];
        args.extend(common(title, "Guardar en", &options));
        if !options.contains_key("accept_label") {
            arg(&mut args, "--accept", "Guardar");
        }
        if let Some(dir) = bytes_path(&options, "current_folder") {
            arg(&mut args, "--folder", dir);
        }
        self.ask(server, handle, args, &options, &[], |p| free_names(&p[0], &names)).await
    }
}

/// Un nombre libre en `dir` por cada archivo: `foto.png`, `foto (1).png`…
fn free_names(dir: &Path, names: &[OsString]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for name in names {
        let name = Path::new(name).file_name().unwrap_or(OsStr::new("archivo"));
        let stem = Path::new(name).file_stem().unwrap_or(name).to_string_lossy().into_owned();
        let ext = Path::new(name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let mut path = dir.join(name);
        let mut n = 1;
        while out.contains(&path) || path.symlink_metadata().is_ok() {
            path = dir.join(format!("{stem} ({n}){ext}"));
            n += 1;
        }
        out.push(path);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_are_escaped() {
        assert_eq!(uri(Path::new("/home/ana/Mi música/50% #1.mp3")), "file:///home/ana/Mi%20m%C3%BAsica/50%25%20%231.mp3");
    }

    #[test]
    fn repeated_names_get_a_number() {
        let names = ["a.png", "a.png", "../b"].map(OsString::from);
        assert_eq!(
            free_names(Path::new("/no-existe"), &names),
            ["/no-existe/a.png", "/no-existe/a (1).png", "/no-existe/b"].map(PathBuf::from)
        );
    }
}
