//! El título, el foco y el semáforo solo deben invalidar la cabecera.
use cairn_shell::decoration::{self, Fill, FrameStyle};
use cairn_shell::desktop_render::NoText;
use cairn_theme::colors::{Accent, DEFAULT_TRANSPARENCY_PCT, ThemeMode, theme_vars};

#[cfg(feature = "wayland-layer-shell")]
#[test]
#[ignore = "genera vistas del renderizador en CAIRN_TAB_PREVIEW_DIR"]
fn vistas_de_la_barra_de_terminal() {
    use cairn_shell::{desktop_render::{TextPainter, TextStyle}, paint::{Canvas, Color, Rect}};
    let directory = std::path::PathBuf::from(std::env::var_os("CAIRN_TAB_PREVIEW_DIR").expect("directorio de vistas"));
    std::fs::create_dir_all(&directory).unwrap();
    let theme = theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
    let mut text = cairn_shell::text::FontText::new().unwrap();
    for count in [1, 2, 3] {
        let terminal_tabs = count > 1;
        let style = FrameStyle {
            title: "Terminal".into(), active: true, lights_hover: false,
            terminal_tabs, bare: false, maximized: false, fill: Fill::Glass,
            tabs: ["~/proyectos/cairnOS", "~/Documentos", "~/Descargas"].iter().take(count).map(|s| s.to_string()).collect(), tab: count - 1,
        };
        let header = decoration::header_height(terminal_tabs);
        let frame = decoration::draw_frame(780, 150 - header, &style, &theme, &mut text);
        let mut canvas = Canvas::new(frame.width, frame.height);
        canvas.fill_rect(Rect::new(0.0, 0.0, frame.width as f32, frame.height as f32), Color::hex(0x101126));
        canvas.draw_canvas(&frame, 0, 0);
        let top = decoration::MARGIN.top + header;
        canvas.fill_rect(Rect::new(decoration::MARGIN.left as f32, top as f32, 780.0, (150 - header) as f32), Color::hex(0x0e102c));
        text.draw(&mut canvas, (decoration::MARGIN.left + 20) as f32, (top + 30) as f32, "cesar@cairn  ~/proyectos/cairnOS  $", TextStyle { size_px: 13.0, weight: 500.0, display: false, color: Color::hex(0xb8bcff) });
        let mut bgra = vec![0; canvas.width * canvas.height * 4];
        canvas.write_argb8888(&mut bgra);
        for pixel in bgra.chunks_exact_mut(4) { pixel.swap(0, 2); }
        let file = std::fs::File::create(directory.join(format!("terminal-{count}-tabs.png"))).unwrap();
        let mut encoder = png::Encoder::new(file, canvas.width as u32, canvas.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&bgra).unwrap();
    }
}

#[test]
fn cambiar_titulo_foco_o_botones_conserva_el_fondo_del_marco() {
    let theme = theme_vars(
        ThemeMode::Dark,
        Accent::Indigo,
        DEFAULT_TRANSPARENCY_PCT,
        true,
    );
    for fill in [Fill::Glass, Fill::SolidBody, Fill::Solid] {
        let mut style = FrameStyle {
            title: "Terminal".into(),
            active: false,
            lights_hover: false, terminal_tabs: false, bare: false,
            maximized: false,
            fill, tabs: Vec::new(), tab: 0,
};
        let base = decoration::draw_frame_base(320, 200, &style, &theme, &mut NoText);
        style.title = "Otro comando".into();
        style.active = true;
        style.lights_hover = true;
        let changed = decoration::draw_frame_base(320, 200, &style, &theme, &mut NoText);
        assert_eq!(base.data, changed.data);
        let header = decoration::draw_header(320, &style, &theme, &mut NoText);
        assert_eq!(
            (header.width, header.height),
            (320, decoration::TITLEBAR_H as usize)
        );
        let mut combined = base;
        combined.draw_canvas(&header, decoration::MARGIN.left, decoration::MARGIN.top);
        assert_eq!(
            combined.data,
            decoration::draw_frame(320, 200, &style, &theme, &mut NoText).data
        );
    }
}

#[test]
#[ignore = "medición de CPU; ejecutar con --release --ignored --nocapture"]
fn coste_de_actualizar_una_cabecera() {
    let theme = theme_vars(
        ThemeMode::Dark,
        Accent::Indigo,
        DEFAULT_TRANSPARENCY_PCT,
        true,
    );
    let style = FrameStyle {
        title: "Terminal".into(),
        active: true,
        lights_hover: false, terminal_tabs: false, bare: false,
        maximized: false,
        fill: Fill::Glass, tabs: Vec::new(), tab: 0,
};
    let begin = std::time::Instant::now();
    for _ in 0..12 {
        std::hint::black_box(decoration::draw_frame(
            1366,
            768,
            &style,
            &theme,
            &mut NoText,
        ));
    }
    let full = begin.elapsed().as_secs_f64() * 1000.0 / 12.0;
    let begin = std::time::Instant::now();
    for _ in 0..12 {
        std::hint::black_box(decoration::draw_header(1366, &style, &theme, &mut NoText));
    }
    let header = begin.elapsed().as_secs_f64() * 1000.0 / 12.0;
    println!(
        "{{\"full_frame_ms\":{full:.3},\"header_ms\":{header:.3},\"iterations\":12,\"width\":1366,\"height\":768,\"text\":false}}"
    );
}

#[test]
fn estirar_el_centro_conserva_esquinas_sombras_y_relleno() {
    let map = |p: f32, source: usize, target: usize, leading: i32, trailing: i32| {
        if source == target {
            return p;
        }
        let (a, b) = (leading as f32, trailing as f32);
        if p < a {
            p
        } else if p >= target as f32 - b {
            source as f32 - (target as f32 - p)
        } else {
            a + (p - a) * (source as f32 - a - b) / (target as f32 - a - b)
        }
    };
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let theme = theme_vars(mode, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
        for fill in [Fill::Glass, Fill::SolidBody, Fill::Solid] {
            for (w, h, maximized, terminal_tabs, bare) in [
                (700, 500, false, false, false),
                (320, 160, false, false, false),
                (192, 400, true, false, false),
                (1366, 768, true, false, false),
                (780, 392, false, true, false),
                (1366, 700, true, true, false),
                (1366, 768, true, false, true),
                (780, 426, false, false, true),
            ] {
                let style = FrameStyle {
                    title: String::new(),
                    active: false,
                    lights_hover: false, terminal_tabs, bare,
                    maximized,
                    fill, tabs: Vec::new(), tab: 0,
};
                let (tw, th) = decoration::frame_template_size(w, h);
                let template = decoration::draw_frame_base(tw, th, &style, &theme, &mut NoText);
                let full = decoration::draw_frame_base(w, h, &style, &theme, &mut NoText);
                let [left, top, right, bottom] = decoration::FRAME_INSETS;
                let mut max_error = 0.0f32;
                let mut worst = (0, 0, 0, 0.0f32, 0.0f32);
                for y in 0..full.height {
                    let py = (map(y as f32 + 0.5, template.height, full.height, top, bottom) - 0.5)
                        .max(0.0);
                    let y0 = py as usize;
                    let y1 = (y0 + 1).min(template.height - 1);
                    let fy = py.fract();
                    for x in 0..full.width {
                        let px = (map(x as f32 + 0.5, template.width, full.width, left, right)
                            - 0.5)
                            .max(0.0);
                        let x0 = px as usize;
                        let x1 = (x0 + 1).min(template.width - 1);
                        let fx = px.fract();
                        for channel in 0..4 {
                            let sample =
                                |x: usize, y: usize| template.data[y * template.width + x][channel];
                            let a = sample(x0, y0) * (1.0 - fx) + sample(x1, y0) * fx;
                            let b = sample(x0, y1) * (1.0 - fx) + sample(x1, y1) * fx;
                            let value = a * (1.0 - fy) + b * fy;
                            let reference = full.data[y * full.width + x][channel];
                            let error = (value - reference).abs();
                            if error > max_error {
                                max_error = error;
                                worst = (x, y, channel, reference, value);
                            }
                        }
                    }
                }
                assert!(
                    max_error < 0.0001,
                    "{mode:?} {fill:?} {w}x{h}, error {max_error} at {worst:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "medición de redimensionado; ejecutar con --release --ignored --nocapture"]
fn coste_de_redimensionar_el_marco() {
    let theme = theme_vars(
        ThemeMode::Dark,
        Accent::Indigo,
        DEFAULT_TRANSPARENCY_PCT,
        true,
    );
    let style = FrameStyle {
        title: "Terminal".into(),
        active: true,
        lights_hover: false, terminal_tabs: false, bare: false,
        maximized: false,
        fill: Fill::Glass, tabs: Vec::new(), tab: 0,
};
    let start = std::time::Instant::now();
    for i in 0..12 {
        std::hint::black_box(decoration::draw_frame(
            1366 + i,
            768,
            &style,
            &theme,
            &mut NoText,
        ));
    }
    let full_ms = start.elapsed().as_secs_f64() * 1000.0;
    let start = std::time::Instant::now();
    let (tw, th) = decoration::FRAME_TEMPLATE;
    std::hint::black_box(decoration::draw_frame_base(
        tw,
        th,
        &style,
        &theme,
        &mut NoText,
    ));
    for i in 0..12 {
        std::hint::black_box(decoration::draw_header(
            1366 + i,
            &style,
            &theme,
            &mut NoText,
        ));
    }
    let template_ms = start.elapsed().as_secs_f64() * 1000.0;
    let (w, h) = decoration::canvas_size(1366, 768);
    let (tw, th) = decoration::canvas_size(tw, th);
    println!(
        "{{\"resize_frames\":12,\"full_ms\":{full_ms:.3},\"template_and_headers_ms\":{template_ms:.3},\"full_buffer_bytes\":{},\"template_buffer_bytes\":{}}}",
        w * h * 4,
        tw * th * 4
    );
}
