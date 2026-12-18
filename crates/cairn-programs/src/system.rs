//! Actualizar CairnOS (no los programas de la persona) desde el repositorio
//! firmado `[cairn]`.
//!
//! - `cairn system --check` mira si hay versión nueva sin pedir permisos: baja la
//!   base de datos del repositorio, comprueba su firma con la clave de
//!   `cairn-keyring` y compara con lo instalado.
//! - `cairn system` actualiza con pacman como administrador (`__system-update`).
//!   Con `CAIRN_STORE=1` cuenta su avance en líneas `@` para Ajustes.
//!
//! En la sesión live del USB no se actualiza: los cambios se perderían al apagar.
use crate::{net, progress};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, IsTerminal};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const MIRRORS: &str = "/etc/pacman.d/mirrorlist";
const KEYRING: &str = "/usr/share/pacman/keyrings/cairn.gpg";
const LOCAL: &str = "/var/lib/pacman/local";
const CACHE: &str = "/var/cache/pacman/pkg";
const REPO: &str = "cairn";
/// Paquetes que solo cambian de verdad al reiniciar (Bluetooth: sus servicios
/// los arranca cairn-init).
const BOOT: &[&str] = &["cairn-kernel", "cairn-boot", "cairn-bootloader", "cairn-bluetooth"];
/// Lo que sabe el sistema de las actualizaciones, para todas las cuentas. Lo
/// escribe `cairn system --watch` (servicio de cairn-init) y lo lee el
/// escritorio (`cairn_shell::settings::update::STATUS`).
pub const STATUS: &str = "/run/cairn-updates";
/// Cada cuánto se mira el repositorio; si no hay red, se reintenta antes.
const EVERY: Duration = Duration::from_secs(6 * 3600);
const RETRY: Duration = Duration::from_secs(15 * 60);
/// Al arrancar se espera un poco: la red tarda en estar.
const FIRST: Duration = Duration::from_secs(60);

const LIVE: &str = "en la sesión live del USB no se actualiza: los cambios se pierden al apagar. Instala CairnOS para actualizarlo";

/// ¿Arrancó como sesión live del USB?
pub fn live() -> bool {
    fs::read_to_string("/proc/cmdline").is_ok_and(|c| c.split_whitespace().any(|w| w == "cairn.live=1"))
}

/// Pares nombre → versión de archivos `desc` de pacman, uno tras otro.
fn versions(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut name = None;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        match line {
            "%NAME%" => name = lines.next().map(str::to_owned),
            "%VERSION%" => {
                if let (Some(n), Some(v)) = (name.take(), lines.next()) {
                    out.insert(n, v.to_owned());
                }
            }
            _ => {}
        }
    }
    out
}

/// Lo instalado según la base local de pacman.
fn installed() -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(LOCAL).into_iter().flatten().flatten() {
        if let Ok(text) = fs::read_to_string(entry.path().join("desc")) {
            all.extend(versions(&text));
        }
    }
    all
}

/// Primer servidor de la lista, con `$repo` y `$arch` ya puestos.
fn server(mirrorlist: &str) -> Option<String> {
    mirrorlist.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "Server").then(|| {
            value.trim().trim_end_matches('/').replace("$repo", REPO).replace("$arch", std::env::consts::ARCH)
        })
    })
}

/// `true` si `a` es más antigua que `b`, con la regla de pacman (`vercmp`).
fn older(a: &str, b: &str) -> Result<bool, String> {
    let out = Command::new("/usr/bin/vercmp").args([a, b]).output().map_err(|e| format!("vercmp: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().parse::<i32>().map_err(|_| "vercmp no respondió")? < 0)
}

/// Lo que ofrece hoy el repositorio, con la firma comprobada.
fn published() -> Result<BTreeMap<String, String>, String> {
    let mirrors = fs::read_to_string(MIRRORS).map_err(|e| format!("{MIRRORS}: {e}"))?;
    let base = server(&mirrors).ok_or("no hay ningún servidor en /etc/pacman.d/mirrorlist")?;
    let db = net::get(&format!("{base}/{REPO}.db"), 32 << 20)?;
    let sig = net::get(&format!("{base}/{REPO}.db.sig"), 64 << 10)?;
    let work = std::env::temp_dir().join(format!("cairn-system-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = (|| {
        let (db_path, sig_path) = (work.join("cairn.db"), work.join("cairn.db.sig"));
        fs::write(&db_path, &db).map_err(|e| e.to_string())?;
        fs::write(&sig_path, &sig).map_err(|e| e.to_string())?;
        let checked = Command::new("/usr/bin/gpgv")
            .arg("--homedir").arg(&work).args(["--keyring", KEYRING]).arg(&sig_path).arg(&db_path)
            .stdout(Stdio::null()).stderr(Stdio::null())
            .status()
            .map_err(|e| format!("gpgv: {e}"))?;
        if !checked.success() {
            return Err("la lista del repositorio no tiene una firma válida de CairnOS; no se usa".to_owned());
        }
        let out = Command::new("/usr/bin/bsdtar").arg("-xOf").arg(&db_path).output().map_err(|e| format!("bsdtar: {e}"))?;
        if !out.status.success() {
            return Err("la lista del repositorio está dañada".to_owned());
        }
        Ok(versions(&String::from_utf8_lossy(&out.stdout)))
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

/// `cairn system --check`: qué paquetes de CairnOS tienen versión nueva.
pub fn check() -> Result<(), String> {
    let store = progress::wanted();
    if live() {
        if store {
            println!("@en-vivo");
            return Ok(());
        }
        return Err(LIVE.into());
    }
    let newer = newer(&published()?)?;
    if store {
        newer.iter().for_each(|(n, a, b)| println!("@nueva {n} {a} {b}"));
        if newer.is_empty() {
            println!("@al-dia");
        }
    } else if newer.is_empty() {
        println!("✓ CairnOS está al día.");
    } else {
        println!("Hay una versión nueva de CairnOS:");
        newer.iter().for_each(|(n, a, b)| println!("  {n} {a} → {b}"));
        println!("Actualiza con: cairn system");
    }
    Ok(())
}

/// Paquetes con versión nueva: nombre, instalada y publicada.
fn newer(remote: &BTreeMap<String, String>) -> Result<Vec<(String, String, String)>, String> {
    let mut out = Vec::new();
    for (name, old) in installed() {
        if let Some(new) = remote.get(&name)
            && older(&old, new)?
        {
            out.push((name, old, new.clone()));
        }
    }
    Ok(out)
}

/// `checked SEGUNDOS` y una línea `nueva NOMBRE INSTALADA PUBLICADA` por paquete.
fn status_text(checked: u64, newer: &[(String, String, String)]) -> String {
    let mut text = format!("checked {checked}\n");
    for (name, old, new) in newer {
        text.push_str(&format!("nueva {name} {old} {new}\n"));
    }
    text
}

fn write_status(newer: &[(String, String, String)]) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let partial = format!("{STATUS}.new");
    let written = fs::write(&partial, status_text(now, newer)).and_then(|_| {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&partial, fs::Permissions::from_mode(0o644))?;
        fs::rename(&partial, STATUS)
    });
    match written {
        Ok(()) => println!("{{\"updates\":\"status\",\"newer\":{}}}", newer.len()),
        Err(e) => eprintln!("cairn system --watch: {STATUS}: {e}"),
    }
}

fn local_stamp() -> Option<std::time::SystemTime> {
    fs::metadata(LOCAL).and_then(|m| m.modified()).ok()
}

/// `cairn system --watch`: servicio del sistema. Mira solo si hay versión nueva
/// de CairnOS al arrancar y cada pocas horas, y lo deja en [`STATUS`] para el
/// escritorio de cada cuenta. Cuando se instala algo (cambia la base de pacman)
/// lo vuelve a comparar sin bajar nada.
pub fn watch() -> Result<(), String> {
    if live() {
        println!("{{\"updates\":\"live\"}}");
        // Nada que vigilar, pero sin salir: cairn-init lo volvería a arrancar.
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
    let mut remote: Option<BTreeMap<String, String>> = None;
    let mut next = std::time::Instant::now() + FIRST;
    let mut stamp = local_stamp();
    loop {
        let now = std::time::Instant::now();
        let mut compare = false;
        if now >= next {
            match published() {
                Ok(found) => {
                    remote = Some(found);
                    next = now + EVERY;
                    compare = true;
                }
                Err(e) => {
                    eprintln!("cairn system --watch: {e}");
                    next = now + RETRY;
                }
            }
        }
        let current = local_stamp();
        if current != stamp {
            stamp = current;
            compare = true;
        }
        if compare && let Some(remote) = &remote {
            match newer(remote) {
                Ok(list) => write_status(&list),
                Err(e) => eprintln!("cairn system --watch: {e}"),
            }
        }
        std::thread::sleep(Duration::from_secs(30));
    }
}

/// `cairn system`: pide permiso y actualiza.
pub fn update() -> Result<(), String> {
    if live() {
        return Err(LIVE.into());
    }
    let shell = stamp(SHELL);
    let done = if progress::wanted() {
        progress::step("buscar", "");
        match progress::sudo(&["__system-update".as_ref(), "--store".as_ref()])? {
            true => Ok(()),
            false => Err("no se confirmó la contraseña; CairnOS sigue como estaba".into()),
        }
    } else {
        let root = unsafe { libc::geteuid() } == 0;
        let mut command = Command::new(if root { "/usr/bin/cairn" } else { "/usr/bin/sudo" });
        if !root {
            command.arg("/usr/bin/cairn");
        }
        let status = command.arg("__system-update").status().map_err(|e| format!("sudo: {e}"))?;
        if status.success() { Ok(()) } else { Err("no se completó la actualización; CairnOS sigue como estaba".into()) }
    };
    // El escritorio nuevo entra ya: sin cerrar sesión ni perder ventanas.
    if done.is_ok() && stamp(SHELL) != shell {
        reload_shell();
    }
    done
}

const SHELL: &str = "/usr/bin/cairn-shell";

/// Identidad del archivo: pacman instala la versión nueva en otro inodo.
fn stamp(path: &str) -> Option<(u64, i64)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| (m.ino(), m.mtime()))
}

/// Pide a `cairn-session` que vuelva a abrir el shell (fondo, dock, barra) con el
/// programa nuevo. El compositor sigue, y con él todas las ventanas abiertas.
fn reload_shell() {
    let uid = unsafe { libc::geteuid() };
    if uid == 0 {
        return;
    }
    let runtime = format!("/run/user/{uid}");
    let asked = std::os::unix::net::UnixStream::connect(format!("{runtime}/cairn-session.sock")).and_then(|mut s| {
        use std::io::{Read, Write};
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        s.write_all(b"reload-shell\n")?;
        let mut reply = String::new();
        s.read_to_string(&mut reply)?;
        Ok(reply.starts_with("ok"))
    });
    if asked.is_ok() {
        return;
    }
    // Sesiones abiertas con la versión anterior de `cairn-session`, sin canal: su
    // vigilante reabre el shell si termina. Si nadie lo vigila no se toca.
    if !Path::new(&format!("{runtime}/cairn-shell-supervisor")).is_file() {
        return;
    }
    use std::os::unix::fs::MetadataExt;
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|p| p.parse::<i32>().ok()) else { continue };
        let mine = entry.metadata().is_ok_and(|m| m.uid() == uid);
        let shell = fs::read_to_string(entry.path().join("comm")).is_ok_and(|c| c.trim() == "cairn-shell");
        if mine && shell {
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }
}

/// Bytes de la caché de pacman, contando sus carpetas de descarga.
fn cached() -> u64 {
    fn walk(dir: &Path, depth: u8) -> u64 {
        fs::read_dir(dir).into_iter().flatten().flatten().map(|e| match e.metadata() {
            Ok(m) if m.is_dir() && depth > 0 => walk(&e.path(), depth - 1),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        }).sum()
    }
    walk(Path::new(CACHE), 1)
}

/// «Total Download Size:   1.50 MiB» → bytes.
fn download_size(line: &str) -> Option<u64> {
    let rest = line.strip_prefix("Total Download Size:")?;
    let mut words = rest.split_whitespace();
    let number: f64 = words.next()?.parse().ok()?;
    let unit = match words.next()? {
        "B" => 1.,
        "KiB" => 1024.,
        "MiB" => 1048576.,
        "GiB" => 1073741824.,
        _ => return None,
    };
    Some((number * unit) as u64)
}

/// «(2/5) upgrading cairn-desktop» → (2, 5).
fn counter(line: &str) -> Option<(u64, u64)> {
    let inner = line.trim_start().strip_prefix('(')?.split_once(')')?.0;
    let (a, b) = inner.split_once('/')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// Lo que hay que hacer para estrenar lo actualizado.
fn outcome(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> &'static str {
    let changed: Vec<&String> = after.iter().filter(|(n, v)| before.get(*n) != Some(v)).map(|(n, _)| n).collect();
    if changed.iter().any(|n| BOOT.contains(&n.as_str())) {
        "reiniciar"
    } else if changed.is_empty() {
        "nada"
    } else {
        "escritorio"
    }
}

/// `__system-update [--store]`, ya como administrador: pacman -Syu.
pub fn run_as_root(store: bool) -> Result<(), String> {
    if unsafe { libc::geteuid() } != 0 {
        return Err("hace falta ser administrador".into());
    }
    if live() {
        return Err(LIVE.into());
    }
    let before = installed();
    let mut command = Command::new("/usr/bin/pacman");
    command.args(["-Syu", "--noconfirm"]).env("LC_ALL", "C");
    let ok = if store { pacman_counting(command)? } else {
        println!("Buscando actualizaciones de CairnOS…");
        command.status().map_err(|e| format!("pacman: {e}"))?.success()
    };
    let after = installed();
    if !ok {
        return Err("no se completó la actualización; CairnOS sigue como estaba".into());
    }
    // Recién actualizado: el indicador del escritorio se apaga ya, sin esperar al vigilante.
    if Path::new(STATUS).exists() {
        write_status(&[]);
    }
    let what = outcome(&before, &after);
    if store {
        println!("@listo {what}");
    } else {
        println!("{}", match what {
            "reiniciar" => "✓ CairnOS está actualizado. El núcleo nuevo se usará la próxima vez que reinicies; si no arranca, vuelve solo al anterior.",
            "escritorio" => "✓ CairnOS está actualizado. El escritorio se recarga solo, sin cerrar tus ventanas.",
            _ => "✓ CairnOS ya estaba al día.",
        });
    }
    Ok(())
}

/// Ejecuta pacman leyendo su salida para contar en qué paso va.
fn pacman_counting(mut command: Command) -> Result<bool, String> {
    let (reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
    command.arg("--noprogressbar").stdin(Stdio::null()).stdout(writer.try_clone().map_err(|e| e.to_string())?).stderr(writer);
    let mut child = command.spawn().map_err(|e| format!("pacman: {e}"))?;
    drop(command);
    println!("@paso buscar");
    let downloading = Arc::new(AtomicBool::new(false));
    let mut total = 0;
    let mut watcher = None;
    let mut error = None;
    let stop = |watcher: &mut Option<std::thread::JoinHandle<()>>, flag: &AtomicBool| {
        flag.store(false, Ordering::Relaxed);
        if let Some(w) = watcher.take() {
            let _ = w.join();
        }
    };
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if let Some(size) = download_size(trimmed) {
            total = size;
        } else if trimmed.starts_with(":: Retrieving packages") {
            println!("@paso descargar");
            if total > 0 {
                downloading.store(true, Ordering::Relaxed);
                let (flag, start) = (downloading.clone(), cached());
                watcher = Some(std::thread::spawn(move || {
                    while flag.load(Ordering::Relaxed) {
                        println!("@descarga {} {total}", cached().saturating_sub(start).min(total));
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }));
            }
        } else if trimmed.contains("checking keys in keyring") || trimmed.contains("checking package integrity") {
            if watcher.is_some() {
                stop(&mut watcher, &downloading);
                println!("@descarga {total} {total}");
            }
            println!("@paso comprobar");
        } else if trimmed.starts_with(":: Processing package changes") {
            println!("@paso instalar");
        } else if let (Some((i, n)), true) = (counter(trimmed), trimmed.contains("upgrading ") || trimmed.contains("installing ")) {
            println!("@avance {}", (i.saturating_sub(1) * 1000 / n.max(1)).min(1000));
        } else if trimmed.starts_with(":: Running post-transaction hooks") {
            println!("@avance 1000");
            println!("@paso terminar");
        } else if let Some(e) = trimmed.strip_prefix("error: ") {
            error = Some(e.to_owned());
        }
    }
    stop(&mut watcher, &downloading);
    let status = child.wait().map_err(|e| e.to_string())?;
    if let (false, Some(e)) = (status.success(), error) {
        return Err(format!("pacman: {e}"));
    }
    if !status.success() && std::io::stdout().is_terminal() {
        eprintln!("pacman terminó con {status}");
    }
    Ok(status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names_and_versions_from_desc_files() {
        let text = "%FILENAME%\ncairn-desktop-1-1.pkg.tar.zst\n\n%NAME%\ncairn-desktop\n\n%VERSION%\n2026.12.17.0549-1\n\n%DESC%\nEscritorio\n\n%NAME%\ncairn-kernel\n\n%VERSION%\n7.3.8-1\n";
        let found = versions(text);
        assert_eq!(found["cairn-desktop"], "2026.12.17.0549-1");
        assert_eq!(found["cairn-kernel"], "7.3.8-1");
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn takes_the_first_server_with_repo_and_arch() {
        let list = "# comentario\n#Server = https://no/$repo\nServer = https://ejemplo/$repo/os/$arch/\nServer = https://otro\n";
        assert_eq!(server(list).as_deref(), Some(&*format!("https://ejemplo/cairn/os/{}", std::env::consts::ARCH)));
        assert_eq!(server("# nada\n"), None);
    }

    #[test]
    fn understands_pacman_progress_lines() {
        assert_eq!(download_size("Total Download Size:   1.50 MiB"), Some(1572864));
        assert_eq!(download_size("Total Download Size:  512.00 KiB"), Some(524288));
        assert_eq!(download_size("Total Installed Size:  1.00 MiB"), None);
        assert_eq!(counter("(2/5) upgrading cairn-desktop"), Some((2, 5)));
        assert_eq!(counter("( 1/12) checking keys in keyring"), Some((1, 12)));
        assert_eq!(counter("upgrading x"), None);
    }

    #[test]
    fn status_lists_each_newer_package() {
        let list = vec![("cairn-desktop".to_owned(), "1".to_owned(), "2".to_owned())];
        assert_eq!(status_text(7, &list), "checked 7\nnueva cairn-desktop 1 2\n");
        assert_eq!(status_text(7, &[]), "checked 7\n");
    }

    #[test]
    fn says_whether_to_restart_or_log_out() {
        let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<BTreeMap<_, _>>();
        let before = map(&[("cairn-desktop", "1"), ("cairn-kernel", "1")]);
        assert_eq!(outcome(&before, &before), "nada");
        assert_eq!(outcome(&before, &map(&[("cairn-desktop", "2"), ("cairn-kernel", "1")])), "escritorio");
        assert_eq!(outcome(&before, &map(&[("cairn-desktop", "2"), ("cairn-kernel", "2")])), "reiniciar");
    }
}
