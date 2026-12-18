//! El título, el foco y el semáforo solo deben invalidar la cabecera.
use cairn_shell::decoration::{self, FrameStyle, Fill};
use cairn_shell::desktop_render::NoText;
use cairn_theme::colors::{theme_vars, ThemeMode, Accent, DEFAULT_TRANSPARENCY_PCT};

#[test]
fn cambiar_titulo_foco_o_botones_conserva_el_fondo_del_marco() {
    let theme = theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
    for fill in [Fill::Glass, Fill::SolidBody, Fill::Solid] {
        let mut style = FrameStyle { title: "Terminal".into(), active: false, lights_hover: false, maximized: false, fill };
        let base = decoration::draw_frame_base(320, 200, &style, &theme, &mut NoText);
        style.title = "Otro comando".into();
        style.active = true;
        style.lights_hover = true;
        let changed = decoration::draw_frame_base(320, 200, &style, &theme, &mut NoText);
        assert_eq!(base.data, changed.data);
        let header = decoration::draw_header(320, &style, &theme, &mut NoText);
        assert_eq!((header.width, header.height), (320, decoration::TITLEBAR_H as usize));
        let mut combined = base;
        combined.draw_canvas(&header, decoration::MARGIN.left, decoration::MARGIN.top);
        assert_eq!(combined.data, decoration::draw_frame(320, 200, &style, &theme, &mut NoText).data);
    }
}

#[test]
#[ignore = "medición de CPU; ejecutar con --release --ignored --nocapture"]
fn coste_de_actualizar_una_cabecera() {
    let theme = theme_vars(ThemeMode::Dark, Accent::Indigo, DEFAULT_TRANSPARENCY_PCT, true);
    let style = FrameStyle { title: "Terminal".into(), active: true, lights_hover: false, maximized: false, fill: Fill::Glass };
    let begin = std::time::Instant::now();
    for _ in 0..12 {
        std::hint::black_box(decoration::draw_frame(1366, 768, &style, &theme, &mut NoText));
    }
    let full = begin.elapsed().as_secs_f64() * 1000.0 / 12.0;
    let begin = std::time::Instant::now();
    for _ in 0..12 {
        std::hint::black_box(decoration::draw_header(1366, &style, &theme, &mut NoText));
    }
    let header = begin.elapsed().as_secs_f64() * 1000.0 / 12.0;
    println!("{{\"full_frame_ms\":{full:.3},\"header_ms\":{header:.3},\"iterations\":12,\"width\":1366,\"height\":768,\"text\":false}}");
}
