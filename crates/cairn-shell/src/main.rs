use std::process::ExitCode;

use cairn_shell::island::IslandMode;
use cairn_shell::scene::DesktopShell;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Uso: cairn-shell [OPCIONES]\n\
             \n\
             Opciones:\n\
               --self-test        Ejecuta simulación del prototipo vertical (ventana, dock, isla, espacios, avisos)\n\
               --reduced-motion   Activa el modo de movimiento reducido\n\
               --frames N         Termina tras N cuadros confirmados (pruebas)\n\
               --render-ppm RUTA  Compone fondo, dock e isla en CPU y guarda un PPM 1920x1080\n\
               -h, --help         Muestra esta ayuda"
        );
        return ExitCode::SUCCESS;
    }

    let reduced_motion = args.iter().any(|a| a == "--reduced-motion");
    if let Some(index) = args.iter().position(|a| a == "--render-ppm") {
        let Some(path) = args.get(index + 1) else {
            eprintln!("cairn-shell: falta la ruta de --render-ppm");
            return ExitCode::FAILURE;
        };
        let shell = DesktopShell::new(1920.0, 1080.0, true);
        let clock = ("15:00", "dom, 13 de dic");
        #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
        let canvas = match cairn_shell::text::FontText::new() {
            Ok(mut fonts) => cairn_shell::desktop_render::render_desktop(&shell, clock, &mut fonts),
            Err(err) => {
                eprintln!("cairn-shell: {err}");
                return ExitCode::FAILURE;
            }
        };
        #[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
        let canvas = cairn_shell::desktop_render::render_desktop(
            &shell,
            clock,
            &mut cairn_shell::desktop_render::NoText,
        );
        if let Err(err) = std::fs::write(path, canvas.to_ppm()) {
            eprintln!("cairn-shell: {err}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    let self_test = args.iter().any(|a| a == "--self-test");

    let mut shell = DesktopShell::new(1920.0, 1080.0, reduced_motion);

    if self_test {
        shell.island.set_mode(
            IslandMode::Flash {
                text: String::from("Cairn listo"),
            },
            reduced_motion,
        );
        shell.island.click_open(reduced_motion);
        shell.dock.set_pointer_axis(Some(23.0), reduced_motion);
        let d2 = shell.spaces.add_space();
        shell.notifications.push(
            "cairn",
            "Sesión iniciada",
            "Escritorio listo a 1080p",
            reduced_motion,
        );
        for _ in 0..60 {
            shell.tick(16);
        }
        let surfaces = shell.build_surfaces();
        println!(
            "{{\"mode\":\"self-test\",\"reduced_motion\":{},\"surfaces\":{},\"spaces\":{},\"active_space\":\"{}\",\"island_h\":{:.1},\"banners\":{}}}",
            reduced_motion,
            surfaces.len(),
            shell.spaces.spaces.len(),
            d2,
            shell.island.height.value,
            shell.notifications.banners.len()
        );
        return ExitCode::SUCCESS;
    }

    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    {
        let frames = args
            .iter()
            .position(|a| a == "--frames")
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse().ok());
        let text: Box<dyn cairn_shell::desktop_render::TextPainter> =
            match cairn_shell::text::FontText::new() {
                Ok(fonts) => Box::new(fonts),
                Err(err) => {
                    eprintln!("cairn-shell: {err}; se dibuja sin texto");
                    Box::new(cairn_shell::desktop_render::NoText)
                }
            };
        match cairn_shell::wayland::run(reduced_motion, frames, text) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("cairn-shell: {err}");
                ExitCode::FAILURE
            }
        }
    }

    #[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
    {
        eprintln!(
            "cairn-shell: el cliente wlr-layer-shell solo compila en Linux con --features wayland-layer-shell."
        );
        eprintln!(
            "Usa --self-test o `cargo test -p cairn-shell` para validar el prototipo vertical."
        );
        ExitCode::from(1)
    }
}
