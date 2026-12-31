//! `python3` del sistema, y con él los juegos de Windows.
//!
//! CairnOS no trae Python: es un programa más de cada cuenta, en su perfil. Pero
//! hay programas que lo buscan en `/usr/bin`, y Proton es uno: es un script de
//! Python que los lanzadores de juegos ejecutan con la ruta mínima. `/usr/bin/python3`
//! es este mismo `cairn`, que pasa la orden al Python de la cuenta.
//!
//! Proton además no está hecho para correr sobre el sistema: su `toolmanifest.vdf`
//! pide el entorno de Steam, con bibliotecas de 64 y de 32 bits. Steam se lo da; otros
//! lanzadores lo llaman a pelo y aquí fallaría. Se le da el de la app de Flathub de
//! Steam, que ya está instalado y al día: `/usr` es el suyo y todo lo demás (carpeta
//! personal, discos, `/tmp`, procesos) sigue siendo lo del equipo, porque el lanzador
//! vigila al juego y habla con él por ahí.
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const BWRAP: &str = "/usr/bin/bwrap";
const STEAM: &str = "com.valvesoftware.Steam";
const PLATFORM: &str = "org.freedesktop.Platform";
/// Lo que el entorno trae por su cuenta; del equipo no se ve.
const REPLACED: [&str; 8] = ["usr", "bin", "sbin", "lib", "lib64", "lib32", "etc", "app"];
/// De `/etc`, lo que es de este equipo. El resto (fuentes, certificados…) nombra
/// archivos de `/usr`, así que tiene que ser el del entorno.
const OWN_ETC: [&str; 9] = ["passwd", "group", "hosts", "resolv.conf", "nsswitch.conf", "localtime", "machine-id", "hostname", "mtab"];
/// Carpetas del controlador de la GPU que Mesa y los cargadores buscan reunidas.
const MERGED: [&str; 8] = ["vulkan/icd.d", "vulkan/implicit_layer.d", "vulkan/explicit_layer.d", "glvnd/egl_vendor.d", "egl/egl_external_platform.d", "OpenCL/vendors", "lib/dri", "lib/gbm"];
/// Fuentes del equipo dentro del entorno, y el archivo que las nombra: el suyo busca
/// las que prepara `flatpak run`, que aquí no interviene.
const FONTS: &str = "/app/fonts";
const FONTS_CONF: &str = "etc/fonts/conf.d/50-flatpak.conf";
const FONTS_TEXT: &str = "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n<fontconfig>\n  <cachedir>/usr/lib/fontconfig/cache</cachedir>\n  <dir>/app/fonts</dir>\n  <cachedir prefix=\"xdg\">fontconfig</cachedir>\n</fontconfig>\n";
/// Proton se cierra si se cierra `bwrap`. No vale `--die-with-parent`: también ata
/// `bwrap` a quien lo llamó, y si el lanzador lo hizo desde un hilo que termina, el
/// juego se cerraría solo.
const START: &str = "import ctypes, os, sys; ctypes.CDLL(None).prctl(1, 15); os.execv(sys.executable, ['python3'] + sys.argv[1:])";
const LIB64: &str = "/usr/lib/x86_64-linux-gnu";
/// Dentro, `/usr/lib/i386-linux-gnu` es un enlace a esta.
const LIB32: &str = "/app/lib/i386-linux-gnu";

/// Dentro, donde quedan los programas que solo existían abiertos por el lanzador.
const LOANS: &str = "/app/loans";

/// El entorno de Steam, tal como lo guarda Flatpak.
#[derive(Debug, PartialEq)]
struct Runtime {
    platform: PathBuf,
    lib32: PathBuf,
    gl: PathBuf,
    gl32: PathBuf,
    locale: Option<PathBuf>,
}

impl Runtime {
    /// Lo busca en las instalaciones de Flatpak, la de la cuenta primero.
    fn find(roots: &[PathBuf]) -> Option<Self> {
        roots.iter().find_map(|root| {
            let metadata = fs::read_to_string(root.join("app").join(STEAM).join("current/active/metadata")).ok()?;
            let version = metadata.lines().find_map(|l| l.strip_prefix("runtime="))?.rsplit('/').next()?.to_owned();
            let part = |name: &str| {
                // Sin enlaces: `active` cambia si Steam se actualiza con el juego abierto.
                fs::canonicalize(root.join("runtime").join(name).join("x86_64").join(&version).join("active/files")).ok()
            };
            Some(Self {
                platform: part(PLATFORM)?,
                lib32: part(&format!("{PLATFORM}.Compat.i386"))?,
                gl: part(&format!("{PLATFORM}.GL.default"))?,
                gl32: part(&format!("{PLATFORM}.GL32.default"))?,
                locale: part(&format!("{PLATFORM}.Locale")),
            })
        })
    }
}

/// ¿Es el `proton` de una herramienta de Steam que pide su entorno?
fn is_proton(script: &Path) -> bool {
    script.file_name().is_some_and(|n| n == "proton")
        && script.parent().and_then(|d| fs::read_to_string(d.join("toolmanifest.vdf")).ok()).is_some_and(|m| m.contains("require_tool_appid"))
}

/// Lo que hay en la raíz del equipo y sigue igual dentro.
fn host_root() -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = fs::read_dir("/").into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| !REPLACED.iter().any(|r| n == *r)))
        .collect();
    list.sort();
    list
}

/// Opciones de `bwrap` hasta la orden, sin ella. No se separan los procesos ni la
/// memoria compartida: dos llamadas a Proton sobre el mismo prefijo tienen que verse.
fn arguments(runtime: &Runtime, host: &[PathBuf], cache: Option<&Path>) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    let mut put = |words: &[&OsStr]| a.extend(words.iter().map(|w| w.to_os_string()));
    for path in host {
        match fs::read_link(path) {
            Ok(target) => put(&["--symlink".as_ref(), target.as_ref(), path.as_ref()]),
            Err(_) => put(&["--dev-bind-try".as_ref(), path.as_ref(), path.as_ref()]),
        }
    }
    put(&["--ro-bind".as_ref(), runtime.platform.as_ref(), "/usr".as_ref()]);
    for name in ["bin", "sbin", "lib", "lib64"] {
        put(&["--symlink".as_ref(), format!("usr/{name}").as_ref(), format!("/{name}").as_ref()]);
    }
    if let Some(locale) = &runtime.locale {
        put(&["--ro-bind".as_ref(), locale.as_ref(), "/usr/share/runtime/locale".as_ref()]);
    }
    put(&["--ro-bind".as_ref(), runtime.lib32.as_ref(), LIB32.as_ref()]);
    for (driver, lib) in [(&runtime.gl, LIB64), (&runtime.gl32, LIB32)] {
        let at = format!("{lib}/GL");
        put(&["--tmpfs".as_ref(), at.as_ref(), "--ro-bind".as_ref(), driver.as_ref(), format!("{at}/default").as_ref()]);
        for folder in MERGED {
            for entry in fs::read_dir(driver.join(folder)).into_iter().flatten().flatten() {
                let name = entry.file_name();
                put(&["--symlink".as_ref(), Path::new(&at).join("default").join(folder).join(&name).as_ref(), Path::new(&at).join(folder).join(&name).as_ref()]);
            }
        }
    }
    put(&["--tmpfs".as_ref(), "/etc".as_ref()]);
    for name in OWN_ETC {
        let path = format!("/etc/{name}");
        put(&["--ro-bind-try".as_ref(), path.as_ref(), path.as_ref()]);
    }
    for entry in fs::read_dir(runtime.platform.join("etc")).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if !OWN_ETC.iter().any(|o| name == *o) && name != "ld.so.cache" && name != "ld.so.conf" {
            put(&["--ro-bind-try".as_ref(), entry.path().as_ref(), Path::new("/etc").join(name).as_ref()]);
        }
    }
    if let Some(cache) = cache {
        put(&["--ro-bind".as_ref(), cache.as_ref(), "/etc/ld.so.cache".as_ref()]);
        if runtime.platform.join(FONTS_CONF).is_file() {
            put(&["--ro-bind-try".as_ref(), "/usr/share/fonts".as_ref(), FONTS.as_ref()]);
            put(&["--ro-bind".as_ref(), cache.with_file_name("fonts.conf").as_ref(), Path::new("/").join(FONTS_CONF).as_ref()]);
        }
    }
    a
}

/// Índice de bibliotecas con las del controlador de la GPU. Se rehace solo cuando
/// cambia el entorno: su nombre sale de las carpetas de Flatpak, una por versión.
fn index(runtime: &Runtime, directory: &Path) -> Result<PathBuf, String> {
    use sha2::{Digest, Sha256};
    let failed = |e: std::io::Error| format!("{}: {e}", directory.display());
    let mut hash = Sha256::new();
    for part in [&runtime.platform, &runtime.lib32, &runtime.gl, &runtime.gl32] {
        hash.update(part.as_os_str().as_encoded_bytes());
        hash.update([0]);
    }
    let name: String = hash.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
    let done = directory.join(format!("{name}.cache"));
    let fonts = directory.join("fonts.conf");
    if fs::read_to_string(&fonts).ok().as_deref() != Some(FONTS_TEXT) {
        fs::create_dir_all(directory).and_then(|_| fs::write(&fonts, FONTS_TEXT)).map_err(failed)?;
    }
    if done.is_file() {
        return Ok(done);
    }
    let work = directory.join(format!("{name}.{}", std::process::id()));
    fs::create_dir_all(&work).map_err(failed)?;
    fs::write(work.join("ld.so.conf"), format!("{LIB64}/GL/default/lib\n{LIB32}/GL/default/lib\n{LIB64}\n{LIB32}\n")).map_err(failed)?;
    let out = Command::new(BWRAP)
        .args(arguments(runtime, &[], None))
        .args(["--unshare-net", "--proc", "/proc", "--dev", "/dev", "--bind"]).arg(&work).arg("/out")
        .args(["--", "/usr/bin/ldconfig", "-X", "-f", "/out/ld.so.conf", "-C", "/out/ld.so.cache"])
        .output().map_err(|e| format!("bwrap: {e}"))?;
    let moved = fs::rename(work.join("ld.so.cache"), &done);
    let _ = fs::remove_dir_all(&work);
    if !out.status.success() || moved.is_err() {
        return Err(format!("no se pudo preparar el entorno de Steam: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    // Los de versiones anteriores ya no los usa nadie: el montaje guarda el suyo.
    for old in fs::read_dir(directory).into_iter().flatten().flatten().map(|e| e.path()) {
        if old != done && old.extension().is_some_and(|e| e == "cache") {
            let _ = fs::remove_file(old);
        }
    }
    Ok(done)
}

/// Un archivo que otro proceso tiene abierto: `/proc/<pid>/fd/<n>`, tal cual o
/// tras un enlace. `/proc/self` no cuenta: ese se hereda.
fn borrowed(path: &Path) -> Option<PathBuf> {
    let target = if path.starts_with("/proc") { path.to_path_buf() } else { fs::read_link(path).ok()? };
    let parts: Vec<&str> = target.to_str()?.split('/').collect();
    let number = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    matches!(parts[..], ["", "proc", pid, "fd", n] if number(pid) && number(n)).then_some(target)
}

/// Deja `file` abierto para el programa que sustituya a este.
fn inherited(file: fs::File) -> Result<std::os::fd::RawFd, String> {
    use std::os::fd::IntoRawFd;
    let fd = file.into_raw_fd();
    // SAFETY: `fd` es nuestro y sigue abierto; solo cambia su marca de cierre.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, 0) } < 0 {
        return Err(format!("fcntl: {}", std::io::Error::last_os_error()));
    }
    Ok(fd)
}

/// Cómo ver desde el entorno un archivo prestado.
#[derive(Debug, PartialEq)]
enum Loan {
    /// Está en el disco: vale su ruta de verdad.
    At(PathBuf),
    /// Solo existe abierto (memoria o ya borrado): se lleva el contenido.
    Only(PathBuf),
}

/// Hay lanzadores que dan el programa como un enlace a un archivo que tienen abierto,
/// para que nadie se lo cambie. El entorno es otro espacio de usuarios y desde él el
/// kernel no deja mirar los archivos de un proceso de fuera: Wine diría que no existe.
fn loan(path: &Path) -> Option<Loan> {
    use std::os::unix::fs::MetadataExt;
    let open = borrowed(path)?;
    let here = fs::metadata(&open).ok().filter(|m| m.is_file())?;
    let real = fs::read_link(&open).ok()?;
    let same = fs::metadata(&real).is_ok_and(|m| (m.dev(), m.ino()) == (here.dev(), here.ino()));
    Some(if same { Loan::At(real) } else { Loan::Only(open) })
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).ok_or_else(|| "falta HOME".into())
}

/// Pone Proton en el entorno de Steam. Solo vuelve si algo falla.
fn proton(home: &Path, args: &[OsString], satellite: Option<PathBuf>) -> Result<(), String> {
    let roots = [home.join(".local/share/flatpak"), PathBuf::from("/var/lib/flatpak")];
    let runtime = Runtime::find(&roots).ok_or(
        "los juegos de Windows usan el entorno de Steam, que no está instalado. Instálalo con: cairn install com.valvesoftware.Steam",
    )?;
    let cache = index(&runtime, &home.join(".cache/cairn/windows"))?;
    let mut c = Command::new(BWRAP);
    c.args(arguments(&runtime, &host_root(), Some(&cache)));
    // Wine dibuja por X11 si no se le pide Wayland, y la sesión no siempre lo tiene en marcha.
    if std::env::var_os("DISPLAY").is_none() && let (Some(satellite), Some(run)) = (satellite, std::env::var_os("XDG_RUNTIME_DIR")) {
        match crate::session_x11::display(&satellite, &Path::new(&run).join("cairn-x11"), crate::flatpak::activation_display) {
            Ok(number) => { c.env("DISPLAY", format!(":{number}")); }
            Err(e) => eprintln!("cairn: {e}"),
        }
    }
    // Python dejaría un `__pycache__` junto a Proton, y hay lanzadores que comparan su
    // carpeta con una lista y no lo abren si sobra un archivo.
    c.env("PYTHONDONTWRITEBYTECODE", "1");
    let mut args = args.to_vec();
    for (n, arg) in args.iter_mut().enumerate().skip(1) {
        match loan(Path::new(arg)) {
            Some(Loan::At(real)) => *arg = real.into(),
            Some(Loan::Only(open)) => {
                let name = Path::new(arg).file_name().map_or_else(|| "programa.exe".into(), OsStr::to_os_string);
                let file = fs::File::open(&open).map_err(|e| format!("{}: {e}", open.display()))?;
                let inside = Path::new(LOANS).join(n.to_string()).join(name);
                // Sin cerrarse al ejecutar `bwrap`, que es quien lo lee.
                let fd = inherited(file)?;
                c.arg("--ro-bind-data").arg(fd.to_string()).arg(&inside);
                *arg = inside.into();
            }
            None => {}
        }
    }
    c.args(["--", "/usr/bin/python3", "-c", START]).args(&args);
    Err(format!("bwrap: {}", c.exec()))
}

/// `python3 …`. Solo vuelve si no hay con qué ejecutarlo.
pub fn python(args: &[OsString], satellite: impl FnOnce() -> Option<PathBuf>) -> Result<(), String> {
    let home = home()?;
    if let Some(script) = args.first() && is_proton(Path::new(script)) {
        return proton(&home, args, satellite());
    }
    let own = home.join(".local/state/cairn/programs/current/bin/python3");
    if !own.exists() {
        return Err("Python no está instalado. Instálalo con: cairn install python3".into());
    }
    Err(format!("{}: {}", own.display(), Command::new(&own).args(args).exec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("cairn-windows-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn reconoce_solo_un_proton_que_pide_su_entorno() {
        let d = scratch("proton");
        let script = d.join("proton");
        fs::write(&script, "#!/usr/bin/env python3\n").unwrap();
        assert!(!is_proton(&script), "sin manifiesto es un script cualquiera");
        fs::write(d.join("toolmanifest.vdf"), "\"manifest\" { \"version\" \"2\" }").unwrap();
        assert!(!is_proton(&script));
        fs::write(d.join("toolmanifest.vdf"), "\"manifest\" { \"require_tool_appid\" \"4183110\" }").unwrap();
        assert!(is_proton(&script));
        assert!(!is_proton(&d.join("otro.py")));
        fs::remove_dir_all(d).unwrap();
    }

    /// Una instalación de Flatpak de mentira con `parts`.
    fn install(root: &Path, parts: &[&str]) {
        let app = root.join("app").join(STEAM).join("current/active");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("metadata"), "[Application]\nname=x\nruntime=org.freedesktop.Platform/x86_64/26.08\n").unwrap();
        for part in parts {
            fs::create_dir_all(root.join(format!("runtime/{PLATFORM}{part}/x86_64/26.08/active/files"))).unwrap();
        }
    }

    #[test]
    fn el_entorno_tiene_que_estar_entero() {
        let (a, b) = (scratch("falta"), scratch("entero"));
        install(&a, &["", ".Compat.i386", ".GL.default"]);
        assert_eq!(Runtime::find(std::slice::from_ref(&a)), None, "sin Vulkan de 32 bits no vale");
        install(&b, &["", ".Compat.i386", ".GL.default", ".GL32.default"]);
        let found = Runtime::find(&[a.clone(), b.clone()]).unwrap();
        assert!(found.platform.starts_with(fs::canonicalize(&b).unwrap()));
        assert_eq!(found.locale, None);
        for d in [a, b] { fs::remove_dir_all(d).unwrap(); }
    }

    #[test]
    fn el_equipo_se_ve_y_su_usr_no() {
        let d = scratch("opciones");
        install(&d, &["", ".Compat.i386", ".GL.default", ".GL32.default"]);
        let runtime = Runtime::find(std::slice::from_ref(&d)).unwrap();
        fs::create_dir_all(runtime.gl.join("vulkan/icd.d")).unwrap();
        fs::write(runtime.gl.join("vulkan/icd.d/intel.json"), "").unwrap();
        fs::create_dir_all(runtime.platform.join("etc")).unwrap();
        for name in ["fonts", "passwd"] { fs::write(runtime.platform.join("etc").join(name), "").unwrap(); }
        let text = arguments(&runtime, &["/home".into(), "/tmp".into()], None).iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        assert!(text.contains("--dev-bind-try /home /home --dev-bind-try /tmp /tmp"));
        assert!(text.contains(&format!("--ro-bind {} /usr ", runtime.platform.display())));
        assert!(text.contains(&format!("--symlink {LIB64}/GL/default/vulkan/icd.d/intel.json {LIB64}/GL/vulkan/icd.d/intel.json")));
        // La cuenta es la del equipo; las fuentes, las del entorno.
        assert!(text.contains("--ro-bind-try /etc/passwd /etc/passwd"));
        assert!(text.contains("etc/fonts /etc/fonts") && !text.contains("files/etc/passwd"));
        assert!(!text.contains("--unshare") && !text.contains("--die-with-parent"), "el lanzador tiene que ver los procesos del juego");
        assert!(host_root().iter().all(|p| p != Path::new("/usr") && p != Path::new("/etc")));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn los_archivos_que_presta_el_lanzador() {
        use std::os::fd::AsRawFd;
        let d = scratch("prestado");
        let (real, link) = (d.join("vc-14.exe"), d.join("vc.exe"));
        fs::write(&real, "MZ").unwrap();
        let file = fs::File::open(&real).unwrap();
        let open = PathBuf::from(format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd()));
        std::os::unix::fs::symlink(&open, &link).unwrap();
        // Con el archivo en su sitio se usa su ruta, llegue como enlace o directo.
        assert_eq!(loan(&link), Some(Loan::At(fs::canonicalize(&real).unwrap())));
        assert_eq!(loan(&open), Some(Loan::At(fs::canonicalize(&real).unwrap())));
        // Si otro ocupa su sitio, o ya no está, el bueno es el que está abierto.
        fs::remove_file(&real).unwrap();
        assert_eq!(loan(&link), Some(Loan::Only(open.clone())));
        fs::write(&real, "otro").unwrap();
        assert_eq!(loan(&link), Some(Loan::Only(open)));
        // Lo demás se queda como venía.
        for other in ["/install", "run", "/proc/self/fd/0", "/proc/1/status"] {
            assert_eq!(loan(Path::new(other)), None, "{other}");
        }
        assert_eq!(loan(&real), None);
        fs::remove_dir_all(d).unwrap();
    }
}
