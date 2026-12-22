//! Servidor X11 de la sesión, compartido por las apps de Flathub.
//!
//! Lo arranca la primera app que lo necesita y sigue hasta que se cierra la
//! sesión (`xwayland-satellite` termina con el compositor). Así el `DISPLAY`
//! publicado en D-Bus vale siempre, y abrir o cerrar una app no afecta a otra.
//! A cambio, estas apps se ven entre ellas, como en cualquier escritorio X11;
//! los programas encerrados siguen con un servidor propio (`sandbox::x11`).
use std::fs;
use std::path::Path;

/// Número de pantalla del servidor, que arranca si no lo hay. `publish` se llama
/// solo al arrancarlo. El cerrojo evita dos servidores si se abren dos apps a la vez.
pub fn display(satellite: &Path, directory: &Path, publish: impl FnOnce(&str)) -> Result<String, String> {
    let failed = |e: std::io::Error| format!("X11: {e}");
    fs::create_dir_all(directory).map_err(failed)?;
    let lock = fs::File::create(directory.join("lock")).map_err(failed)?;
    lock.lock().map_err(failed)?;
    let state = directory.join("server");
    if let Some(number) = fs::read_to_string(&state).ok().and_then(|s| running(&s)) {
        return Ok(number);
    }
    let (child, number) = crate::sandbox::start_x11(satellite, directory, true)?;
    publish(&number);
    fs::write(&state, format!("{number} {}\n", child.id())).map_err(failed)?;
    Ok(number)
}

/// El servidor anotado (`número pid`), si sigue vivo. Un proceso terminado, o
/// zombi, no tiene línea de órdenes; uno ajeno con el mismo pid tiene otra.
fn running(state: &str) -> Option<String> {
    let (number, pid) = state.trim().split_once(' ')?;
    let (_, _) = (number.parse::<u32>().ok()?, pid.parse::<u32>().ok()?);
    let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<_> = line.split(|b| *b == 0).collect();
    let ours = args.iter().any(|a| a.ends_with(b"xwayland-satellite") || a.ends_with(b"xwayland-satellite-wrapped"))
        && args.contains(&format!(":{number}").as_bytes());
    (ours && Path::new(&format!("/tmp/.X11-unix/X{number}")).exists()).then(|| number.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;

    fn pid(directory: &Path) -> i32 {
        fs::read_to_string(directory.join("server")).unwrap().trim().split_once(' ').unwrap().1.parse().unwrap()
    }

    /// Abre dos «apps», mata el servidor y abre otra.
    fn check(satellite: &Path, directory: &Path) {
        let mut published = Vec::new();
        let first = display(satellite, directory, |n| published.push(n.to_owned())).unwrap();
        let one = pid(directory);
        let second = display(satellite, directory, |_| panic!("ya estaba publicado")).unwrap();
        assert_eq!((first.as_str(), one), (second.as_str(), pid(directory)));
        assert_eq!(published, [first.clone()]);
        UnixStream::connect(format!("/tmp/.X11-unix/X{first}")).unwrap();
        // No depende del grupo de procesos de quien lo abrió.
        assert_eq!(unsafe { libc::getsid(one) }, one);
        unsafe { libc::kill(one, libc::SIGKILL) };
        while !fs::read(format!("/proc/{one}/cmdline")).unwrap_or_default().is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut again = false;
        let third = display(satellite, directory, |_| again = true).unwrap();
        assert!(again && pid(directory) != one);
        unsafe { libc::kill(pid(directory), libc::SIGTERM) };
        for number in [first, third] {
            let _ = fs::remove_file(format!("/tmp/.X11-unix/X{number}"));
        }
    }

    #[test]
    fn las_apps_comparten_el_servidor_y_se_repone_si_cae() {
        let directory = std::env::temp_dir().join(format!("cairn-x11-prueba-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let satellite = directory.join("xwayland-satellite");
        fs::write(&satellite, "#!/usr/bin/env python3\nimport socket, sys, time\ns = socket.socket(socket.AF_UNIX)\ns.bind('/tmp/.X11-unix/X' + sys.argv[1][1:])\ns.listen()\ntime.sleep(20)\n").unwrap();
        fs::set_permissions(&satellite, fs::Permissions::from_mode(0o755)).unwrap();
        check(&satellite, &directory.join("run"));
        let _ = fs::remove_dir_all(directory);
    }

    /// Con el puente de verdad: `CAIRN_SATELLITE=/ruta/xwayland-satellite`.
    #[test]
    #[ignore = "necesita xwayland-satellite y una sesión Wayland"]
    fn con_el_puente_real() {
        let directory = std::env::temp_dir().join(format!("cairn-x11-real-{}", std::process::id()));
        check(Path::new(&std::env::var_os("CAIRN_SATELLITE").unwrap()), &directory);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn un_estado_viejo_no_vale() {
        for state in ["", "20", "20 abc", "x 1", &format!("20 {}", std::process::id())] {
            assert_eq!(running(state), None, "{state}");
        }
    }
}
