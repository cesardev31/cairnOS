//! Servicios que traen algunos programas (Docker). Los arranca `cairn-services`,
//! que corre como root; aquí solo se le avisa de que cambiaron los programas.
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const SOCKET: &str = "/run/cairn-services.sock";
/// Programas con servicio, como los conoce `cairn-services`.
const WITH_SERVICE: &[&str] = &["docker"];

/// Pide al gestor que vuelva a mirar lo instalado y cuenta qué pasó con los
/// servicios de `changed` (programas recién instalados, quitados o actualizados).
pub fn notify(changed: &[&str], installed: bool) {
    let relevant: Vec<&str> = changed.iter().copied().filter(|n| WITH_SERVICE.contains(n)).collect();
    if !relevant.is_empty() && installed {
        println!("Arrancando el servicio de {}…", relevant.join(", "));
    }
    let reply = ask();
    for name in relevant {
        let state = reply.as_ref().ok().and_then(|r| {
            r.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(' '))
        });
        match (state, installed) {
            (Some("en-marcha"), _) => println!("✓ El servicio de {name} está en marcha."),
            (Some("apagado"), true) => {
                println!("{name} necesita una cuenta de administrador para arrancar su servicio.")
            }
            (Some("apagado"), false) => println!("✓ Servicio de {name} parado."),
            (Some(_), _) => println!(
                "El servicio de {name} no arrancó. Detalles: sudo cat /var/log/cairn/{name}.log"
            ),
            (None, true) => println!(
                "Este CairnOS aún no arranca servicios: actualízalo desde Ajustes y reinicia."
            ),
            (None, false) => {}
        }
    }
}

fn ask() -> Result<String, String> {
    let mut stream = UnixStream::connect(SOCKET).map_err(|e| e.to_string())?;
    // Arrancar Docker la primera vez (preparar su carpeta) puede tardar.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(45)));
    stream.write_all(b"reload\n").map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    Ok(reply)
}
