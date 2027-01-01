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
    Open { window, game: game.map(|n| format!("juego-{n}")), title: format!("Ventana {window}"), app: None }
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

fn app(window: u32, id: &str, name: &str) -> Open {
    Open { window, game: None, title: format!("Ventana {window}"), app: Some((id.into(), name.into())) }
}

fn display(id: &str, name: &str) -> Display {
    Display { id: id.into(), name: name.into() }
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
    assert!(press(&mut c, &[Button::B]).is_empty(), "atrás no saca del modo consola");
    assert!(press(&mut c, &[Button::Guide]).is_empty());
    assert_eq!((c.tab, c.rows()[c.row]), (Tab::System, Row::Desktop), "sin juegos, el botón lleva a la salida");
    assert_eq!(press(&mut c, &[Button::A]), [Act::Leave]);
    press(&mut c, &[Button::Guide]);
    assert_eq!(c.tab, Tab::Now);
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
    c.set_apps(Vec::new(), Some(7));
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
fn si_no_se_cierra_se_puede_forzar() {
    let _guard = crate::i18n::test_lock();
    let mut c = console(3);
    c.set_open(vec![open(7, Some(0)), open(8, Some(1))]);
    c.set_apps(Vec::new(), Some(7));
    c.show(View::Panel);
    c.row = c.rows().len() - 1;
    let begin = Instant::now();
    assert_eq!(press(&mut c, &[Button::A, Button::A]), [Act::Close(7)]);
    c.asked_to_close(7, begin);
    c.tick(begin + DEAF / 2);
    assert_eq!(c.row_label(Row::CloseGame), tr("Cerrar el juego"), "aún puede estar guardando");
    assert!(c.tick(begin + DEAF));
    assert_eq!(c.row_label(Row::CloseGame), tr("Forzar cierre"));
    assert!(press(&mut c, &[Button::A]).is_empty(), "también pide confirmar");
    assert_eq!(press(&mut c, &[Button::A]), [Act::Force(7)]);
    c.show(View::Home);
    assert_eq!(press(&mut c, &[Button::Y, Button::Y]), [Act::Force(7)]);
    assert_eq!(press(&mut c, &[Button::Right, Button::Y, Button::Y]), [Act::Close(8)], "solo a ese");
    c.tick(begin + FORCE);
    c.show(View::Panel);
    assert_eq!(c.row_label(Row::CloseGame), tr("Cerrar el juego"), "si siguió jugando, se empieza de nuevo");
    c.asked_to_close(7, begin);
    c.set_open(vec![open(8, Some(1))]);
    c.tick(begin + DEAF);
    assert!(c.closing.is_none() && c.toast.is_none(), "se cerró");
}

#[test]
fn lo_abierto_empieza_por_lo_siguiente_y_se_cierra_a_la_segunda() {
    let mut c = console(3);
    c.set_open(vec![open(7, Some(0)), open(8, Some(1))]);
    c.set_apps(vec![app(9, "files", "Archivos")], Some(7));
    c.show(View::Switch);
    assert_eq!(c.cards.iter().map(|o| o.window).collect::<Vec<_>>(), [7, 8, 9]);
    assert_eq!(press(&mut c, &[Button::A]), [Act::Activate(8)], "un toque cambia entre los dos últimos");
    assert!(press(&mut c, &[Button::Right, Button::Right, Button::Y]).is_empty());
    assert_eq!(press(&mut c, &[Button::Y]), [Act::Close(9)]);
    c.set_apps(Vec::new(), Some(7));
    assert_eq!((c.cards.len(), c.card), (2, 1));
    assert_eq!(press(&mut c, &[Button::B]), [Act::Hide]);
    c.set_open(Vec::new());
    c.set_apps(Vec::new(), None);
    assert_eq!(press(&mut c, &[Button::A]), [Act::Hide], "sin nada abierto, se quita");
}

#[test]
fn con_una_app_delante_el_panel_habla_de_ella() {
    let _guard = crate::i18n::test_lock();
    let mut c = console(3);
    c.set_open(vec![open(7, Some(0))]);
    c.set_apps(vec![app(9, "files", "Archivos")], Some(9));
    c.show(View::Panel);
    assert_eq!(c.row_label(Row::CloseGame), tr("Cerrar la ventana"));
    assert!(c.rows().contains(&Row::Switch(7)), "se puede volver al juego");
    c.row = c.rows().len() - 1;
    assert_eq!(press(&mut c, &[Button::A, Button::A]), [Act::Close(9)]);
    assert_eq!(press(&mut c, &[Button::Up, Button::A]), [Act::Home]);
}

#[test]
fn la_consola_se_lleva_a_otra_pantalla() {
    let mut c = console(3);
    c.go(Tab::System);
    assert!(!c.rows().contains(&Row::Screen), "con una no hay nada que elegir");
    c.set_displays(vec![display("eDP-1", "Portátil"), display("HDMI-A-1", "Tele")], "eDP-1".into());
    c.row = c.rows().iter().position(|r| *r == Row::Screen).unwrap();
    assert!(press(&mut c, &[Button::Left]).is_empty());
    assert_eq!(press(&mut c, &[Button::Right]), [Act::Screen("HDMI-A-1".into())]);
    assert_eq!(press(&mut c, &[Button::A]), [Act::Screen("eDP-1".into())], "da la vuelta");
    assert_eq!(press(&mut c, &[Button::Down, Button::Left, Button::A, Button::A]), [Act::Dark(true), Act::Dark(false)]);
}

/// El uso del procesador llega cada poco: no es motivo para dibujar otra vez.
#[test]
fn solo_se_dibuja_si_cambia_algo_de_lo_que_se_ve() {
    let mut c = console(3);
    let mut status = c.status.clone();
    status.load = Some((40, 1, 2));
    assert!(!c.set_status(status.clone()));
    status.brightness = Some(20);
    assert!(c.set_status(status));
}

/// Mientras se abre un juego, del dibujo solo cambia el aro.
#[test]
fn la_espera_solo_mueve_el_aro() {
    let _guard = crate::i18n::test_lock();
    let mut c = console(3);
    let text = &mut crate::desktop_render::NoText;
    let now = Instant::now();
    c.launched("juego-0", now - Duration::from_secs(1));
    assert!(c.spin(now, text).is_none(), "aún no hay imagen");
    for _ in 0..40 {
        let canvas = c.paint(1366, 768, text);
        c.recycle(canvas);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(c.spinning() && !c.moving());
    let ((x, y), one) = c.spin(now, text).unwrap();
    let (_, other) = c.spin(now + Duration::from_millis(200), text).unwrap();
    assert!(one.data != other.data && one.width < 60 && x + one.width < 1366 && y + one.height < 768);
    c.press(Button::B, By::Pad, now);
    assert!(!c.spinning());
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
    assert_eq!(c.press(Button::B, By::Pad, start + PATIENCE), [Act::Peek]);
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
        for (view, tab) in [(View::Home, Tab::Now), (View::Home, Tab::Library), (View::Home, Tab::System), (View::Panel, Tab::Now), (View::Switch, Tab::Now)] {
            let mut c = console(14);
            c.look.settled();
            c.set_open(vec![open(7, Some(0)), open(8, Some(1)), open(9, None), open(10, Some(2))]);
            c.set_apps((20..26).map(|n| app(n, "files", "Archivos")).collect(), Some(7));
            c.set_displays(vec![display("eDP-1", "Portátil"), display("HDMI-A-1", "Una pantalla con el nombre muy largo")], "HDMI-A-1".into());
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
    let first = games.first().map(|g| Open { window: 1, game: Some(g.id.clone()), title: g.name.clone(), app: None });
    let apps = vec![app(2, "files", "Archivos"), app(3, "terminal", "Terminal")];
    for (name, view, tab, by) in [
        ("portada", View::Home, Tab::Now, By::Pad),
        ("biblioteca", View::Home, Tab::Library, By::Pad),
        ("sistema", View::Home, Tab::System, By::Keys),
        ("panel", View::Panel, Tab::Now, By::Pad),
        ("abierto", View::Switch, Tab::Now, By::Pad),
        ("abriendo", View::Home, Tab::Now, By::Pad),
    ] {
        let mut c = Console::new(games.clone(), &Default::default());
        c.set_status(status.clone());
        if view != View::Home || name == "portada" {
            c.set_open(first.clone().into_iter().collect());
            c.set_apps(apps.clone(), (view != View::Home).then_some(1));
            c.set_played(Some(Played { minutes: 42, fps: 58 }));
        }
        c.set_displays(vec![display("eDP-1", "Pantalla del equipo"), display("HDMI-A-1", "LG TV")], "HDMI-A-1".into());
        c.show(view);
        c.tab = tab;
        c.by = by;
        c.row = usize::from(view == View::Panel || tab == Tab::System);
        if name == "abriendo" {
            c.launched(&games[0].id.clone(), Instant::now() - Duration::from_secs(2));
        }
        let canvas = c.settle(w, h, &mut text);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for px in &canvas.data {
            let back = if view == View::Home { 0. } else { 0.5 };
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
