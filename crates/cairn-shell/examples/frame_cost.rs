//! Milisegundos de CPU por cuadro de las islas y del panel de escritorios.
//! `cargo run --release -p cairn-shell --features wayland-layer-shell --example frame_cost`
fn main() {
    use cairn_shell::{paint::{Canvas, Color}, text::FontText, topbar::{self, TopbarModel, TopbarState}};
    use std::time::Instant;
    let mut text = FontText::new().unwrap();
    for w in [1280usize, 1920, 2560] {
        let mut s = TopbarState::new();
        let m = |t| TopbarModel { app: "Navegador", title: t, space_count: 3, active_space: 1, panel_open: false, sensors: &[], low_battery: false, update_available: false, battery: None };
        s.sync(&m("uno"), w as f32, 190., &mut text, false);
        let mut out = vec![0u8; w * 236 * 4];
        let mut t = [0f64; 4];
        let n = 60;
        for i in 0..n {
            if i % 20 == 0 { s.sync(&m(if i % 40 == 0 { "Un título bastante largo de una página" } else { "otro" }), w as f32, 190., &mut text, false); }
            s.tick(1. / 60., false);
            let a = Instant::now();
            let mut c = Canvas::new(w, 236);
            let b = Instant::now();
            topbar::draw(&mut c, &s, &m("x"), w as f32, Color::hex(0x6366f1), &mut text);
            let d = Instant::now();
            c.write_argb8888(&mut out);
            let e = Instant::now();
            for (k, v) in [b - a, d - b, e - d, e - a].iter().enumerate() { t[k] += v.as_secs_f64() * 1000. / n as f64; }
        }
        println!("{w}: lienzo {:.2} dibujo {:.2} conversión {:.2} total {:.2}", t[0], t[1], t[2], t[3]);
    }
    use cairn_shell::{paint::Rect, spaces_panel::{self as sp, PanelAnim, PanelModel, PanelRow, PanelSpace, ThumbWindow}};
    for (w, h) in [(1280usize, 800usize), (1920, 1080)] {
        let (fw, fh) = (w as f32, h as f32);
        let l = sp::layout((fw, fh), Rect::new(44., 11., 90., 26.), 3, 3);
        let mut wall = Canvas::new(l.thumbs[0].w as usize, l.thumbs[0].h as usize);
        cairn_shell::desktop_render::draw_wallpaper(&mut wall, cairn_shell::desktop_render::current_wallpaper());
        let shot = Canvas::new(400, 250);
        let win = |image| ThumbWindow { rect: Rect::new(100., 100., 800., 500.), image, app: "terminal" };
        let model = PanelModel {
            output: (fw, fh),
            spaces: (0..3).map(|i| PanelSpace { name: "Escritorio", active: i == 0, windows: vec![win(Some(&shot)), win(None)] }).collect(),
            rows: (0..3).map(|_| PanelRow { id: "terminal", name: "Terminal", title: "~/proyectos" }).collect(),
            active_name: "Escritorio 1",
        };
        let mut anim = PanelAnim::default();
        anim.set_open(true, false);
        let mut out = vec![0u8; w * h * 4];
        let (mut draw_ms, mut write_ms) = (0f64, 0f64);
        for _ in 0..20 {
            anim.tick(1. / 60., false);
            let a = Instant::now();
            let mut c = Canvas::new(w, h);
            sp::draw(&mut c, &l, &model, &anim, Color::hex(0x6366f1), &wall, &mut text);
            let b = Instant::now();
            c.write_argb8888(&mut out);
            draw_ms += (b - a).as_secs_f64() * 50.;
            write_ms += b.elapsed().as_secs_f64() * 50.;
        }
        println!("panel {w}x{h}: dibujo {draw_ms:.2} conversión {write_ms:.2} total {:.2}", draw_ms + write_ms);
    }
    use cairn_shell::launcher::{self, LauncherState, Place, View};
    let catalog = cairn_shell::apps::catalog();
    let theme = cairn_shell::preferences::theme(&cairn_shell::preferences::Desktop::default());
    for (w, h) in [(1280usize, 800usize), (1920, 1080)] {
        for view in [View::Full, View::Compact, View::Search] {
            let dock = Rect::new(w as f32 * 0.3, h as f32 - 76., w as f32 * 0.4, 64.);
            let place = Place { dock, mode: cairn_shell::dock::DockMode::Floating, button: (w as f32 * 0.65, h as f32 - 44.) };
            let mut state = LauncherState::default();
            state.open(view, &catalog, false);
            let mut out = vec![0u8; w * h * 4];
            let (mut first, mut draw_ms, mut write_ms) = (0f64, 0f64, 0f64);
            for i in 0..21 {
                state.tick(1. / 60., false);
                let a = Instant::now();
                let mut c = Canvas::new(w, h);
                launcher::draw(&mut c, &mut state, &catalog, &theme, &place, true, &mut text);
                let b = Instant::now();
                c.write_argb8888(&mut out);
                if i == 0 {
                    first = a.elapsed().as_secs_f64() * 1000.;
                    continue;
                }
                draw_ms += (b - a).as_secs_f64() * 50.;
                write_ms += b.elapsed().as_secs_f64() * 50.;
            }
            println!("caja {view:?} {w}x{h}: primero {first:.2} dibujo {draw_ms:.2} conversión {write_ms:.2} total {:.2}", draw_ms + write_ms);
        }
    }
}
