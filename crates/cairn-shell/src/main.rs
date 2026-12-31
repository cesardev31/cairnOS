use std::process::ExitCode;

use cairn_shell::island::IslandMode;
use cairn_shell::scene::DesktopShell;

fn main() -> ExitCode {
    cairn_shell::clock::follow_system_zone();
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
               --island ESTADO    Con --render-ppm: reposo, temporizador, aviso, notificacion, avisos, sin-leer, calendario, ahora,\n\
                                  reloj (pestaña Temporizador) o bandeja\n\
               --dock ESTILO      Con --render-ppm: flotante, barra o lateral\n\
               --dock-hover N     Con --render-ppm: puntero sobre el icono N del dock\n\
               --dock-running ID  Con --render-ppm: añade ID como app abierta sin fijar\n\
               --launcher-view ID Con --launcher: completa, compacta o buscador\n\
               --launcher TEXTO   Con --render-ppm: lanzador abierto buscando TEXTO (\"\" = todo)\n\
               --previews N       Con --render-ppm: vistas previas de N ventanas de la Terminal\n\
               --panel PANEL      Con --render-ppm: control, energia o privacidad (--laptop: en un portátil)\n\
               --spaces N         Con --render-ppm: barra y panel con N escritorios\n\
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
        #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
        let catalog = cairn_shell::games::catalog();
        #[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
        let catalog = cairn_shell::apps::catalog();
        cairn_shell::app_icons::register_catalog(&catalog);
        if let Some(mode) = value("--dock") {
            let mode = match mode {
                "barra" => cairn_shell::dock::DockMode::FullBar,
                "lateral" => cairn_shell::dock::DockMode::Lateral,
                _ => cairn_shell::dock::DockMode::Floating,
            };
            let base = shell.dock.base_icon_px;
            shell.dock.set_mode(mode, base);
        }
        if let Some(id) = value("--dock-running") {
            let label = cairn_shell::apps::label_for(id, &catalog);
            shell.dock.sync_running(&[(id.to_string(), label, false)]);
        }
        if let Err(err) = stage_render(&mut shell, value("--island"), value("--dock-hover")) {
            eprintln!("cairn-shell: {err}");
            return ExitCode::FAILURE;
        }
        let launcher = value("--launcher").map(|query| {
            let mut state = cairn_shell::launcher::LauncherState::default();
            state.open(cairn_shell::launcher::View::from_id(value("--launcher-view").unwrap_or_default()), &catalog, true);
            if let Some(id) = value("--launcher-category") {
                state.show_category(cairn_shell::app_categories::Category::ALL.into_iter().find(|c| c.id() == id), &catalog);
            }
            for c in query.chars() {
                state.key(cairn_shell::launcher::LauncherKey::Text(c.to_string()), &catalog);
            }
            state.tick(0.0, true);
            state
        });
        let clock = ("15:00", "dom, 13 de dic");
        #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
        let canvas = match cairn_shell::text::FontText::new() {
            Ok(mut fonts) => {
                let mut canvas = cairn_shell::desktop_render::render_desktop(&shell, clock, &mut fonts);
                if let Some(mut state) = launcher {
                    let output = (shell.output_width, shell.output_height);
                    let dock = &shell.dock;
                    let button = dock
                        .index_of(cairn_shell::dock::LAUNCHER_ID)
                        .and_then(|i| dock.icon_rect(output, i))
                        .map_or((0.0, 0.0), |r| (r.x + r.w * 0.5, r.y + r.h * 0.5));
                    let place = cairn_shell::launcher::Place {
                        dock: dock.container_rect(output.0, output.1).into(),
                        mode: dock.mode,
                        button,
                    };
                    let pictures: std::rc::Rc<dyn cairn_shell::launcher::Pictures> =
                        std::rc::Rc::new(cairn_shell::games::shelf::Covers::default());
                    state.pictures = Some(pictures.clone());
                    // La primera vez pide las portadas; la segunda ya las tiene.
                    cairn_shell::launcher::draw(&mut canvas.clone(), &mut state, &catalog, &shell.theme, &place, false, &mut fonts);
                    pictures.wait();
                    state.refresh();
                    cairn_shell::launcher::draw(&mut canvas, &mut state, &catalog, &shell.theme, &place, false, &mut fonts);
                }
                if let Some(count) = value("--previews").and_then(|n| n.parse::<usize>().ok()) {
                    draw_previews(&mut canvas, &shell, count, &mut fonts);
                }
                if let Some(panel) = value("--panel") {
                    draw_quick(&mut canvas, &shell, panel, args.iter().any(|a| a == "--laptop"), &mut fonts);
                }
                if let Some(count) = value("--spaces").and_then(|n| n.parse::<usize>().ok()) {
                    draw_spaces(&mut canvas, &shell, count.max(1), &mut fonts);
                }
                canvas
            }
            Err(err) => {
                eprintln!("cairn-shell: {err}");
                return ExitCode::FAILURE;
            }
        };
        #[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
        let canvas = {
            let _ = launcher;
            cairn_shell::desktop_render::render_desktop(
                &shell,
                clock,
                &mut cairn_shell::desktop_render::NoText,
            )
        };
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
        "notificacion" | "avisos" | "sin-leer" => {
            use cairn_shell::island::Notice;
            let samples = [
                ("Brave", "Hola", "desde Brave", Some("navegador")),
                ("Terminal", "Compilación terminada", "cargo build en 42 s", Some("terminal")),
                ("Ajustes", "Tema cambiado", "Modo oscuro activado", Some("ajustes")),
                ("pacman", "Actualizaciones", "3 paquetes listos para instalar", None),
            ];
            for (id, (app, title, body, icon)) in samples.iter().enumerate().rev() {
                let notice = Notice {
                    id: id as u32 + 1,
                    app: app.to_string(),
                    title: title.to_string(),
                    body: body.to_string(),
                    icon: icon.map(String::from),
                };
                state.notify(notice, reduced);
            }
            match island {
                Some("avisos") => {
                    state.click_open(reduced);
                    state.apply(&IslandAction::Tab(IslandTab::Avisos), reduced);
                }
                Some("sin-leer") => {
                    state.advance(cairn_shell::island::NOTICE_SECS + 0.1, reduced);
                }
                _ => {}
            }
        }
        "calendario" | "ahora" | "reloj" | "bandeja" => {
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
                Some("calendario") => IslandTab::Calendar,
                Some("reloj") => IslandTab::Timer,
                Some("bandeja") => IslandTab::Bandeja,
                _ => IslandTab::Ahora,
            };
        }
        other => return Err(format!("estado de isla desconocido: {other}")),
    }
    if let Some(index) = dock_hover {
        let index: usize = index.parse().map_err(|_| format!("--dock-hover: {index}"))?;
        let output = (shell.output_width, shell.output_height);
        let dock = &mut shell.dock;
        let rect = dock.icon_rect(output, index).ok_or(format!("--dock-hover: no hay icono {index}"))?;
        let axis = dock.axis(output, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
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

/// Vistas previas de referencia: `count` ventanas de la Terminal con un
/// contenido de ejemplo (la última aún sin miniatura, como mientras llega).
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn draw_previews(
    canvas: &mut cairn_shell::paint::Canvas,
    shell: &DesktopShell,
    count: usize,
    text: &mut dyn cairn_shell::desktop_render::TextPainter,
) {
    use cairn_shell::desktop_render::TextStyle;
    use cairn_shell::paint::{Canvas, Color, Rect};
    use cairn_shell::previews::{self, PreviewPanel, WindowPreview};
    let (w, h) = (shell.output_width, shell.output_height);
    let index = shell.dock.index_of("terminal").unwrap_or(0);
    let anchor_x = shell.dock.icon_rect((w, h), index).map_or(w * 0.5, |r| r.x + r.w * 0.5);
    let lines = [
        ("cairn@cairnos:~$ ls", 0x9aa3ff),
        ("Documentos  Descargas  Imágenes  Música", 0xe6e8ff),
        ("cairn@cairnos:~$ git status", 0x9aa3ff),
        ("En la rama main", 0xe6e8ff),
        ("nada para hacer commit", 0x7ee0a3),
    ];
    let mut items = Vec::new();
    for i in 0..count {
        let image = (i + 1 < count || count == 1).then(|| {
            let mut window = Canvas::new(880, 560);
            window.fill_rounded(Rect::new(0.0, 0.0, 880.0, 560.0), 0.0, Color::hex(0x14162a));
            for (line, (content, color)) in lines.iter().enumerate().take(2 + i * 3 % 4) {
                let style = TextStyle { size_px: 26.0, weight: 400.0, display: false, color: Color::hex(*color) };
                text.draw(&mut window, 28.0, 56.0 + line as f32 * 40.0, content, style);
            }
            let mut bytes = vec![0u8; 880 * 560 * 4];
            window.write_argb8888(&mut bytes);
            previews::thumbnail(&bytes, 880, 560, 880 * 4, false)
        });
        items.push(WindowPreview {
            window: i as u64,
            title: format!("cairn@cairnos: ~/proyecto-{}", i + 1),
            minimized: i == 1,
            image: image.flatten(),
        });
    }
    let panel = PreviewPanel {
        side_x: None,
        margin: previews::surface_margin(shell.dock.reach()),
        app: "terminal".into(),
        label: "Terminal".into(),
        anchor_x,
        items,
        hover: Some(0),
    };
    let mut strip = Canvas::new(w as usize, previews::SURFACE_H as usize);
    previews::draw(&mut strip, &panel, text);
    let top = h - previews::surface_margin(shell.dock.reach()) as f32 - previews::SURFACE_H as f32;
    canvas.draw_canvas(&strip, 0, top as i32);
}

/// Isla derecha con uno de sus paneles abierto y datos de ejemplo.
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn draw_quick(
    canvas: &mut cairn_shell::paint::Canvas,
    shell: &DesktopShell,
    panel: &str,
    laptop: bool,
    text: &mut dyn cairn_shell::desktop_render::TextPainter,
) {
    use cairn_shell::control_panel::{self, Panel};
    use cairn_shell::topbar;
    let [portable, fixed] = control_panel::samples();
    let status = if laptop { portable } else { fixed };
    let (w, h) = (shell.output_width, shell.output_height);
    let accent = shell.theme.accent.into();
    let sensors = status.privacy.active();
    let model = topbar::TopbarModel {
        app: "Cairn", title: "", space_count: 1, active_space: 0, panel_open: false, sensors: &sensors, low_battery: false, update_available: false, battery: None,
    };
    let mut state = topbar::TopbarState::new();
    state.sync(&model, w, shell.island.rect(w).w, text, true);
    state.tick(1.0, true);
    let bar = topbar::draw(canvas, &state, &model, w, accent, text);
    let (panel, slot, confirm) = match panel {
        "energia" => (Panel::Power, topbar::POWER_SLOT, None),
        "confirmar" => (Panel::Confirm, topbar::POWER_SLOT, Some(cairn_shell::controls::Power::PowerOff)),
        "privacidad" => (Panel::Privacy, topbar::PRIVACY_SLOT, None),
        _ => (Panel::Control, topbar::CONTROL_SLOT, None),
    };
    let view = control_panel::View { status: &status, dark: true, do_not_disturb: false, confirm, reopen: true, bluetooth: None, clipboard: None };
    let layout = control_panel::layout(panel, &view, (w, h), bar.slots[slot], false);
    let mut anim = control_panel::Anim::default();
    anim.set(Some(panel), true);
    control_panel::draw(canvas, &layout, &anim, accent, text);
}

/// Barra con `count` escritorios y su panel abierto, con ventanas de ejemplo.
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
fn draw_spaces(
    canvas: &mut cairn_shell::paint::Canvas,
    shell: &DesktopShell,
    count: usize,
    text: &mut dyn cairn_shell::desktop_render::TextPainter,
) {
    use cairn_shell::paint::{Canvas, Rect};
    use cairn_shell::spaces_panel as panel;
    use cairn_shell::topbar;
    let (w, h) = (shell.output_width, shell.output_height);
    let accent = shell.theme.accent.into();
    let model = topbar::TopbarModel {
        app: "Terminal",
        title: "cairn@cairn: ~",
        space_count: count,
        active_space: 0,
        panel_open: true,
        sensors: &[],
        low_battery: false,
        update_available: false, battery: None,
    };
    let mut state = topbar::TopbarState::new();
    state.sync(&model, w, shell.island.rect(w).w, text, true);
    state.tick(1.0, true);
    let bar = topbar::draw(canvas, &state, &model, w, accent, text);
    let names: Vec<String> = (1..=count).map(|i| format!("Escritorio {i}")).collect();
    let spaces = names
        .iter()
        .enumerate()
        .map(|(i, name)| panel::PanelSpace {
            name,
            active: i == 0,
            windows: match i {
                0 => vec![
                    panel::ThumbWindow { rect: Rect::new(w * 0.08, h * 0.12, w * 0.42, h * 0.5), image: None, app: "terminal" },
                    panel::ThumbWindow { rect: Rect::new(w * 0.4, h * 0.2, w * 0.5, h * 0.55), image: None, app: "archivos" },
                ],
                1 => vec![panel::ThumbWindow { rect: Rect::new(0.0, 48.0, w, h - 140.0), image: None, app: "navegador" }],
                _ => vec![],
            },
        })
        .collect();
    let rows = vec![
        panel::PanelRow { id: "terminal", name: "Terminal", title: "cairn@cairn: ~" },
        panel::PanelRow { id: "archivos", name: "Archivos", title: "Documentos" },
    ];
    let layout = panel::layout((w, h), bar.switcher, count, rows.len());
    let model = panel::PanelModel { output: (w, h), spaces, rows, active_name: "Escritorio 1" };
    let mut anim = panel::PanelAnim::default();
    anim.set_open(true, true);
    anim.set_hover(panel::PanelHit::Activate(1), true);
    let mut wall = Canvas::new(320, (320.0 * h / w) as usize);
    cairn_shell::desktop_render::draw_wallpaper(&mut wall, &cairn_shell::desktop_render::LAGO_ALPINO);
    panel::draw(canvas, &layout, &model, &anim, accent, &wall, text);
}
