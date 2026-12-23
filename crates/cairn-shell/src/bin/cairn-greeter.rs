//! Pantalla de inicio de sesión de CairnOS.
//!
//! `cairn-greeter --render-ppm RUTA [--at SEGUNDOS] [--state reposo|escribiendo|error|verificando] [--idioma ID]`
//! compone la escena en CPU (1280x800) para capturas de referencia.
fn main() {
    cairn_shell::clock::follow_system_zone();
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    if let Some(path) = value("--render-ppm") {
        #[cfg(all(target_os = "linux", feature = "fonts"))]
        {
            use cairn_shell::greeter::{Greeter, User};
            if let Some(l) = value("--idioma") {
                cairn_shell::i18n::set(&l);
            }
            let users = vec![
                User { name: "cairnuser".into(), display: "Cesar".into() },
                User { name: "invitado".into(), display: "Invitado".into() },
            ];
            let mut g = Greeter::new(users, "cairn".into(), "es".into());
            g.clock = ("15:42".into(), "mar, 15 de dic".into());
            let mut at: f32 = value("--at").and_then(|v| v.parse().ok()).unwrap_or(3.0);
            match value("--state").as_deref() {
                Some("escribiendo") => g.input("secreto", at - 0.1),
                Some("error") => {
                    g.input("x", 1.0);
                    g.submit(1.5);
                    g.verdict(false, at - 0.12);
                }
                Some("verificando") => {
                    g.input("secreto", 1.0);
                    g.submit(at - 0.3);
                }
                Some("entrando") => {
                    g.input("secreto", 1.0);
                    g.submit(1.5);
                    g.verdict(true, at - 0.35);
                    at = at.max(0.0);
                }
                _ => {}
            }
            let mut canvas = cairn_shell::paint::Canvas::new(1280, 800);
            let mut text = match cairn_shell::text::FontText::new() {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("cairn-greeter: {e}");
                    std::process::exit(1)
                }
            };
            g.paint(&mut canvas, &mut text, at);
            if let Err(e) = std::fs::write(&path, canvas.to_ppm()) {
                eprintln!("cairn-greeter: {e}");
                std::process::exit(1)
            }
            return;
        }
    }
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    if let Err(error) = cairn_shell::greeter_wayland::run() {
        eprintln!("cairn-greeter: {error}");
        std::process::exit(1)
    }
    #[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
    eprintln!("La pantalla de inicio requiere Wayland en Linux");
}
