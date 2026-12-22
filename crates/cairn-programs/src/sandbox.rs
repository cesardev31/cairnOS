//! Entorno donde corren los programas que no son de CairnOS ni de Nixpkgs.
//!
//! Un `.deb` o un `.rpm` espera las bibliotecas de su distribución en `/usr/lib`.
//! Se le da una raíz aparte con las bibliotecas comunes, ya compiladas y firmadas
//! (las mismas con las que Nixpkgs abre los AppImage), y encima sus archivos. No
//! ve el sistema, ni los archivos ocultos de la cuenta, ni las demás aplicaciones.
use crate::apps::App;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BWRAP: &str = "/usr/bin/bwrap";
/// Carpeta del `xdg-open` de dentro, la primera del PATH.
const OPEN_DIR: &str = "/run/host/open";
/// `xdg-open` del programa, que se tapa con el propio (`/bin` apunta a `/usr/bin`).
const SYSTEM_XDG_OPEN: &str = "/usr/bin/xdg-open";

/// Piezas comunes a todos estos programas, en `/nix/store`.
#[derive(Debug, Clone, PartialEq)]
pub struct Base {
    pub rootfs: PathBuf,
    pub proxy: PathBuf,
    pub satellite: PathBuf,
    /// Bibliotecas de 32 bits (raíz de `steam-run-free`), si ya se instalaron.
    pub lib32: Option<PathBuf>,
    /// `libGL` y `libdrm` de 32 bits, que no trae la anterior.
    pub gl32: Vec<PathBuf>,
}

impl Base {
    fn glibc(&self) -> Result<PathBuf, String> {
        let loader = fs::read_link(self.rootfs.join("usr/lib64/ld-linux-x86-64.so.2")).map_err(|e| format!("bibliotecas de apoyo: {e}"))?;
        loader.ancestors().nth(2).map(Path::to_owned).ok_or_else(|| "bibliotecas de apoyo incompletas".into())
    }
}

/// Completa el árbol del programa con enlaces a las bibliotecas de apoyo. Donde
/// los dos traen el mismo archivo manda el del programa.
pub fn merge(tree: &Path, base: &Base, lib32: bool) -> Result<(), String> {
    let rootfs = &base.rootfs;
    let failed = |e: std::io::Error| format!("{}: {e}", tree.display());
    unmerge(tree);
    let usr = tree.join("usr");
    fs::create_dir_all(usr.join("lib64")).map_err(failed)?;
    // Todo lo de la raíz a `/usr`, y `lib` dentro de `lib64`, como en la de apoyo.
    for (from, to) in [("bin", "usr/bin"), ("sbin", "usr/sbin"), ("lib", "usr/lib64"), ("lib64", "usr/lib64"), ("usr/lib", "usr/lib64")] {
        let from = tree.join(from);
        if crate::package::real_dir(&from) {
            absorb(&from, &tree.join(to))?;
        }
    }
    let _ = fs::remove_file(usr.join("lib"));
    symlink("lib64", usr.join("lib")).map_err(failed)?;
    overlay(&usr, &rootfs.join("usr"))?;
    if !lib32 {
        return Ok(());
    }
    // Programas de 32 bits: sus bibliotecas en `/usr/lib32` y su cargador donde lo buscan.
    let extra = base.lib32.as_ref().ok_or("faltan las bibliotecas de 32 bits")?;
    for from in ["lib32", "usr/lib32"] {
        if crate::package::real_dir(&tree.join(from)) {
            absorb(&tree.join(from), &usr.join("lib32"))?;
        }
    }
    fs::create_dir_all(usr.join("lib32")).map_err(failed)?;
    overlay(&usr.join("lib32"), &extra.join("usr/lib32"))?;
    for package in &base.gl32 {
        for entry in fs::read_dir(package.join("lib")).into_iter().flatten().flatten() {
            let to = usr.join("lib32").join(entry.file_name());
            let real = fs::canonicalize(entry.path()).unwrap_or_default();
            if entry.file_name().to_string_lossy().contains(".so") && to.symlink_metadata().is_err() && crate::elf::is_32(&real) {
                symlink(entry.path(), to).map_err(failed)?;
            }
        }
    }
    let loader = fs::canonicalize(usr.join("lib32/ld-linux.so.2")).map_err(|_| "faltan las bibliotecas de 32 bits")?;
    // El `ldd` de la libc doble sabe leer los dos tamaños; Steam lo usa para comprobarse.
    if let Ok(ldd) = fs::canonicalize(extra.join("usr/bin/ldd")) {
        let at = usr.join("bin/ldd");
        if fs::read_link(&at).is_ok_and(|t| t.starts_with("/nix/store")) || at.symlink_metadata().is_err() {
            let _ = fs::remove_file(&at);
            symlink(ldd, at).map_err(failed)?;
        }
    }
    if usr.join("lib64/ld-linux.so.2").symlink_metadata().is_err() {
        symlink(loader, usr.join("lib64/ld-linux.so.2")).map_err(failed)?;
    }
    Ok(())
}

fn absorb(from: &Path, to: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", from.display());
    fs::create_dir_all(to).map_err(failed)?;
    for entry in fs::read_dir(from).map_err(failed)?.flatten() {
        let target = to.join(entry.file_name());
        if crate::package::real_dir(&target) && crate::package::real_dir(&entry.path()) {
            absorb(&entry.path(), &target)?;
        } else if target.symlink_metadata().is_err() {
            fs::rename(entry.path(), target).map_err(failed)?;
        }
    }
    fs::remove_dir_all(from).map_err(failed)
}

fn overlay(target: &Path, source: &Path) -> Result<(), String> {
    for entry in fs::read_dir(source).map_err(|e| format!("{}: {e}", source.display()))?.flatten() {
        let name = entry.file_name();
        let to = target.join(&name);
        if target.ends_with("usr") && (name == "lib" || name == "include") {
            continue;
        }
        if to.symlink_metadata().is_err() {
            symlink(entry.path(), &to).map_err(|e| format!("{}: {e}", to.display()))?;
        } else if crate::package::real_dir(&to) && entry.path().is_dir() {
            overlay(&to, &entry.path())?;
        }
    }
    Ok(())
}

/// Quita los enlaces que puso `merge`, para rehacerlos con otra versión.
fn unmerge(path: &Path) {
    for entry in fs::read_dir(path).into_iter().flatten().flatten() {
        let path = entry.path();
        if crate::package::real_dir(&path) {
            unmerge(&path);
        } else if fs::read_link(&path).is_ok_and(|t| t.starts_with("/nix/store")) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Archivo real del `xdg-open` que trae el programa, si lo trae: dentro solo
/// existe lo de `/nix/store`, que se ve en la misma ruta.
fn covered_xdg_open(tree: &Path) -> Option<PathBuf> {
    let link = tree.join(SYSTEM_XDG_OPEN.trim_start_matches('/'));
    let target = fs::canonicalize(&link).ok()?;
    if target.starts_with("/nix/store") {
        Some(target)
    } else if target.starts_with(tree) {
        target.strip_prefix(tree).ok().map(|p| Path::new("/").join(p))
    } else {
        None
    }
}

/// Raíz del encierro: los archivos del programa con las bibliotecas de apoyo.
fn root(c: &mut Command, base: &Base, tree: &Path, cache: &Path) -> Result<(), String> {
    let glibc = base.glibc()?;
    c.args(["--die-with-parent", "--unshare-ipc", "--unshare-pid", "--unshare-uts", "--unshare-cgroup-try", "--hostname", "cairn"]);
    c.args(["--ro-bind", "/nix", "/nix", "--ro-bind"]).arg(tree.join("usr")).arg("/usr");
    for (name, to) in [("bin", "usr/bin"), ("sbin", "usr/sbin"), ("lib", "usr/lib64"), ("lib64", "usr/lib64")] {
        c.args(["--symlink", to, &format!("/{name}")]);
    }
    if tree.join("usr/lib32").is_dir() {
        c.args(["--symlink", "usr/lib32", "/lib32"]);
    }
    if tree.join("opt").is_dir() {
        c.arg("--ro-bind").arg(tree.join("opt")).arg("/opt");
    }
    c.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/var", "--dir", "/var/tmp", "--dir", "/run", "--tmpfs", "/etc"]);
    // La libc de Nixpkgs busca el índice de bibliotecas en su propia carpeta.
    let etc = glibc.join("etc");
    c.arg("--tmpfs").arg(&etc);
    if cache.exists() {
        c.arg("--ro-bind").arg(cache).arg(etc.join("ld.so.cache"));
        c.arg("--ro-bind").arg(cache).arg("/etc/ld.so.cache");
    }
    // Los cargadores de 32 bits son de otra libc de Nixpkgs (i686, y la doble de `ldd`)
    // y cada uno lee el índice de su propia carpeta: sin él no ven `/usr/lib32` y los
    // programas de 32 bits creen que les faltan bibliotecas que sí están.
    for other in loader_roots(tree).into_iter().filter(|r| *r != glibc) {
        let etc = other.join("etc");
        if etc.is_dir() {
            c.arg("--tmpfs").arg(&etc);
            if cache.exists() {
                c.arg("--ro-bind").arg(cache).arg(etc.join("ld.so.cache"));
            }
        }
    }
    // `/etc`: lo del programa, lo común y unos pocos datos del equipo.
    let mut placed = std::collections::HashSet::<OsString>::from(["ld.so.cache".into(), "ld.so.conf".into()]);
    for name in ["passwd", "group", "hosts", "resolv.conf", "nsswitch.conf", "localtime", "machine-id", "os-release", "fonts", "ssl", "ca-certificates", "glvnd"] {
        placed.insert(name.into());
        c.args(["--ro-bind-try", &format!("/etc/{name}"), &format!("/etc/{name}")]);
    }
    for directory in [tree.join("etc"), base.rootfs.join("etc")] {
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            if placed.insert(entry.file_name()) {
                c.arg("--ro-bind-try").arg(entry.path()).arg(Path::new("/etc").join(entry.file_name()));
            }
        }
    }
    // Donde los programas de Nixpkgs buscan el controlador de la GPU.
    c.args(["--symlink", "/nix/graphics", "/run/opengl-driver"]);
    c.args(["--clearenv", "--setenv", "PATH", "/usr/bin:/usr/sbin", "--setenv", "LOCALE_ARCHIVE", "/usr/lib/locale/locale-archive"]);
    Ok(())
}

/// Carpetas del almacén de las libc cuyos cargadores puede usar el programa: los
/// de `/usr/lib32` y `/usr/lib64` y los que nombra `ldd`.
fn loader_roots(tree: &Path) -> Vec<PathBuf> {
    let usr = tree.join("usr");
    let mut paths: Vec<PathBuf> = ["lib32/ld-linux.so.2", "lib64/ld-linux.so.2", "lib64/ld-linux-x86-64.so.2"]
        .iter()
        .filter_map(|l| fs::canonicalize(usr.join(l)).ok())
        .collect();
    if let Ok(script) = fs::read_to_string(usr.join("bin/ldd")) {
        if let Some(list) = script.lines().find_map(|l| l.strip_prefix("RTLDLIST=")) {
            paths.extend(list.trim_matches('"').split_whitespace().map(PathBuf::from));
        }
    }
    let mut roots: Vec<PathBuf> = paths
        .iter()
        .filter(|p| p.starts_with("/nix/store"))
        .filter_map(|p| Some(Path::new("/nix/store").join(p.components().nth(3)?)))
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

/// Ejecuta una orden de preparación sin red; `out` es lo único que puede escribir.
/// Aún no hay índice de bibliotecas, así que se indica la carpeta.
fn prepare(base: &Base, tree: &Path, out: &Path, command: &[&OsStr]) -> Result<(), String> {
    let mut c = Command::new(BWRAP);
    root(&mut c, base, tree, Path::new("/nonexistent"))?;
    c.args(["--unshare-net", "--new-session", "--setenv", "HOME", "/tmp", "--setenv", "LD_LIBRARY_PATH", "/usr/lib64", "--bind"]).arg(out).arg("/out").args(["--chdir", "/out"]).args(command);
    let done = c.stdin(Stdio::null()).stdout(Stdio::null()).output().map_err(|e| format!("bwrap: {e}"))?;
    if done.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&done.stderr).lines().last().unwrap_or("falló la preparación").to_owned())
    }
}

/// Índice de bibliotecas: así cada programa prefiere las que trae en su carpeta.
pub fn index(base: &Base, tree: &Path, out: &Path) -> Result<(), String> {
    let mut list = String::from("/usr/lib64\n/usr/lib64/x86_64-linux-gnu\n");
    for name in ["pulseaudio", "nss"] {
        list += &format!("/usr/lib64/{name}\n");
    }
    if tree.join("usr/lib32").is_dir() {
        list += "/usr/lib32\n/usr/lib32/i386-linux-gnu\n";
    }
    fs::write(out.join("ld.so.conf"), list).map_err(|e| e.to_string())?;
    let args = ["/usr/sbin/ldconfig", "-X", "-f", "/out/ld.so.conf", "-C", "/out/ld.so.cache"];
    prepare(base, tree, out, &args.map(OsStr::new))
}

/// Un AppImage se abre a sí mismo; se le pide dentro del encierro y sin red.
pub fn open_appimage(base: &Base, file: &Path, work: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let (tree, out) = (work.join("vacio"), work.join("abierto"));
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    merge(&tree, base, false)?;
    let copy = out.join("app");
    fs::copy(file, &copy).and_then(|_| fs::set_permissions(&copy, fs::Permissions::from_mode(0o755))).map_err(|e| e.to_string())?;
    prepare(base, &tree, &out, &["/out/app", "--appimage-extract"].map(OsStr::new)).map_err(|e| format!("no se pudo abrir el AppImage: {e}"))?;
    let _ = fs::remove_file(copy);
    let inner = out.join("squashfs-root");
    if !crate::package::real_dir(&inner) {
        return Err("el AppImage está dañado".into());
    }
    crate::package::writable(&inner);
    Ok(inner)
}

/// Icono SVG a PNG de 256 puntos: el escritorio solo dibuja PNG.
pub fn rasterize(base: &Base, tree: &Path, svg: &Path, out: &Path) -> Result<(), String> {
    fs::copy(svg, out.join("icono.svg")).map_err(|e| e.to_string())?;
    let args = ["/usr/bin/rsvg-convert", "-w", "256", "-h", "256", "-a", "-o", "/out/icono.png", "/out/icono.svg"];
    prepare(base, tree, out, &args.map(OsStr::new))
}

/// Carpetas personales que se comparten, según `user-dirs.dirs`.
fn personal(home: &Path) -> Vec<PathBuf> {
    let text = fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    text.lines()
        .filter(|l| l.starts_with("XDG_"))
        .filter_map(|l| Some(home.join(l.split_once('=')?.1.trim_matches('"').strip_prefix("$HOME/")?)))
        // Nunca la carpeta personal entera ni algo oculto o fuera de ella.
        .filter(|p| {
            p != home
                && p.strip_prefix(home).is_ok_and(|r| {
                    r.components().all(|c| matches!(c, std::path::Component::Normal(n) if !n.as_encoded_bytes().starts_with(b".")))
                })
                && crate::package::real_dir(p)
        })
        .collect()
}

/// Fuentes de CairnOS para las herramientas de desarrollo, que ven la carpeta
/// personal real: se montan fuera de ella y se suman a la configuración común.
const HOST_FONTS: &str = "/run/host/fonts";
const FONTS: &str = "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n  <include ignore_missing=\"yes\">/etc/fonts/fonts.conf</include>\n  <dir>/run/host/fonts</dir>\n</fontconfig>\n";

/// Dónde busca órdenes una herramienta de desarrollo: lo que la sesión tiene en la
/// carpeta personal o en `/nix` (programas de `cairn`, `~/.local/bin`…), que
/// funciona dentro del encierro, y después lo del encierro. `/usr/bin` del
/// sistema no, porque dentro `/usr` es otro.
fn search_path(home: &Path, session: &str) -> String {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let defaults = [home.join(".local/bin"), home.join(".local/state/cairn/programs/current/bin")];
    for dir in std::env::split_paths(session).chain(defaults) {
        if (dir.starts_with(home) || dir.starts_with("/nix")) && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    let mut out: Vec<String> = dirs.iter().map(|d| d.to_string_lossy().into_owned()).collect();
    out.extend(["/usr/bin".into(), "/usr/sbin".into()]);
    out.join(":")
}

/// Ayudante que vive mientras dure el programa.
pub struct Helper(Child);
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for(path: &Path, child: &mut Child) -> bool {
    let limit = Instant::now() + Duration::from_secs(5);
    while Instant::now() < limit && child.try_wait().is_ok_and(|s| s.is_none()) {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Bus de sesión filtrado: portales y avisos, no los demás servicios.
/// Las herramientas de desarrollo además guardan sus sesiones en el llavero.
fn bus(base: &Base, run: &Path, development: bool) -> Option<(Helper, PathBuf)> {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;
    let path = run.join("bus");
    let mut child = Command::new(base.proxy.join("bin/xdg-dbus-proxy"));
    child
        .arg(address)
        .arg(&path)
        .args(["--filter", "--talk=org.freedesktop.portal.*", "--talk=org.freedesktop.Notifications", "--own=org.mpris.MediaPlayer2.*"]);
    if development {
        child.arg("--talk=org.freedesktop.secrets");
    }
    let mut child = child
        .stdin(Stdio::null())
        .spawn()
        .ok()?;
    let ready = wait_for(&path, &mut child);
    let helper = Helper(child);
    ready.then_some((helper, path))
}

/// Servidor X11 propio para un programa encerrado: termina con él y no comparte
/// ventanas ni teclado con los demás. Las apps de Flathub usan el de la sesión
/// (`session_x11`). `satellite` es el programa `xwayland-satellite`.
pub fn x11(satellite: &Path, run: &Path) -> Result<(Helper, String), String> {
    start_x11(satellite, run, false).map(|(child, number)| (Helper(child), number))
}

/// Arranca el servidor en el primer número libre. Con `detached` queda en su
/// propia sesión de procesos: no lo cierran Ctrl+C ni la terminal que abrió la app.
pub fn start_x11(satellite: &Path, run: &Path, detached: bool) -> Result<(Child, String), String> {
    let directory = Path::new("/tmp/.X11-unix");
    if !directory.is_dir() {
        // Como la deja cualquier sistema con X11: de todos, y cada cual borra solo lo suyo.
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir(directory).and_then(|_| fs::set_permissions(directory, fs::Permissions::from_mode(0o1777))).map_err(|e| format!("X11: {e}"))?;
    }
    let mut failures = 0;
    for number in 20..200 {
        let socket = directory.join(format!("X{number}"));
        if socket.exists() || Path::new(&format!("/tmp/.X{number}-lock")).exists() {
            continue;
        }
        let log = fs::File::create(run.join("x11.log")).map_err(|e| e.to_string())?;
        let mut command = Command::new(satellite);
        command.arg(format!(":{number}")); // La pantalla va primero: así la lee el puente.
        // El de Nix (equipos aún sin `cairn-x11`) trae su Xwayland, que corre fuera
        // del encierro, donde no existe /run/opengl-driver: sin estas rutas arranca
        // sin OpenGL (sin GLX) y apps como Steam no pueden abrir su ventana. El del
        // sistema usa el Mesa del sistema y no las necesita.
        let graphics = Path::new(crate::store::GRAPHICS);
        if satellite.starts_with("/nix") && graphics.join("lib").is_dir() {
            command
                .env("LD_LIBRARY_PATH", graphics.join("lib"))
                .env("LIBGL_DRIVERS_PATH", graphics.join("lib/dri"))
                .env("GBM_BACKENDS_PATH", graphics.join("lib/gbm"))
                .env("__EGL_VENDOR_LIBRARY_DIRS", "/etc/glvnd/egl_vendor.d");
        } else if !satellite.starts_with("/nix") {
            // Mesa del sistema va sin glvnd: Xwayland acelera con OpenGL ES, que
            // resuelve con el EGL de Mesa. Con OpenGL de escritorio libepoxy iría
            // al libGL de glvnd, sin proveedor, y caería a dibujar por software.
            command.args(["-glamor", "es"]);
        }
        if detached {
            use std::os::unix::process::CommandExt;
            // SAFETY: entre fork y exec solo se llama a setsid, que es segura ahí.
            unsafe {
                command.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
            }
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(|e| format!("X11: {e}"))?;
        let ready = wait_for(&socket, &mut child);
        if ready {
            return Ok((child, number.to_string()));
        }
        drop(Helper(child));
        failures += 1;
        if failures == 3 {
            break;
        }
    }
    let log = fs::read_to_string(run.join("x11.log")).unwrap_or_default();
    Err(format!("no se pudo preparar la compatibilidad con X11 ({})", log.lines().last().unwrap_or("sin detalle")))
}

/// Abre el programa y espera a que termine.
pub fn run(base: &Base, app: &App, directory: &Path, private: &Path, command: &[String]) -> Result<i32, String> {
    let env = |key: &str| std::env::var(key).ok().filter(|v| !v.is_empty());
    let home = PathBuf::from(env("HOME").ok_or("falta HOME")?);
    let orca = if app.name == "orca" && app.entry == "orca-ide" && env(crate::host::SOCKET_VAR).is_none() {
        Some(crate::orca_lock::Launch::prepare(if app.development { &home } else { private }, private)
            .map_err(|e| format!("Orca: no se pudo comprobar su cerrojo: {e}"))?)
    } else { None };
    let runtime = PathBuf::from(env("XDG_RUNTIME_DIR").unwrap_or_else(|| format!("/run/user/{}", unsafe { libc::getuid() })));
    let run = runtime.join(format!("cairn-app-{}", std::process::id()));
    fs::create_dir_all(&run).map_err(|e| e.to_string())?;
    let result = (|| {
        let mut c = Command::new(BWRAP);
        root(&mut c, base, &directory.join("tree"), &directory.join("ld.so.cache"))?;
        if !app.network {
            c.arg("--unshare-net");
        }
        let here = std::env::current_dir().ok();
        let visible = if app.development {
            // Herramienta de desarrollo: la carpeta personal real, con lo oculto
            // (configuración de git, llaves, agentes); las fuentes del sistema
            // aparte, para no crear nada dentro de ella.
            c.arg("--bind").arg(&home).arg(&home);
            fs::write(run.join("fonts.conf"), FONTS).map_err(|e| e.to_string())?;
            c.args(["--ro-bind-try", "/usr/share/fonts", HOST_FONTS]);
            c.arg("--ro-bind").arg(run.join("fonts.conf")).arg("/run/host/fonts.conf").args(["--setenv", "FONTCONFIG_FILE", "/run/host/fonts.conf"]);
            c.args(["--setenv", "PATH", &format!("{OPEN_DIR}:{}/bin:{}", crate::host::INSIDE, search_path(&home, &env("PATH").unwrap_or_default()))]);
            // Pasarela al sistema: `cairn host ORDEN` (ver host.rs).
            let socket = run.join("host.sock");
            let listener = std::os::unix::net::UnixListener::bind(&socket).map_err(|e| format!("pasarela: {e}"))?;
            std::thread::spawn(move || crate::host::serve(listener));
            let inside = Path::new(crate::host::INSIDE);
            c.arg("--bind").arg(&socket).arg(inside.join("host.sock"));
            c.arg("--setenv").arg(crate::host::SOCKET_VAR).arg(inside.join("host.sock"));
            if let Ok(me) = std::env::current_exe() {
                c.arg("--ro-bind").arg(me).arg(inside.join("bin/cairn"));
            }
            // Las órdenes de terminal siguen en la carpeta actual.
            here.filter(|d| !app.window && d.starts_with(&home))
        } else {
            // Su carpeta personal es propia; las de la cuenta, solo si tiene permiso.
            fs::create_dir_all(private).map_err(|e| e.to_string())?;
            c.arg("--bind").arg(private).arg(&home);
            c.args(["--setenv", "PATH", &format!("{OPEN_DIR}:/usr/bin:/usr/sbin")]);
            // Las fuentes de CairnOS y las de la cuenta: `/usr` es el del programa.
            let fonts = home.join(".local/share/fonts");
            c.arg("--ro-bind-try").arg("/usr/share/fonts").arg(fonts.join("cairn"));
            c.arg("--ro-bind-try").arg(&fonts).arg(fonts.join("cuenta"));
            if app.files {
                for path in personal(&home) {
                    c.arg("--bind").arg(&path).arg(&path);
                }
                c.arg("--ro-bind-try").arg(home.join(".config/user-dirs.dirs")).arg(home.join(".config/user-dirs.dirs"));
            }
            // Un archivo abierto desde fuera se comparte aunque no haya permiso general.
            for argument in command.iter().skip(1) {
                let path = here.as_ref().map_or_else(|| PathBuf::from(argument), |d| d.join(argument));
                if argument.starts_with('/') && path.is_file() && path.starts_with(&home) {
                    c.arg("--bind").arg(&path).arg(&path);
                }
            }
            // Las órdenes de terminal trabajan en la carpeta actual, si no es la personal entera.
            let visible = here.filter(|d| {
                !app.window && d.strip_prefix(&home).is_ok_and(|r| {
                    r.components().next().is_some_and(|f| !f.as_os_str().as_encoded_bytes().starts_with(b"."))
                })
            });
            if let Some(d) = &visible {
                c.arg("--bind").arg(d).arg(d);
            }
            visible
        };
        c.arg("--chdir").arg(visible.as_ref().unwrap_or(&home));
        c.args(["--dev-bind-try", "/dev/dri", "/dev/dri"]);
        for name in ["block", "bus", "class", "dev", "devices"] {
            c.args(["--ro-bind-try", &format!("/sys/{name}"), &format!("/sys/{name}")]);
        }
        let inner = PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }));
        c.arg("--perms").arg("0700").arg("--tmpfs").arg(&inner);
        let mut helpers = Vec::new();
        if let Some(display) = env("WAYLAND_DISPLAY") {
            c.arg("--bind-try").arg(runtime.join(&display)).arg(inner.join("wayland-0"));
            c.args(["--setenv", "WAYLAND_DISPLAY", "wayland-0", "--setenv", "XDG_SESSION_TYPE", "wayland"]);
        }
        c.arg("--bind-try").arg(runtime.join("pulse")).arg(inner.join("pulse"));
        // El agente de llaves SSH de la sesión, para `git push` y compañía.
        if let Some(agent) = env("SSH_AUTH_SOCK").filter(|_| app.development).map(PathBuf::from) {
            let to = agent.strip_prefix(&runtime).map_or_else(|_| agent.clone(), |r| inner.join(r));
            if agent.exists() && !to.starts_with(&home) {
                c.arg("--bind").arg(&agent).arg(&to).arg("--setenv").arg("SSH_AUTH_SOCK").arg(&to);
            }
        }
        if let Some((helper, path)) = bus(base, &run, app.development) {
            helpers.push(helper);
            c.arg("--bind").arg(path).arg(inner.join("bus"));
            c.arg("--setenv").arg("DBUS_SESSION_BUS_ADDRESS").arg(format!("unix:path={}", inner.join("bus").display()));
        }
        if app.x11 {
            let (helper, number) = x11(&base.satellite, &run)?;
            helpers.push(helper);
            c.args(["--bind", &format!("/tmp/.X11-unix/X{number}"), &format!("/tmp/.X11-unix/X{number}"), "--setenv", "DISPLAY", &format!(":{number}")]);
        }
        c.arg("--setenv").arg("HOME").arg(&home).arg("--setenv").arg("XDG_RUNTIME_DIR").arg(&inner);
        for (key, value) in std::env::vars() {
            if matches!(key.as_str(), "USER" | "LOGNAME" | "TERM" | "COLORTERM" | "XCURSOR_THEME" | "XCURSOR_SIZE" | "XDG_CURRENT_DESKTOP")
                || key == "LANG"
                || key.starts_with("LC_")
            {
                c.args(["--setenv", &key, &value]);
            }
        }
        for (key, value) in [
            ("SHELL", "/usr/bin/bash"),
            ("XDG_DATA_DIRS", "/usr/share"),
            ("XDG_CONFIG_DIRS", "/etc/xdg"),
            ("__EGL_VENDOR_LIBRARY_DIRS", "/etc/glvnd/egl_vendor.d"),
            ("ELECTRON_OZONE_PLATFORM_HINT", "auto"),
            ("MOZ_ENABLE_WAYLAND", "1"),
            ("GTK_USE_PORTAL", "1"),
            ("QT_QPA_PLATFORM", "wayland;xcb"),
        ] {
            c.args(["--setenv", key, value]);
        }
        if let Some(d) = &app.appdir {
            c.args(["--setenv", "APPDIR", d]);
        }
        // Enlaces al navegador del sistema: `xdg-open` dentro es el propio cairn (open.rs).
        let open_socket = run.join("open.sock");
        if let (Ok(listener), Ok(me)) = (std::os::unix::net::UnixListener::bind(&open_socket), std::env::current_exe()) {
            std::thread::spawn(move || crate::open::serve(listener));
            c.arg("--ro-bind").arg(&me).arg(Path::new(OPEN_DIR).join("xdg-open"));
            // Algunas (Orca) reordenan el PATH con `/usr/bin` delante: si el
            // programa trae su propio `xdg-open`, que no ve el navegador, se tapa.
            // bwrap no monta sobre un enlace: se tapa su destino en `/nix/store`.
            if let Some(target) = covered_xdg_open(&directory.join("tree")) {
                c.arg("--ro-bind").arg(&me).arg(target);
            }
            c.arg("--bind").arg(&open_socket).arg(inner.join("cairn-open.sock"));
            c.arg("--setenv").arg(crate::open::SOCKET_VAR).arg(inner.join("cairn-open.sock"));
        }
        // Chromium y Electron anteriores eligen X11 si no se les dice otra cosa.
        let (program, rest) = command.split_first().ok_or("falta la orden")?;
        c.arg("--").arg(program);
        if app.chromium {
            c.arg("--ozone-platform=wayland");
        }
        c.args(rest);
        let mut child = c.spawn().map_err(|e| format!("bwrap: {e}"))?;
        let status = if let Some(orca) = orca { orca.wait(&mut child) } else { child.wait() }
            .map_err(|e| format!("bwrap: {e}"))?;
        drop(helpers);
        Ok(status.code().unwrap_or(128))
    })();
    let _ = fs::remove_dir_all(&run);
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn tapa_el_xdg_open_del_programa() {
        let tree = std::env::temp_dir().join(format!("cairn-xdg-{}", std::process::id()));
        let bin = tree.join("usr/bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(super::covered_xdg_open(&tree), None);
        std::fs::write(bin.join("xdg-open"), b"#!/bin/sh").unwrap();
        assert_eq!(super::covered_xdg_open(&tree).as_deref(), Some(std::path::Path::new("/usr/bin/xdg-open")));
        std::fs::remove_dir_all(&tree).unwrap();
    }

    use super::*;

    #[test]
    fn development_tools_find_the_account_commands() {
        let home = Path::new("/home/ana");
        let path = search_path(home, "/home/ana/.nvm/bin:/usr/bin:/nix/store/x-git/bin:/home/ana/.local/bin:/bin");
        assert_eq!(path, "/home/ana/.nvm/bin:/nix/store/x-git/bin:/home/ana/.local/bin:/home/ana/.local/state/cairn/programs/current/bin:/usr/bin:/usr/sbin");
    }
}
