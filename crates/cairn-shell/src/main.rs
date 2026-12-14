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
               -h, --help         Muestra esta ayuda"
        );
        return ExitCode::SUCCESS;
    }

    let reduced_motion = args.iter().any(|a| a == "--reduced-motion");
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
        shell
            .notifications
            .push("cairn", "Sesión iniciada", "Escritorio listo a 1080p", reduced_motion);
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
        match cairn_shell::wayland::connect_and_inspect(&shell) {
            Ok(plan) => {
                for layer in plan {
                    eprintln!(
                        "cairn-shell [wlr-layer-shell]: namespace={} exclusive_zone={}",
                        layer.namespace, layer.exclusive_zone
                    );
                }
                ExitCode::SUCCESS
            }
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
        eprintln!("Usa --self-test o `cargo test -p cairn-shell` para validar el prototipo vertical.");
        ExitCode::from(1)
    }
}
