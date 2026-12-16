//! Paquetes descargados de internet: `.deb`, `.rpm`, AppImage y `.tar`. Aquí se
//! reconocen, se leen sus datos y se extraen. Los guiones de instalación que
//! traen no se ejecutan nunca.
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Deb,
    Rpm,
    AppImage,
    Tar,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::AppImage => "appimage",
            Self::Tar => "tar",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub kind: Kind,
    /// Identificador: minúsculas, cifras, `.`, `+` y `-`.
    pub name: String,
    pub title: String,
    pub version: String,
    pub summary: String,
    pub size: u64,
}

impl Info {
    pub fn json(&self) -> Value {
        json!({"kind": self.kind.id(), "name": self.name, "title": self.title, "version": self.version,
               "summary": self.summary, "size": self.size})
    }
}

/// ¿El argumento es un archivo y no un nombre del catálogo?
pub fn is_file(text: &str) -> bool {
    let lower = text.to_lowercase();
    text.contains('/')
        || [".deb", ".rpm", ".appimage", ".tgz", ".txz", ".tbz", ".tbz2", ".tzst"].iter().any(|e| lower.ends_with(e))
        || lower.contains(".tar")
}

/// Por el contenido, no por el nombre.
pub fn detect(path: &Path) -> Result<Kind, String> {
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!("{} no es un archivo", path.display()));
    }
    let mut head = [0u8; 512];
    let n = file.read(&mut head).map_err(|e| e.to_string())?;
    let head = &head[..n];
    let starts = |magic: &[u8]| head.starts_with(magic);
    if starts(b"!<arch>\n") {
        return Ok(Kind::Deb);
    }
    if starts(b"\xed\xab\xee\xdb") {
        return Ok(Kind::Rpm);
    }
    if starts(b"\x7fELF") && head.get(8..11) == Some(b"AI\x02") {
        return Ok(Kind::AppImage);
    }
    if starts(b"\x1f\x8b") || starts(b"\xfd7zXZ\0") || starts(b"BZh") || starts(b"\x28\xb5\x2f\xfd") || head.get(257..262) == Some(b"ustar") {
        return Ok(Kind::Tar);
    }
    Err("no es un paquete de Linux que CairnOS sepa instalar (.deb, .rpm, AppImage o .tar)".into())
}

fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect::<String>().trim().to_owned()
}

/// Identificador seguro como nombre de carpeta.
pub fn clean_name(text: &str) -> String {
    let name: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-') { c } else { '-' })
        .take(80)
        .collect();
    name.trim_matches(['.', '-', '+']).to_owned()
}

/// Como `clean_name`, sin pasar a minúsculas: nombres de entradas y de órdenes.
pub fn clean_name_keeping_case(text: &str) -> String {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_');
    text.chars().map(|c| if ok(c) { c } else { '-' }).take(120).collect::<String>().trim_start_matches(['.', '-']).to_owned()
}

/// «Google chrome stable» a partir de `google-chrome-stable`.
fn titled(name: &str) -> String {
    let text = name.replace(['-', '_'], " ");
    let mut c = text.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// `firefox-140.0.2.linux-x86_64.tar.xz` → (`firefox`, `140.0.2`).
fn from_file_name(path: &Path) -> Result<(String, String), String> {
    let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let lower = file.to_lowercase();
    let end = [".tar", ".appimage", ".tgz", ".txz", ".tbz", ".tzst"].iter().filter_map(|e| lower.rfind(e)).min().unwrap_or(file.len());
    let mut name = Vec::new();
    let mut version = String::new();
    for word in file.get(..end).unwrap_or(&file).split(['-', '_', ' ']) {
        let w = word.to_lowercase();
        let w = w.trim_start_matches("linux.").trim_end_matches(".linux");
        let digits = w.strip_prefix('v').unwrap_or(w);
        if matches!(w, "x86" | "64" | "amd64" | "x64" | "linux" | "linux64" | "linux32" | "gnu" | "glibc" | "unknown" | "setup" | "portable" | "stable" | "release" | "") || w.starts_with("x86") {
            continue;
        }
        if digits.starts_with(|c: char| c.is_ascii_digit()) && !name.is_empty() {
            if version.is_empty() {
                version = digits.trim_end_matches(".linux").to_owned();
            }
            continue;
        }
        if version.is_empty() {
            name.push(w.trim_end_matches(".x86").to_owned());
        }
    }
    let name = clean_name(&name.join("-"));
    if name.is_empty() {
        return Err("el archivo no tiene un nombre reconocible".into());
    }
    Ok((name, version))
}

// ---- .rpm --------------------------------------------------------------------

/// Datos de la cabecera de un `.rpm`: nombre, versión, arquitectura y resumen.
fn rpm(bytes: &[u8]) -> Option<[String; 4]> {
    let word = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    let header = |at: usize| -> Option<(usize, usize, usize)> {
        (bytes.get(at..at + 3)? == b"\x8e\xad\xe8").then_some(())?;
        let (count, size) = (word(at + 8)?, word(at + 12)?);
        (count < 1 << 16 && size < 1 << 28).then_some((at + 16, count, at + 16 + count * 16 + size))
    };
    let (_, _, end) = header(96)?;
    let (index, count, _) = header(end.next_multiple_of(8))?;
    let data = index + count * 16;
    let text = |tag: usize| -> Option<String> {
        let entry = (0..count).map(|i| index + i * 16).find(|e| word(*e) == Some(tag))?;
        // STRING, STRING_ARRAY o I18NSTRING: vale el primero.
        matches!(word(entry + 4)?, 6 | 8 | 9).then_some(())?;
        let start = data.checked_add(word(entry + 8)?)?;
        let rest = bytes.get(start..)?;
        Some(one_line(&String::from_utf8_lossy(&rest[..rest.iter().position(|b| *b == 0)?])))
    };
    Some([text(1000)?, text(1001)?, text(1022)?, text(1004).unwrap_or_default()])
}

// ---- Extracción ----------------------------------------------------------------

/// Abre un archivo comprimido dentro de un encierro sin red donde solo se puede
/// escribir en `target`: lo que llega de internet está sin comprobar.
fn unpack(archive: &Path, target: &Path, only: Option<&str>) -> Result<(), String> {
    fs::create_dir_all(target).map_err(|e| e.to_string())?;
    let mut c = Command::new("/usr/bin/bwrap");
    c.args(["--unshare-all", "--die-with-parent", "--new-session", "--clearenv", "--setenv", "LC_ALL", "C.UTF-8", "--ro-bind", "/usr", "/usr"]);
    // Mismos enlaces que la raíz de CairnOS; bsdtar llama a `bzip2` por su nombre.
    for (link, to) in [("lib", "usr/lib"), ("lib64", "usr/lib"), ("bin", "usr/bin")] {
        c.args(["--symlink", to, &format!("/{link}")]);
    }
    c.args(["--setenv", "PATH", "/usr/bin"]);
    c.args(["--dev", "/dev", "--ro-bind"]).arg(archive).arg("/paquete").arg("--bind").arg(target).arg("/destino");
    c.args(["--chdir", "/destino", "/usr/bin/bsdtar", "-x", "--no-same-owner", "--no-same-permissions", "-f", "/paquete"]);
    c.args(only);
    let out = c.stdin(Stdio::null()).stdout(Stdio::null()).output().map_err(|e| format!("bwrap: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    if text.contains("No space left") {
        return Err("el disco está lleno".into());
    }
    Err(format!("el archivo está dañado o incompleto ({})", one_line(text.lines().next().unwrap_or("sin detalle"))))
}

/// Nombres que contiene un `.tar`, sin extraerlo.
fn listing(archive: &Path) -> Result<Vec<String>, String> {
    let out = Command::new("/usr/bin/bsdtar").env("LC_ALL", "C.UTF-8").arg("-tf").arg(archive).stdin(Stdio::null()).output().map_err(|e| format!("bsdtar: {e}"))?;
    if !out.status.success() {
        return Err("el archivo está dañado o no es un .tar".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim_start_matches("./").to_owned()).filter(|l| !l.is_empty()).collect())
}

fn member(directory: &Path, prefix: &str) -> Result<PathBuf, String> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with(prefix) && e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .ok_or_else(|| "el .deb está incompleto".into())
}

fn architecture(arch: &str) -> Result<(), String> {
    match arch {
        "amd64" | "x86_64" | "all" | "noarch" | "any" => Ok(()),
        other => Err(format!("es para otro tipo de procesador ({other}); busca la versión x86_64 o amd64")),
    }
}

/// Datos del paquete. `work` es una carpeta vacía de quien llama.
pub fn inspect(path: &Path, work: &Path) -> Result<Info, String> {
    let kind = detect(path)?;
    let size = fs::metadata(path).map_err(|e| e.to_string())?.len();
    let make = |name: &str, version: &str, summary: &str| -> Result<Info, String> {
        let id = clean_name(name);
        if id.is_empty() {
            return Err("el paquete no dice cómo se llama".into());
        }
        Ok(Info { kind, title: titled(&id), name: id, version: one_line(version), summary: one_line(summary), size })
    };
    match kind {
        Kind::Deb => {
            let parts = work.join("ficha");
            unpack(path, &parts, Some("control.tar*"))?;
            unpack(&member(&parts, "control.tar")?, &parts.join("control"), None)?;
            let file = parts.join("control/control");
            if !fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() < 1 << 20) {
                return Err("el .deb está incompleto".into());
            }
            let text = String::from_utf8_lossy(&fs::read(file).map_err(|e| e.to_string())?).into_owned();
            let field = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')).unwrap_or("").trim();
            architecture(field("Architecture"))?;
            make(field("Package"), field("Version"), field("Description"))
        }
        Kind::Rpm => {
            let mut bytes = Vec::new();
            File::open(path).and_then(|f| f.take(32 << 20).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
            let [name, version, arch, summary] = rpm(&bytes).ok_or("el .rpm está dañado")?;
            architecture(&arch)?;
            make(&name, &version, &summary)
        }
        Kind::AppImage => {
            let (name, version) = from_file_name(path)?;
            make(&name, &version, "")
        }
        Kind::Tar => {
            let files = listing(path)?;
            let has = |names: &[&str]| files.iter().filter(|f| f.matches('/').count() <= 1).any(|f| names.contains(&f.rsplit('/').next().unwrap_or("")));
            let native = files.iter().any(|f| f.ends_with(".desktop") || f.contains("bin/") || f.ends_with(".so") || f.contains(".so."));
            if !native && has(&["configure", "configure.ac", "CMakeLists.txt", "meson.build", "Cargo.toml", "Makefile", "go.mod", "setup.py", "pyproject.toml"]) {
                return Err("trae el código fuente, no el programa listo para usar; busca la descarga «Linux x86_64»".into());
            }
            let (name, version) = from_file_name(path)?;
            make(&name, &version, "")
        }
    }
}

/// Extrae los archivos del programa en `tree`, colocados como en un sistema:
/// `/usr`, `/opt`, `/etc`. Lo que no trae ese orden va a `/opt/NOMBRE`.
pub fn extract(path: &Path, info: &Info, work: &Path, tree: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| e.to_string();
    match info.kind {
        Kind::Deb => {
            let parts = work.join("partes");
            unpack(path, &parts, Some("data.tar*"))?;
            unpack(&member(&parts, "data.tar")?, tree, None)?;
            let _ = fs::remove_dir_all(parts);
        }
        Kind::Rpm => unpack(path, tree, None)?,
        Kind::Tar => {
            let raw = work.join("contenido");
            unpack(path, &raw, None)?;
            writable(&raw);
            // Una sola carpeta dentro: esa es la del programa.
            let entries: Vec<PathBuf> = fs::read_dir(&raw).map_err(failed)?.flatten().map(|e| e.path()).collect();
            let inner = match entries.as_slice() {
                [only] if real_dir(only) && !["usr", "opt"].iter().any(|n| only.ends_with(n)) => only.clone(),
                _ => raw,
            };
            if real_dir(&inner.join("usr")) || real_dir(&inner.join("opt")) {
                fs::rename(inner, tree).map_err(failed)?;
            } else {
                fs::create_dir_all(tree.join("opt")).map_err(failed)?;
                fs::rename(inner, tree.join("opt").join(&info.name)).map_err(failed)?;
            }
        }
        Kind::AppImage => return Err("uso interno: un AppImage se extrae en su entorno".into()),
    }
    writable(tree);
    Ok(())
}

pub fn real_dir(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

/// Quita permisos especiales y deja que la cuenta pueda borrar lo suyo.
pub fn writable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = path.symlink_metadata() else { return };
    if meta.is_symlink() {
        return;
    }
    let run = meta.permissions().mode() & 0o111 != 0;
    let mode = if meta.is_dir() || run { 0o755 } else { 0o644 };
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    if meta.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            writable(&entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_names_become_tidy_names() {
        let name = |f: &str| from_file_name(Path::new(f)).unwrap();
        assert_eq!(name("firefox-140.0.2.tar.xz"), ("firefox".into(), "140.0.2".into()));
        assert_eq!(name("tsetup.6.1.2.tar.xz").0, "tsetup.6.1.2");
        assert_eq!(name("Obsidian-1.8.9.AppImage"), ("obsidian".into(), "1.8.9".into()));
        assert_eq!(name("blender-4.5.1-linux-x64.tar.xz"), ("blender".into(), "4.5.1".into()));
        assert_eq!(name("VSCode-linux-x64.tar.gz").0, "vscode");
        assert!(from_file_name(Path::new("../..tar")).is_err());
        assert_eq!(clean_name("../../etc/Pasado"), "etc-pasado");
    }

    #[test]
    fn a_file_is_told_from_a_catalog_name() {
        for f in ["./x", "discord.deb", "A.rpm", "Krita.AppImage", "app.tar.zst", "/tmp/a"] {
            assert!(is_file(f), "{f}");
        }
        for n in ["git", "python3.12", "gtk+3", "debootstrap"] {
            assert!(!is_file(n), "{n}");
        }
    }

    #[test]
    fn rpm_header_is_read_and_damage_is_not_fatal() {
        let mut entries = Vec::new();
        let mut data = Vec::new();
        for (tag, kind, text) in [(1000u32, 6u32, "foo"), (1001, 6, "2.1"), (1004, 9, "Un programa"), (1022, 6, "x86_64")] {
            for v in [tag, kind, data.len() as u32, 1] {
                entries.extend(v.to_be_bytes());
            }
            data.extend(text.as_bytes());
            data.push(0);
        }
        let block = |entries: &[u8], data: &[u8]| {
            let mut b = b"\x8e\xad\xe8\x01\0\0\0\0".to_vec();
            b.extend((entries.len() as u32 / 16).to_be_bytes());
            b.extend((data.len() as u32).to_be_bytes());
            b.extend(entries);
            b.extend(data);
            b
        };
        let mut file = vec![0; 96];
        file.extend(block(&[], b"abc"));
        file.resize(file.len().next_multiple_of(8), 0);
        file.extend(block(&entries, &data));
        assert_eq!(rpm(&file).unwrap(), ["foo", "2.1", "x86_64", "Un programa"]);
        for cut in 0..file.len() {
            rpm(&file[..cut]);
        }
        assert!(architecture("aarch64").is_err());
    }
}
