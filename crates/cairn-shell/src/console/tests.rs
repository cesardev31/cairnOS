use super::*;
use crate::controls::Level;
use crate::games::{Art, Source};

fn game(n: usize) -> Game {
    Game {
        id: format!("juego-{n}"),
        name: format!("Juego {n}"),
        source: Source::Steam,
        exec: vec!["juego".into()],
        dir: None,
        windows: Vec::new(),
        last_played: 1000 - n as u64,
        size: 0,
        art: Art::default(),
        hidden: false,
    }
}

fn open(window: u32, game: Option<usize>) -> Open {
    Open { window, game: game.map(|n| format!("juego-{n}")), title: format!("Ventana {window}") }
}

fn console(games: usize) -> Console {
    let mut c = Console::new((0..games).map(game).collect(), &Default::default());
    c.set_status(Status {
        volume: Some(Level { percent: 50, muted: false }),
        brightness: Some(10),
        can_power: true,
        can_suspend: true,
        ..Status::default()
    });
    c
}

/// Pulsa varios seguidos y devuelve lo que pidieron.
fn press(c: &mut Console, buttons: &[Button]) -> Vec<Act> {
    buttons.iter().flat_map(|b| c.press(*b, By::Pad, Instant::now())).collect()
}

#[test]
fn la_portada_abre_lo_elegido_y_lo_abierto_va_primero() {
    let mut c = console(20);
    assert_eq!(c.tiles().len(), RECENT + 1, "los últimos y «Ver todos»");
    assert_eq!(press(&mut c, &[Button::Right, Button::A]), [Act::Launch("juego-1".into())]);
    c.set_open(vec![open(7, Some(5)), open(9, None)]);
    assert_eq!(&c.tiles()[..3], [Tile::Game(5), Tile::Window(1), Tile::Game(0)]);
    assert_eq!(c.tile, 3, "sigue elegido el mismo juego");
    assert_eq!(press(&mut c, &[Button::Left, Button::Left, Button::Left, Button::A]), [Act::Activate(7)], "el abierto no se abre otra vez");
    assert_eq!(press(&mut c, &[Button::Guide]), [Act::Activate(7)], "el botón central vuelve al juego");
    c.set_open(Vec::new());
    assert_eq!(press(&mut c, &[Button::Guide]), [Act::Leave]);
}

#[test]
fn sin_juegos_no_se_rompe_nada() {
    let mut c = console(0);
    let all = [Button::A, Button::Down, Button::A, Button::Up, Button::Right, Button::Y, Button::Rb, Button::A, Button::X];
    press(&mut c, &all);
    for tab in Tab::ALL {
        c.go(tab);
        press(&mut c, &[Button::Down, Button::Right, Button::Left, Button::Up]);
    }
    assert_eq!(c.tiles(), [Tile::All]);
}

#[test]
fn la_biblioteca_se_recorre_por_filas() {
    let mut c = console(10);
    c.columns = 4;
    press(&mut c, &[Button::Rb, Button::Right, Button::Right, Button::Right, Button::Down, Button::Down]);
    assert_eq!((c.tab, c.cell), (Tab::Library, 9), "la última fila tiene dos");
    press(&mut c, &[Button::Down]);
    assert_eq!(c.cell, 9);
    press(&mut c, &[Button::Up, Button::Up, Button::Up]);
    assert_eq!(c.tab, Tab::Now, "por arriba se vuelve a la portada");
}

#[test]
fn el_panel_ajusta_y_pide_confirmar_lo_que_cierra() {
    let mut c = console(3);
    c.set_open(vec![open(7, Some(0)), open(8, Some(1))]);
    c.show(View::Panel);
    assert_eq!(c.rows(), [Row::Resume, Row::Volume, Row::Brightness, Row::Meter, Row::Switch(8), Row::Home, Row::CloseGame]);
    assert_eq!(press(&mut c, &[Button::Down, Button::Right]), [Act::Volume(55)]);
    assert_eq!(press(&mut c, &[Button::Down, Button::Left, Button::Left]), [Act::Brightness(5), Act::Brightness(5)], "nunca a oscuras");
    assert_eq!(press(&mut c, &[Button::Down, Button::A, Button::A, Button::A]).last(), Some(&Act::Meter(GAME_METERS[(GAME_METERS.iter().position(|m| m.0 == crate::preferences::Desktop::default().game_meter).unwrap() + 3) % 3].0)), "da la vuelta");
    c.row = 6;
    assert!(press(&mut c, &[Button::A]).is_empty());
    assert_eq!(c.row_label(Row::CloseGame), trf("Pulsa {} otra vez para confirmar", &[&"A"]));
    assert!(press(&mut c, &[Button::Up, Button::Down, Button::A]).is_empty(), "moverse lo olvida");
    assert_eq!(press(&mut c, &[Button::A]), [Act::Close(7)]);
    assert_eq!(press(&mut c, &[Button::B]), [Act::Hide]);
    assert_eq!(press(&mut c, &[Button::Guide]), [Act::Hide]);
}

#[test]
fn mientras_se_abre_un_juego_solo_se_puede_dejar_de_esperar() {
    let mut c = console(3);
    let start = Instant::now();
    c.launched("juego-0", start);
    assert!(c.press(Button::A, By::Pad, start).is_empty());
    assert!(c.opening().is_some());
    assert!(c.press(Button::B, By::Pad, start).is_empty(), "se arrepintió enseguida: sigue en la portada");
    assert!(c.opening().is_none());
    c.launched("juego-0", start);
    assert_eq!(c.press(Button::B, By::Pad, start + PATIENCE), [Act::Leave]);
    c.launched("juego-0", start);
    assert!(c.tick(start + OPENING) && c.opening().is_none() && c.toast.is_some());
}

#[test]
fn el_equipo_se_apaga_a_la_segunda() {
    let mut c = console(1);
    c.go(Tab::System);
    let rows = c.rows();
    c.row = rows.iter().position(|r| *r == Row::Power(Power::PowerOff)).unwrap();
    assert!(press(&mut c, &[Button::A]).is_empty());
    assert!(c.tick(Instant::now() + CONFIRM), "caduca");
    assert!(press(&mut c, &[Button::A]).is_empty());
    assert_eq!(press(&mut c, &[Button::A]), [Act::Power(Power::PowerOff)]);
    c.row = rows.iter().position(|r| *r == Row::Power(Power::Suspend)).unwrap();
    assert_eq!(press(&mut c, &[Button::A]), [Act::Power(Power::Suspend)]);
}

#[test]
fn se_entiende_lo_que_dice_el_compositor() {
    assert_eq!(Played::parse("125\t58\t41\t88\tsteam_app_1\tMetro\n"), Some(Played { minutes: 2, fps: 58 }));
    assert_eq!(Played::parse("\n"), None);
}

/// Cada pantalla se dibuja en los tamaños corrientes y lo pulsable queda dentro.
#[test]
fn todo_cabe_en_la_pantalla() {
    let _guard = crate::i18n::test_lock();
    for (w, h) in [(1280u32, 720u32), (1366, 768), (1920, 1080), (3840, 2160)] {
        for (view, tab) in [(View::Home, Tab::Now), (View::Home, Tab::Library), (View::Home, Tab::System), (View::Panel, Tab::Now)] {
            let mut c = console(14);
            c.look.settled();
            c.set_open(vec![open(7, Some(0)), open(8, Some(1)), open(9, None), open(10, Some(2))]);
            c.show(view);
            c.tab = tab;
            c.row = c.rows().len() - 1;
            let canvas = c.paint(w, h, &mut crate::desktop_render::NoText);
            assert_eq!((canvas.width, canvas.height), (w as usize, h as usize));
            for (r, hit) in c.look.hits().iter().filter(|(_, hit)| matches!(hit, Hit::Row(_) | Hit::Tab(_) | Hit::Play)) {
                assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= w as f32 && r.y + r.h <= h as f32, "{hit:?} {r:?} en {w}×{h}");
            }
        }
    }
}

/// Imágenes para mirar: `CONSOLE_SHOTS=carpeta cargo test … -- --ignored consola_dibujada`.
#[test]
#[ignore = "necesita las letras del sistema y dibuja la biblioteca de la cuenta"]
fn consola_dibujada() {
    let out = std::path::PathBuf::from(std::env::var_os("CONSOLE_SHOTS").expect("CONSOLE_SHOTS"));
    let (w, h) = std::env::var("CONSOLE_SIZE").ok().and_then(|s| s.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap()))).unwrap_or((1366, 768));
    let mut text = crate::text::FontText::new().unwrap();
    let games = crate::games::library(&crate::games::Places::user().unwrap());
    let battery = crate::controls::Battery { percent: 82, charging: false, full: false, minutes: Some(140) };
    let status = Status {
        volume: Some(Level { percent: 45, muted: false }),
        brightness: Some(70),
        battery: Some(battery),
        profiles: Profile::ALL.to_vec(),
        profile: Some(Profile::Performance),
        can_power: true,
        can_suspend: true,
        ..Status::default()
    };
    let first = games.first().map(|g| Open { window: 1, game: Some(g.id.clone()), title: g.name.clone() });
    for (name, view, tab, by) in [
        ("portada", View::Home, Tab::Now, By::Pad),
        ("biblioteca", View::Home, Tab::Library, By::Pad),
        ("sistema", View::Home, Tab::System, By::Keys),
        ("panel", View::Panel, Tab::Now, By::Pad),
        ("abriendo", View::Home, Tab::Now, By::Pad),
    ] {
        let mut c = Console::new(games.clone(), &Default::default());
        c.set_status(status.clone());
        c.show(view);
        if view == View::Panel || name == "portada" {
            c.set_open(first.clone().into_iter().collect());
            c.set_played(Some(Played { minutes: 42, fps: 58 }));
        }
        c.tab = tab;
        c.by = by;
        c.row = usize::from(view == View::Panel || tab == Tab::System);
        if name == "abriendo" {
            c.launched(&games[0].id.clone(), Instant::now() - Duration::from_secs(2));
        }
        let canvas = c.settle(w, h, &mut text);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for px in &canvas.data {
            let back = if view == View::Panel { 0.5 } else { 0. };
            rgb.extend([2, 1, 0].map(|i| ((px[i] + back * (1. - px[3])).clamp(0., 1.) * 255.) as u8));
        }
        image::save_buffer(out.join(format!("{name}.png")), &rgb, w, h, image::ColorType::Rgb8).unwrap();
        let mut times = Vec::new();
        for _ in 0..20 {
            let start = Instant::now();
            let canvas = c.paint(w, h, &mut text);
            c.recycle(canvas);
            times.push(start.elapsed().as_secs_f64() * 1000.);
        }
        times.sort_by(f64::total_cmp);
        println!("{name}: {:.1} ms por dibujo", times[10]);
    }
}
