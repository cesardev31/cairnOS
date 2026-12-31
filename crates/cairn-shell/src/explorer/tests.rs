use super::*;
use crate::desktop_render::NoText;

/// Una carpeta personal de mentira con unas cuantas cosas dentro.
fn app(name: &str) -> (Explorer, PathBuf) {
    let home = ops::tests::scratch(&format!("ventana-{name}"));
    for d in ["Descargas", "Trabajo/informes", "Trabajo/fotos"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    for (f, n) in [("carta.txt", 5), ("Trabajo/plan.md", 40), ("Trabajo/informes/enero.pdf", 900), ("Trabajo/informes/febrero.pdf", 1200), (".secreto", 3)] {
        std::fs::write(home.join(f), vec![b'a'; n]).unwrap();
    }
    let mut e = Explorer::new(Desktop::default(), home.clone(), &[]);
    paint(&mut e);
    (e, home)
}

fn paint(e: &mut Explorer) {
    e.paint(1040, 660, &mut NoText);
}

/// Deja pasar el tiempo hasta que se cumpla.
fn until(e: &mut Explorer, what: &str, ok: impl Fn(&Explorer) -> bool) {
    let start = Instant::now();
    while !ok(e) {
        assert!(start.elapsed() < Duration::from_secs(8), "no llegó: {what}");
        std::thread::sleep(Duration::from_millis(10));
        e.tick();
    }
    paint(e);
}

fn idle(e: &mut Explorer) {
    until(e, "tareas", |e| e.jobs.is_empty());
}

fn names(e: &Explorer) -> Vec<&str> {
    e.shown.iter().map(|e| e.name.as_str()).collect()
}

fn center(e: &Explorer, hit: &Hit) -> (f32, f32) {
    let r = e.widgets.iter().rev().find(|(_, h)| h == hit).unwrap_or_else(|| panic!("{hit:?}")).0;
    (r.x + r.w / 2., r.y + r.h / 2.)
}

fn click(e: &mut Explorer, hit: Hit) {
    let (x, y) = center(e, &hit);
    e.press(x, y, false, false);
    e.release();
    paint(e);
}

fn choose(e: &mut Explorer, label: &str) {
    let menu = e.menu.as_ref().expect("menú abierto");
    let i = menu.items.iter().position(|i| i.as_ref().is_some_and(|i| i.label == label)).unwrap_or_else(|| panic!("{label}"));
    click(e, Hit::Menu(i));
}

fn typed(e: &mut Explorer, text: &str) {
    for c in text.chars() {
        e.key(Key::Text(c.to_string()));
    }
    paint(e);
}

fn select(e: &mut Explorer, path: &Path) {
    e.select_only(path.into());
    paint(e);
}

#[test]
fn recorrer_carpetas_atras_adelante_y_arriba() {
    let (mut e, home) = app("recorrer");
    assert_eq!(names(&e), ["Descargas", "Trabajo", "carta.txt"], "carpetas primero y sin ocultos");
    let work = home.join("Trabajo");
    let (x, y) = center(&e, &Hit::Entry(work.clone()));
    e.press(x, y, true, false);
    e.release();
    paint(&mut e);
    assert_eq!(e.dir(), work);
    assert_eq!(names(&e), ["fotos", "informes", "plan.md"]);
    click(&mut e, Hit::Back);
    assert_eq!(e.dir(), home);
    assert_eq!(e.chosen_paths(), [work.clone()], "marcada la carpeta de la que se viene");
    e.key(Key::AltRight);
    assert_eq!(e.dir(), work);
    e.key(Key::Backspace);
    assert_eq!(e.dir(), home);
    // Una carpeta borrada mientras tanto se salta al volver.
    e.go(work.join("fotos"));
    e.go(home.clone());
    std::fs::remove_dir(work.join("fotos")).unwrap();
    e.step(false);
    assert_ne!(e.dir(), work.join("fotos"));
}

#[test]
fn intro_abre_y_f2_cambia_el_nombre_sin_la_extension() {
    let (mut e, home) = app("renombrar");
    select(&mut e, &home.join("carta.txt"));
    e.key(Key::F(2));
    paint(&mut e);
    assert_eq!(e.editor.selected_text(), Some("carta"));
    typed(&mut e, "nota");
    e.key(Key::Enter);
    assert!(home.join("nota.txt").exists() && !home.join("carta.txt").exists());
    assert_eq!(e.chosen_paths(), [home.join("nota.txt")]);
    e.key(Key::Ctrl('z'));
    idle(&mut e);
    assert!(home.join("carta.txt").exists());
    e.key(Key::Ctrl('y'));
    idle(&mut e);
    assert!(home.join("nota.txt").exists());
    // Un nombre ocupado no pisa nada.
    select(&mut e, &home.join("nota.txt"));
    e.key(Key::F(2));
    e.editor.select_all();
    typed(&mut e, "Trabajo");
    e.key(Key::Enter);
    assert!(matches!(e.modal, Some(Modal::Notice { .. })) && home.join("nota.txt").exists());
    e.key(Key::Escape);
    select(&mut e, &home.join("Trabajo"));
    e.key(Key::Enter);
    assert_eq!(e.dir(), home.join("Trabajo"));
}

#[test]
fn cortar_y_pegar_mueve() {
    let (mut e, home) = app("cortar");
    let file = home.join("carta.txt");
    select(&mut e, &file);
    e.key(Key::Ctrl('x'));
    let (files, cut) = e.take_copied_files().unwrap();
    assert!(cut && e.cut.contains(&file));
    e.go(home.join("Trabajo"));
    e.paste_files(files, cut);
    idle(&mut e);
    assert!(!file.exists() && home.join("Trabajo/carta.txt").exists());
    assert_eq!(e.chosen_paths(), [home.join("Trabajo/carta.txt")], "lo pegado queda seleccionado");
}

#[test]
fn suprimir_va_a_la_papelera_y_se_deshace() {
    let (mut e, home) = app("papelera");
    let file = home.join("carta.txt");
    select(&mut e, &file);
    e.key(Key::Delete);
    idle(&mut e);
    assert!(!file.exists() && e.toast.as_ref().unwrap().undo);
    click(&mut e, Hit::Undo);
    idle(&mut e);
    assert!(file.exists());
    // Otra vez, y ahora se recupera desde la papelera.
    select(&mut e, &file);
    e.key(Key::Delete);
    idle(&mut e);
    click(&mut e, Hit::Place(TRASH.into()));
    assert_eq!(names(&e), ["carta.txt"]);
    let inside = e.shown[0].path.clone();
    let (x, y) = center(&e, &Hit::Entry(inside));
    e.context(x, y);
    paint(&mut e);
    choose(&mut e, "Recuperar");
    idle(&mut e);
    assert!(file.exists() && e.shown.is_empty());
}

#[test]
fn borrar_para_siempre_pregunta_y_no_vale_intro() {
    let (mut e, home) = app("siempre");
    let file = home.join("carta.txt");
    select(&mut e, &file);
    e.shift(true);
    e.key(Key::Delete);
    e.shift(false);
    e.key(Key::Enter);
    paint(&mut e);
    assert!(file.exists() && e.modal.is_some());
    click(&mut e, Hit::Dismiss);
    assert!(file.exists() && e.modal.is_none());
    e.act(Act::Delete);
    paint(&mut e);
    click(&mut e, Hit::Confirm);
    idle(&mut e);
    assert!(!file.exists());
}

#[test]
fn choque_de_nombres_se_pregunta_en_la_ventana() {
    let (mut e, home) = app("choque");
    std::fs::write(home.join("Trabajo/carta.txt"), "la de antes").unwrap();
    e.go(home.join("Trabajo"));
    e.paste_files(vec![home.join("carta.txt"), home.join("Descargas")], false);
    until(&mut e, "pregunta", |e| e.jobs.iter().any(|r| r.job.progress().clash.is_some()));
    assert!(home.join("Trabajo/Descargas").exists(), "lo demás no espera a la respuesta");
    click(&mut e, Hit::Answer(Answer::KeepBoth));
    idle(&mut e);
    assert_eq!(std::fs::read(home.join("Trabajo/carta.txt")).unwrap(), b"la de antes");
    assert_eq!(std::fs::read(home.join("Trabajo/carta (2).txt")).unwrap(), b"aaaaa");
}

#[test]
fn arrastrar_a_una_carpeta() {
    let (mut e, home) = app("arrastrar");
    let file = home.join("carta.txt");
    let (x, y) = center(&e, &Hit::Entry(file.clone()));
    e.press(x, y, false, false);
    assert_eq!(e.drag(x + 2., y), None, "un temblor no es arrastrar");
    assert_eq!(e.drag(x + 20., y), Some(vec![file.clone()]));
    // Donde ya está no se suelta; con Ctrl se duplica.
    let empty = (e.area.x + e.area.w - 30., e.area.y + e.area.h - 30.);
    assert!(!e.drag_over(empty.0, empty.1, false) && e.drag_over(empty.0, empty.1, true));
    let (tx, ty) = center(&e, &Hit::Entry(home.join("Trabajo")));
    assert!(e.drag_over(tx, ty, false));
    assert_eq!(e.drop, Some((home.join("Trabajo"), true)));
    paint(&mut e);
    e.drag_leave();
    e.drop_files(tx, ty, vec![file.clone()], false);
    e.release();
    idle(&mut e);
    assert!(!file.exists() && home.join("Trabajo/carta.txt").exists());
}

#[test]
fn seleccionar_con_el_ratón_y_el_teclado() {
    let (mut e, home) = app("seleccion");
    // Rectángulo desde el hueco de abajo hasta la primera.
    let (x, y) = (e.area.x + e.area.w - 20., e.area.y + e.area.h - 20.);
    e.press(x, y, false, false);
    e.drag(e.area.x + 20., e.area.y + 20.);
    e.release();
    assert_eq!(e.t().selected.len(), 3);
    e.key(Key::Escape);
    typed(&mut e, "tr");
    assert_eq!(e.chosen_paths(), [home.join("Trabajo")]);
    e.key(Key::Home);
    e.shift(true);
    e.key(Key::End);
    e.shift(false);
    assert_eq!(e.t().selected.len(), 3);
    // Sin soltar sobre otra, un clic en una de varias deja solo esa.
    click(&mut e, Hit::Entry(home.join("carta.txt")));
    assert_eq!(e.chosen_paths(), [home.join("carta.txt")]);
}

#[test]
fn buscar_en_esta_carpeta_y_las_de_dentro() {
    let (mut e, home) = app("buscar");
    e.key(Key::Ctrl('f'));
    typed(&mut e, "ENERO");
    until(&mut e, "resultado", |e| !e.shown.is_empty());
    assert_eq!(names(&e), ["enero.pdf"]);
    e.key(Key::Enter);
    paint(&mut e);
    assert_eq!(e.chosen_paths(), [home.join("Trabajo/informes/enero.pdf")]);
    e.key(Key::Escape);
    assert_eq!(names(&e), ["Descargas", "Trabajo", "carta.txt"]);
}

#[test]
fn escribir_la_ruta() {
    let (mut e, home) = app("ruta");
    e.key(Key::Ctrl('l'));
    e.editor.select_all();
    typed(&mut e, "~/trab");
    e.key(Key::Tab);
    assert_eq!(e.editor.text, "~/Trabajo/");
    typed(&mut e, "../Trabajo/inf");
    e.key(Key::Tab);
    e.key(Key::Enter);
    assert_eq!(e.dir().canonicalize().unwrap(), home.join("Trabajo/informes").canonicalize().unwrap());
    assert!(!e.dir().to_string_lossy().contains(".."));
    e.key(Key::Ctrl('l'));
    e.editor.select_all();
    typed(&mut e, "/no/existe");
    e.key(Key::Enter);
    assert!(e.focus == Focus::Path && e.toast.is_some(), "se puede corregir");
}

#[test]
fn pestañas() {
    let (mut e, home) = app("pestanas");
    select(&mut e, &home.join("Trabajo"));
    e.act(Act::OpenTab);
    assert_eq!((e.tabs.len(), e.tab), (2, 1));
    assert_eq!(e.dir(), home.join("Trabajo"));
    e.key(Key::CtrlTab);
    assert_eq!(e.dir(), home);
    paint(&mut e);
    click(&mut e, Hit::CloseTab(0));
    assert_eq!((e.tabs.len(), e.dir()), (1, home.join("Trabajo").as_path()));
    e.key(Key::Ctrl('w'));
    assert!(e.finished);
}

#[test]
fn columnas_y_misma_vista_en_todas_partes() {
    let (mut e, home) = app("columnas");
    e.key(Key::Ctrl('3'));
    select(&mut e, &home.join("Trabajo"));
    // La seleccionada se asoma en la columna siguiente, y se puede pulsar.
    click(&mut e, Hit::Entry(home.join("Trabajo/plan.md")));
    assert_eq!(e.dir(), home.join("Trabajo"));
    assert_eq!(e.chosen_paths(), [home.join("Trabajo/plan.md")]);
    e.key(Key::Left);
    assert_eq!(e.dir(), home);
    e.key(Key::Right);
    assert_eq!(e.dir(), home.join("Trabajo"));
    assert_eq!(e.look().view, View::Columns);
    // Una con vista propia no cambia las demás.
    e.act(Act::OnlyHere);
    e.key(Key::Ctrl('2'));
    assert_eq!(e.look().view, View::List);
    e.go(home.clone());
    assert_eq!(e.look().view, View::Columns);
    let saved = Settings::load(&e.conf_path);
    assert_eq!(saved, e.conf);
    let litter: Vec<_> = std::fs::read_dir(home.join("Trabajo")).unwrap().flatten().map(|f| f.file_name()).filter(|n| n.to_string_lossy().starts_with('.')).collect();
    assert!(litter.is_empty(), "no deja nada en las carpetas: {litter:?}");
}

#[test]
fn las_carpetas_dicen_cuanto_pesan_y_se_ordenan() {
    let (mut e, home) = app("pesos");
    e.key(Key::Ctrl('2'));
    paint(&mut e);
    let work = home.join("Trabajo");
    until(&mut e, "peso", |e| e.sizes.known.contains_key(&work));
    assert_eq!(e.sizes.known[&work], 2140);
    click(&mut e, Hit::Header(Sort::Size));
    assert_eq!(names(&e), ["Trabajo", "Descargas", "carta.txt"], "de mayor a menor");
    click(&mut e, Hit::Header(Sort::Size));
    assert_eq!(names(&e), ["Descargas", "Trabajo", "carta.txt"]);
}

#[test]
fn se_entera_de_los_cambios_de_fuera() {
    let (mut e, home) = app("cambios");
    std::fs::write(home.join("nuevo.txt"), "x").unwrap();
    until(&mut e, "archivo nuevo", |e| e.shown.iter().any(|f| f.name == "nuevo.txt"));
    e.go(home.join("Trabajo/fotos"));
    std::fs::remove_dir_all(home.join("Trabajo")).unwrap();
    until(&mut e, "volver", |e| e.dir() == home);
}

#[test]
fn carpeta_nueva_y_vista_rapida() {
    let (mut e, home) = app("nueva");
    e.shift(true);
    e.key(Key::Ctrl('n'));
    e.shift(false);
    paint(&mut e);
    assert_eq!(e.focus, Focus::Rename);
    typed(&mut e, "Viajes");
    e.key(Key::Enter);
    assert!(home.join("Viajes").is_dir());
    select(&mut e, &home.join("carta.txt"));
    e.key(Key::Text(" ".into()));
    until(&mut e, "vista", |e| matches!(e.quick.as_ref().unwrap().content, Some(Preview::Text(_))));
    e.key(Key::Text(" ".into()));
    assert!(e.quick.is_none());
}

#[test]
fn cabe_en_la_ventana_minima_y_en_cualquier_estado() {
    let (mut e, home) = app("minima");
    for view in ['1', '2', '3'] {
        e.key(Key::Ctrl(view));
        for act in [None, Some(Act::Info), Some(Act::Rename), Some(Act::Quick), Some(Act::Delete)] {
            select(&mut e, &home.join("carta.txt"));
            if let Some(a) = act {
                e.act(a);
            }
            e.paint(640, 420, &mut NoText);
            for (r, hit) in &e.widgets {
                assert!(r.x >= -0.5 && r.x + r.w <= 640.5, "{hit:?} se sale: {r:?}");
            }
            e.quick = None;
            e.modal = None;
            e.stop_edit();
        }
    }
}

/// Con `CAIRN_FILES_PREVIEW=<carpeta>` guarda la ventana con fuentes reales.
#[test]
fn vista_previa() {
    let Some(out) = std::env::var_os("CAIRN_FILES_PREVIEW").map(PathBuf::from) else { return };
    let _l = crate::i18n::test_lock();
    crate::i18n::set("es");
    let mut text = crate::text::FontText::new().expect("fuentes del escritorio");
    let (mut e, home) = app("vista");
    for d in ["Documentos", "Imágenes", "Música", "Vídeos", "Proyectos/web"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    for (i, color) in [[210, 90, 70], [60, 130, 200], [70, 160, 110]].into_iter().enumerate() {
        image::RgbImage::from_fn(900, 600, |x, y| image::Rgb([color[0], color[1] + x / 9, color[2] + y / 14].map(|c: u32| c.min(255) as u8)))
            .save(home.join(format!("playa {}.jpg", i + 1)))
            .unwrap();
    }
    for f in ["informe anual de resultados 2026 definitivo.pdf", "canción.mp3", "copia.zip", "script.sh", "película.mkv", "Imágenes/logo.svg"] {
        std::fs::write(home.join(f), vec![b'x'; 84_000]).unwrap();
    }
    std::fs::write(home.join("carta.txt"), "Hola:\n\nEsto es una carta de prueba.\n\tCon tabulador.\n".repeat(20)).unwrap();
    e.refresh_places();
    e.load();
    // El fondo de la ventana lo pone el compositor.
    let over = |window: &Canvas| {
        let mut c = Canvas::new(window.width, window.height);
        c.fill_rect(Rect::new(0., 0., c.width as f32, c.height as f32), crate::settings::Kit::new(&crate::preferences::theme(&Desktop::default())).bg);
        c.draw_canvas(window, 0, 0);
        c
    };
    let mut save = |e: &mut Explorer, name: &str, (w, h): (u32, u32)| {
        for _ in 0..60 {
            e.paint(w, h, &mut text);
            e.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        crate::icon_theme::write_png(&out.join(format!("{name}.png")), &over(&e.paint(w, h, &mut text))).unwrap();
    };
    let big = (1040, 660);
    e.select_only(home.join("playa 2.jpg"));
    save(&mut e, "cuadricula", big);
    e.act(Act::Quick);
    save(&mut e, "vista-rapida", big);
    e.quick = None;
    paint(&mut e);
    let (x, y) = center(&e, &Hit::Entry(home.join("playa 2.jpg")));
    e.context(x, y);
    save(&mut e, "menu", big);
    e.menu = None;
    e.act(Act::Rename);
    save(&mut e, "nombre", big);
    e.stop_edit();
    e.key(Key::Ctrl('2'));
    e.open_tab(home.join("Trabajo"));
    e.switch(0);
    save(&mut e, "lista", big);
    e.act(Act::Info);
    save(&mut e, "informacion", big);
    e.modal = None;
    e.close_tab(1);
    e.key(Key::Ctrl('3'));
    e.go(home.join("Trabajo"));
    e.select_only(home.join("Trabajo/informes"));
    save(&mut e, "columnas", big);
    e.go(home.clone());
    e.key(Key::Ctrl('1'));
    std::fs::write(home.join("Trabajo/carta.txt"), "la de antes").unwrap();
    std::fs::write(home.join("Trabajo/copia.zip"), "la de antes").unwrap();
    e.deliver(vec![home.join("carta.txt"), home.join("copia.zip")], home.join("Trabajo"), false);
    until(&mut e, "choque", |e| e.jobs.iter().any(|r| r.job.progress().clash.is_some()));
    save(&mut e, "choque", big);
    e.jobs[0].job.answer(Answer::Skip, true);
    idle(&mut e);
    e.dragging = vec![home.join("carta.txt")];
    let (x, y) = center(&e, &Hit::Entry(home.join("Trabajo")));
    e.drag_over(x, y, false);
    save(&mut e, "arrastrar", big);
    e.drag_leave();
    e.release();
    e.act(Act::Trash);
    e.select_only(home.join("canción.mp3"));
    e.act(Act::Trash);
    idle(&mut e);
    save(&mut e, "aviso", (760, 520));
    e.go(TRASH.into());
    save(&mut e, "papelera", (640, 420));
}

#[test]
fn comprimir_y_extraer_con_el_programa_del_sistema() {
    // El mismo guion que va en el paquete.
    if std::env::var_os("CAIRN_ARCHIVER").is_none() {
        unsafe { std::env::set_var("CAIRN_ARCHIVER", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/desktop/cairn-archive")) };
    }
    if std::process::Command::new("bsdtar").arg("--version").output().is_err() {
        return eprintln!("sin bsdtar en este equipo");
    }
    let (mut e, home) = app("comprimir");
    select(&mut e, &home.join("Trabajo"));
    e.act(Act::Compress);
    until(&mut e, "zip", |e| e.archives.is_empty());
    let zip = home.join("Trabajo.zip");
    assert_eq!(e.chosen_paths(), [zip.clone()]);
    e.act(Act::Extract);
    until(&mut e, "extraer", |e| e.archives.is_empty());
    assert_eq!(std::fs::read(home.join("Trabajo (2)/plan.md")).unwrap().len(), 40);
    e.key(Key::Ctrl('z'));
    idle(&mut e);
    assert!(!home.join("Trabajo (2)").exists() && home.join("Trabajo/plan.md").exists());
    // Uno roto lo dice y no deja restos.
    std::fs::write(&zip, "esto no es un zip").unwrap();
    e.open_files(vec![zip]);
    until(&mut e, "aviso", |e| e.archives.is_empty());
    assert!(matches!(&e.modal, Some(Modal::Notice { lines, .. }) if !lines.is_empty()));
    assert_eq!(std::fs::read_dir(&home).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("Trabajo")).count(), 2);
}

#[test]
fn trae_las_carpetas_fijadas_antes() {
    assert_eq!(bookmarks("file:///home/a/Mis%20cosas Cosas\nsmb://servidor/x\nfile:///mnt/juegos\n"), [PathBuf::from("/home/a/Mis cosas"), "/mnt/juegos".into()]);
}

/// Los atajos de los menús pasan por el catálogo desde una variable.
#[test]
fn los_atajos_estan_traducidos() {
    let _l = crate::i18n::test_lock();
    crate::i18n::set("de");
    assert_eq!(["Supr", "Intro", "Espacio", "Ctrl+Mayús+N"].map(tr), ["Entf", "Eingabe", "Leertaste", "Strg+Umschalt+N"]);
    assert_eq!(list::kind_label(&Entry::read("/usr/bin".into()).unwrap()), "Ordner");
    for family in ["Imagen {}", "Vídeo {}", "Audio {}", "Comprimido {}", "Código {}", "Documento {}"] {
        assert_ne!(trf(family, &[&"X"]), trf(family, &[&"X"]).replace("X-", "X "), "{family}");
    }
    crate::i18n::set("es");
}

/// `cargo test --release … explorer::tests::tiempo_por_cuadro -- --ignored --nocapture`
#[test]
#[ignore]
fn tiempo_por_cuadro() {
    let home = ops::tests::scratch("ventana-tiempo");
    for i in 0..5000 {
        std::fs::write(home.join(format!("archivo número {i} con un nombre normal.txt")), "x").unwrap();
    }
    let mut text = crate::text::FontText::new().expect("fuentes del escritorio");
    let start = Instant::now();
    let mut e = Explorer::new(Desktop::default(), home, &[]);
    until(&mut e, "lista", |e| e.shown.len() == 5000);
    println!("abrir 5000: {:?}", start.elapsed());
    for view in ['1', '2', '3'] {
        e.key(Key::Ctrl(view));
        e.paint(1040, 660, &mut text);
        let start = Instant::now();
        for _ in 0..20 {
            e.scroll(200.);
            e.tick();
            e.paint(1040, 660, &mut text);
        }
        println!("vista {view}: {:?} por cuadro", start.elapsed() / 20);
    }
}
