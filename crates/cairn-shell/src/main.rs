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
               --island ESTADO    Con --render-ppm: reposo, temporizador, aviso, ahora,\n\
                                  reloj (pestaña Temporizador) o bandeja\n\
               --dock-hover N     Con --render-ppm: puntero sobre el icono N del dock\n\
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
        let mut shell = DesktopShell::new(1920.0, 1080.0, true);
        let value = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .map(String::as_str)
        };
        if let Err(err) = stage_render(&mut shell, value("--island"), value("--dock-hover")) {
            eprintln!("cairn-shell: {err}");
            return ExitCode::FAILURE;
        }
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

/// Prepara el estado de la isla y del dock para una captura de referencia.
fn stage_render(
    shell: &mut DesktopShell,
    island: Option<&str>,
    dock_hover: Option<&str>,
) -> Result<(), String> {
    use cairn_shell::island::{IslandAction, IslandTab, RecentFile};
    let reduced = true;
    let state = &mut shell.island;
    match island.unwrap_or("reposo") {
        "reposo" => {}
        "temporizador" => {
            state.apply(&IslandAction::TimerPreset(300), reduced);
            state.advance(72.0, reduced);
        }
        "aviso" => state.flash("Copiado al portapapeles", reduced),
        "ahora" | "reloj" | "bandeja" => {
            state.apply(&IslandAction::TimerPreset(1500), reduced);
            state.advance(312.0, reduced);
            state.recent = ["informe-trimestral.odt", "cima-al-amanecer.png", "notas.txt", "build.rs"]
                .iter()
                .map(|name| RecentFile {
                    name: name.to_string(),
                    path: std::path::PathBuf::from(name),
                })
                .collect();
            state.click_open(reduced);
            state.tab = match island {
                Some("reloj") => IslandTab::Timer,
                Some("bandeja") => IslandTab::Bandeja,
                _ => IslandTab::Ahora,
            };
        }
        other => return Err(format!("estado de isla desconocido: {other}")),
    }
    if let Some(index) = dock_hover {
        let index: usize = index.parse().map_err(|_| format!("--dock-hover: {index}"))?;
        let dock = &mut shell.dock;
        let axis = index as f32 * (dock.base_icon_px + cairn_shell::dock::DOCK_GAP)
            + dock.base_icon_px * 0.5;
        dock.set_pointer_axis(Some(axis), false);
        for _ in 0..120 {
            dock.tick(1.0 / 60.0, false);
        }
        if let Some(item) = dock.items.get_mut(index) {
            item.running = true;
        }
        if let Some(item) = dock.items.get_mut(0) {
            item.running = true;
            item.minimized = true;
        }
    }
    Ok(())
}
