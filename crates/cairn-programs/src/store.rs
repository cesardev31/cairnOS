//! Almacén compartido `/nix/store`: solo lo escribe root y solo con contenido
//! firmado. La parte sin privilegios descarga y llama aquí a través de `sudo`.
use crate::nar;
use crate::narinfo::{NarInfo, STORE, valid_name};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn present(name: &str) -> bool {
    Path::new(STORE).join(name).symlink_metadata().is_ok()
}

fn require_root() -> Result<(), String> {
    if unsafe { libc::geteuid() } != 0 {
        return Err("esta operación necesita sudo".into());
    }
    unsafe { libc::umask(0o022) };
    for directory in ["/nix", STORE] {
        match fs::DirBuilder::new().mode(0o755).create(directory) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(format!("no se pudo crear {directory}: {e}"));
            }
            _ => {}
        }
        let info = fs::symlink_metadata(directory).map_err(|e| e.to_string())?;
        if !info.is_dir() || info.uid() != 0 || info.mode() & 0o022 != 0 {
            return Err(format!("{directory} no es un directorio seguro de root"));
        }
    }
    Ok(())
}

/// Un solo proceso a la vez cambia el almacén.
fn lock() -> Result<File, String> {
    use std::os::fd::AsRawFd;
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open("/nix/.cairn.lock")
        .map_err(|e| format!("no se pudo bloquear el almacén: {e}"))?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err("no se pudo bloquear el almacén".into());
    }
    Ok(file)
}

/// Abre un archivo normal de la carpeta de descargas sin seguir enlaces ni
/// quedarse esperando en una tubería.
fn open_plain(path: &Path) -> Result<File, String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match file.metadata() {
        Ok(m) if m.is_file() => Ok(file),
        _ => Err(format!("{} no es un archivo", path.display())),
    }
}

fn read_info(path: &Path) -> Result<NarInfo, String> {
    let mut text = String::new();
    open_plain(path)?
        .take(1 << 20)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    NarInfo::parse(&text)
}

/// El descompresor trabaja con datos sin comprobar: corre como `nobody`.
fn extract(info: &NarInfo, archive: &Path, target: &Path) -> Result<(), String> {
    let program = match info.compression.as_str() {
        "zstd" => "/usr/bin/zstd",
        "xz" => "/usr/bin/xz",
        other => return Err(format!("compresión no admitida: {other}")),
    };
    let mut command = Command::new(program);
    command
        .arg("-dc")
        .env_clear()
        .stdin(open_plain(archive)?)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    unsafe {
        command.pre_exec(|| {
            if libc::getuid() == 0
                && (libc::setgroups(0, std::ptr::null()) != 0
                    || libc::setresgid(65534, 65534, 65534) != 0
                    || libc::setresuid(65534, 65534, 65534) != 0)
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(|e| format!("{program}: {e}"))?;
    let output = std::io::BufReader::with_capacity(1 << 17, child.stdout.take().unwrap());
    let result = nar::unpack(output, target, info.nar_size, &info.nar_hash);
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result.map_err(|e| format!("{}: {e}", &info.name[33..]))
}

/// Controladores gráficos (Mesa de Nixpkgs) que usan los programas instalados. No
/// pueden usar los de CairnOS porque cada paquete trae su propia libc.
pub(crate) const GRAPHICS: &str = "/nix/graphics";
/// Donde libglvnd busca qué controlador EGL cargar. El Mesa de CairnOS no usa
/// libglvnd, así que esto no cambia las aplicaciones del sistema.
const VENDOR: &str = "/etc/glvnd/egl_vendor.d/50_nixpkgs_mesa.json";

pub fn is_glvnd(name: &str) -> bool {
    name.get(33..).is_some_and(|n| n.starts_with("libglvnd-"))
}

pub fn graphics_is(name: &str) -> bool {
    fs::read_link(GRAPHICS).is_ok_and(|p| p == Path::new(STORE).join(name)) && graphics_ready()
}

pub fn graphics_ready() -> bool {
    Path::new(GRAPHICS).join("lib/libEGL_mesa.so.0").exists() && Path::new(VENDOR).exists()
}

fn set_graphics(name: &str) -> Result<(), String> {
    let package = Path::new(STORE).join(name);
    if !valid_name(name) || !name[33..].starts_with("mesa-") || !package.join("lib/libEGL_mesa.so.0").is_file() {
        return Err(format!("{name} no contiene controladores gráficos"));
    }
    let failed = |e: std::io::Error| format!("controladores gráficos: {e}");
    let temporary = format!("{GRAPHICS}.nuevo");
    let _ = fs::remove_file(&temporary);
    std::os::unix::fs::symlink(&package, &temporary).map_err(failed)?;
    fs::rename(&temporary, GRAPHICS).map_err(failed)?;
    let vendor = Path::new(VENDOR);
    fs::create_dir_all(vendor.parent().unwrap()).map_err(failed)?;
    fs::write(
        vendor,
        format!(
            "{{\n  \"file_format_version\": \"1.0.0\",\n  \"ICD\": {{ \"library_path\": \"{GRAPHICS}/lib/libEGL_mesa.so.0\" }}\n}}\n"
        ),
    )
    .map_err(failed)
}

/// Dependencias directas de un paquete instalado.
pub fn references(name: &str) -> Result<Vec<String>, String> {
    fs::read_to_string(format!("{DATABASE}/{name}"))
        .map(|text| text.lines().map(str::to_owned).collect())
        .map_err(|e| format!("sin registro de {name}: {e}"))
}

/// Añade los paquetes descargados en `directory`. O entran todos o ninguno queda a medias.
pub fn add(directory: &Path, graphics: Option<&str>) -> Result<(), String> {
    require_root()?;
    let _lock = lock()?;
    let staging = PathBuf::from(format!("{STORE}/.nuevo"));
    let _ = fs::remove_dir_all(&staging);
    fs::DirBuilder::new().mode(0o700).create(&staging).map_err(|e| e.to_string())?;
    let result = stage(directory, &staging);
    let _ = fs::remove_dir_all(&staging);
    result?;
    graphics.map_or(Ok(()), set_graphics)
}

fn stage(directory: &Path, staging: &Path) -> Result<(), String> {
    let mut infos = HashMap::new();
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "narinfo") {
            let info = read_info(&path)?;
            if !present(&info.name) {
                infos.insert(info.name.clone(), info);
            }
        }
    }
    for info in infos.values() {
        if let Some(missing) = info.references.iter().find(|r| !present(r) && !infos.contains_key(*r)) {
            return Err(format!("falta la dependencia {missing}"));
        }
        extract(info, &directory.join(format!("{}.nar", &info.name[..32])), &staging.join(&info.name))?;
    }
    unsafe { libc::sync() };
    // Cada paquete aparece completo y después de sus dependencias: tras un corte,
    // lo que esté en el almacén siempre funciona.
    let mut done = HashSet::new();
    let names: Vec<&String> = infos.keys().collect();
    for name in names {
        publish(name, &infos, staging, &mut done)?;
    }
    unsafe { libc::sync() };
    Ok(())
}

fn publish(
    name: &str,
    infos: &HashMap<String, NarInfo>,
    staging: &Path,
    done: &mut HashSet<String>,
) -> Result<(), String> {
    let Some(info) = infos.get(name) else { return Ok(()) };
    if !done.insert(name.to_owned()) {
        return Ok(());
    }
    for reference in &info.references {
        publish(reference, infos, staging, done)?;
    }
    let target = Path::new(STORE).join(name);
    // Fecha fija, como hace Nix: algunos programas comparan fechas de archivos.
    epoch(&staging.join(name));
    fs::rename(staging.join(name), &target).map_err(|e| format!("{name}: {e}"))?;
    record(info)
}

/// Pone la fecha en 1 para todo el árbol, sin seguir enlaces.
fn epoch(path: &Path) {
    if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            epoch(&entry.path());
        }
    }
    if let Ok(c) = CString::new(path.as_os_str().as_bytes()) {
        let time = libc::timespec { tv_sec: 1, tv_nsec: 0 };
        unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), [time, time].as_ptr(), libc::AT_SYMLINK_NOFOLLOW) };
    }
}

const DATABASE: &str = "/nix/cairn";

/// Guarda las dependencias de cada paquete para poder limpiar después.
fn record(info: &NarInfo) -> Result<(), String> {
    fs::create_dir_all(DATABASE).map_err(|e| e.to_string())?;
    fs::write(format!("{DATABASE}/{}", info.name), info.references.join("\n")).map_err(|e| e.to_string())
}

/// Borra lo que ninguna versión guardada de ninguna cuenta necesita. `caller` es
/// el perfil de quien limpia, que cuenta aunque su HOME no sea el de /etc/passwd.
pub fn clean(caller: &Path) -> Result<(), String> {
    require_root()?;
    let _lock = lock()?;
    let mut pending = Vec::new();
    let accounts = fs::read_to_string("/etc/passwd").map_err(|e| e.to_string())?;
    let homes = accounts.lines().filter_map(|l| l.split(':').nth(5)).filter(|h| h.starts_with('/'));
    let profiles = homes.map(|h| Path::new(h).join(crate::profile::RELATIVE).join("generations"));
    for generations in profiles.chain([caller.to_owned()]) {
        let entries = match fs::read_dir(&generations) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => continue,
            // Ante la duda no se borra nada: otra cuenta podría estar usando algo.
            Err(e) => return Err(format!("{}: {e}", generations.display())),
        };
        for entry in entries {
            let manifest = entry.map_err(|e| e.to_string())?.path().join("manifest");
            let mut text = String::new();
            open_plain(&manifest)?.take(16 << 20).read_to_string(&mut text).map_err(|e| e.to_string())?;
            pending.extend(
                text.split_whitespace().filter_map(|w| w.strip_prefix("/nix/store/")).map(str::to_owned),
            );
        }
    }
    let mut live = HashSet::new();
    let mark = |mut pending: Vec<String>, live: &mut HashSet<String>| -> Result<(), String> {
        while let Some(name) = pending.pop() {
            if valid_name(&name) && present(&name) && live.insert(name.clone()) {
                pending.extend(references(&name)?);
            }
        }
        Ok(())
    };
    mark(pending, &mut live)?;
    // Los controladores gráficos se quedan mientras algún programa los use.
    if live.iter().any(|name| is_glvnd(name)) {
        let drivers = fs::read_link(GRAPHICS).ok().and_then(|p| Some(p.file_name()?.to_str()?.to_owned()));
        mark(drivers.into_iter().collect(), &mut live)?;
    } else {
        let _ = fs::remove_file(VENDOR);
        let _ = fs::remove_file(GRAPHICS);
    }
    let mut removed = 0;
    for entry in fs::read_dir(STORE).map_err(|e| e.to_string())?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // Solo se tocan paquetes que instaló este programa.
        if live.contains(&name) || !Path::new(DATABASE).join(&name).exists() {
            continue;
        }
        let trash = Path::new(STORE).join(".borrar");
        let _ = fs::remove_dir_all(&trash);
        let _ = fs::remove_file(&trash);
        fs::rename(entry.path(), &trash).map_err(|e| format!("{name}: {e}"))?;
        let _ = fs::remove_file(format!("{DATABASE}/{name}"));
        fs::remove_dir_all(&trash).or_else(|_| fs::remove_file(&trash)).map_err(|e| format!("{name}: {e}"))?;
        removed += 1;
    }
    println!("Paquetes que ya nadie usaba, borrados: {removed}");
    Ok(())
}
