use super::*;
use crate::app_window::{AppUi, Key};
use crate::desktop_render::NoText;
use crate::preferences::Desktop;

fn write(path: impl AsRef<Path>, text: &str) {
    std::fs::create_dir_all(path.as_ref().parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn paint(path: impl AsRef<Path>, (w, h): (u32, u32), color: [u32; 3]) {
    std::fs::create_dir_all(path.as_ref().parent().unwrap()).unwrap();
    image::RgbImage::from_fn(w, h, |x, y| image::Rgb([color[0] + x * 60 / w, color[1] + y * 60 / h, color[2]].map(|c| c.min(255) as u8))).save(path).unwrap();
}

/// Una cuenta con juegos de las tres tiendas y de Flathub, y con todo lo que
/// se parece a un juego sin serlo.
fn account(name: &str) -> Places {
    let home = std::env::temp_dir().join(format!("cairn-juegos-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let steam = home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam");
    let disk = home.join("disco/SteamLibrary");
    write(
        steam.join("steamapps/libraryfolders.vdf"),
        &format!("\"libraryfolders\"\n{{\n\"0\" {{ \"path\" \"{}\" }}\n\"1\" {{ \"path\" \"{}\" }}\n\"2\" {{ \"path\" \"/no/existe\" }}\n}}", steam.display(), disk.display()),
    );
    let manifest = |root: &Path, id: u32, name: &str, flags: u32, played: u64| {
        write(
            root.join(format!("steamapps/appmanifest_{id}.acf")),
            &format!("\"AppState\"\n{{\n\"appid\" \"{id}\"\n\"name\" \"{name}\"\n\"StateFlags\" \"{flags}\"\n\"installdir\" \"d{id}\"\n\"LastPlayed\" \"{played}\"\n\"SizeOnDisk\" \"9000000000\"\n}}"),
        );
        std::fs::create_dir_all(root.join(format!("steamapps/common/d{id}"))).unwrap();
    };
    manifest(&disk, 287390, "Metro: Last Light Redux", 4, 1_700_000_300);
    manifest(&disk, 10, "A medias", 1026, 0);
    manifest(&steam, 1070560, "Steam Linux Runtime 1.0 (scout)", 4, 0);
    manifest(&steam, 1493710, "Proton Experimental", 4, 0);
    manifest(&steam, 99, "Herramienta sin nombre conocido", 4, 0);
    write(steam.join("steamapps/common/d99/toolmanifest.vdf"), "");
    // Un juego para Linux: su programa, una biblioteca, un guion, datos y uno que se llama
    // como una app instalada.
    for (name, start) in [("metro", "\x7fELF"), ("libmetro.so", "\x7fELF"), ("bin/x64/metro-tools", "\x7fELF"), ("brave", "\x7fELF"), ("play.sh", "#!/bin/sh"), ("content.vfs0", "datos")] {
        let path = disk.join("steamapps/common/d287390").join(name);
        write(path.clone(), start);
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    let cache = steam.join("appcache/librarycache/287390");
    paint(cache.join("abc/library_capsule.jpg"), (300, 450), [40, 60, 50]);
    paint(cache.join("def/library_hero.jpg"), (1920, 620), [60, 80, 70]);
    let mut shortcuts = b"\x00shortcuts\x00\x000\x00\x02appid\x00".to_vec();
    shortcuts.extend(2_900_000_001u32.to_le_bytes());
    shortcuts.extend(b"\x01AppName\x00Juego suelto\x00\x02LastPlayTime\x00\x00\x00\x00\x00\x08\x08\x08");
    write(steam.join("userdata/7/config/shortcuts.vdf"), "");
    std::fs::write(steam.join("userdata/7/config/shortcuts.vdf"), shortcuts).unwrap();

    let epic = home.join(".var/app/com.epicgames.launcher/data/com.epicgames.eglv2");
    let epic_dir = home.join("disco/Epic/Hades");
    std::fs::create_dir_all(&epic_dir).unwrap();
    let line = |id: &str, artifact: &str, item: &str, extra: &str| {
        format!("{{\"installationId\":\"{id}\",\"complete\":true,\"dir\":\"{}\",\"platform\":\"Windows\",\"namespace\":\"min\",\"itemId\":\"{item}\",\"artifactId\":\"{artifact}\",\"launchExecutable\":\"x64\\\\Hades.exe\"{extra}}}\n", epic_dir.display())
    };
    write(
        epic.join("installations.jsonl"),
        &("{\"version\":1}\n".to_string() + &line("a", "Min", "i1", "") + &line("b", "Dlc", "i2", ",\"parentInstallationId\":\"a\"") + &line("c", "UE_5.9", "i3", "")),
    );
    write(epic.join("cache/prod/catalog-cache.json"), "{\"items\":{\"i1\":{\"item\":{\"title\":\"Hades®\",\"mainGameItem\":null,\"keyImages\":[{\"type\":\"DieselGameBoxTall\",\"url\":\"http://malo.example/x.jpg\"}]}}}}");

    let nexus = home.join(".local/share/nexus/profile");
    let crash = home.join("disco/games/Crash");
    write(
        nexus.join("rust-install-9NJ2-96d7.json"),
        &format!("{{\"state\":\"complete\",\"title\":\"Crash Bandicoot™ N. Sane Trilogy\",\"directoryName\":\"Crash\",\"library\":{{\"path\":\"{}\"}},\"installPayload\":{{\"logicalBytes\":31000000000}},\"licenseAccount\":\"nadie@example.com\"}}", home.join("disco/games").display()),
    );
    write(nexus.join("rust-install-OTRO-1.json"), "{\"state\":\"paused\",\"title\":\"Sin terminar\",\"directoryName\":\"Crash\",\"library\":{\"path\":\"/x\"}}");
    write(crash.join("MicrosoftGame.config"), "<Game><ExecutableList>\n<Executable Name=\"CrashBandicoot.exe\" /></ExecutableList><ShellVisuals DefaultDisplayName=\"Crash\" Square480x480Logo=\"Logo.png\" SplashScreenImage=\"Splash.png\"/></Game>");
    paint(crash.join("Logo.png"), (480, 480), [10, 90, 180]);
    paint(crash.join("Splash.png"), (1920, 1080), [10, 90, 180]);

    let data = home.join(".local/share");
    let entry = |id: &str, name: &str, categories: &str, exec: &str| {
        write(data.join(format!("applications/{id}.desktop")), &format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\nCategories={categories}\n"));
    };
    entry("com.valvesoftware.Steam", "Steam", "Network;Game;", "/usr/bin/cairn run --file-forwarding com.valvesoftware.Steam @@u %U @@");
    entry("com.epicgames.launcher", "Epic Games Launcher", "Game;", "/usr/bin/cairn run com.epicgames.launcher @@u %u @@");
    entry("org.xodusgaming.nexus", "Nexus Launcher", "Game;", "\"/opt/Nexus Launcher.AppImage\"");
    entry("org.supertuxproject.SuperTux", "SuperTux", "Game;ActionGame;", "supertux");
    entry("org.libretro.RetroArch", "RetroArch", "Game;Emulator;", "retroarch");
    entry("metro", "Metro (acceso directo)", "Game;", "steam steam://rungameid/287390");
    entry("com.brave.Browser", "Brave", "Network;WebBrowser;", "brave");
    Places { data: vec![data], home }
}

fn names(places: &Places) -> Vec<String> {
    library(places).into_iter().filter(|g| !g.hidden).map(|g| g.name).collect()
}

fn size(path: &Option<PathBuf>) -> (u32, u32) {
    image::image_dimensions(path.as_ref().unwrap()).unwrap()
}

#[test]
fn junta_las_tiendas_y_deja_fuera_lo_que_no_es_juego() {
    let places = account("junta");
    assert!(outdated(&places));
    assert_eq!(scan(&places).unwrap(), 5);
    assert!(!outdated(&places));
    // Crash no se ha jugado: aún no hay registro de Nexus.
    assert_eq!(names(&places), ["Metro: Last Light Redux", "Crash Bandicoot N. Sane Trilogy", "Hades", "Juego suelto", "SuperTux"]);
    let all = library(&places);
    let by = |id: &str| all.iter().find(|g| g.id == id).unwrap();

    let metro = by("steam_app_287390");
    assert_eq!(metro.exec, ["/usr/bin/cairn", "run", "--file-forwarding", "com.valvesoftware.Steam", "-silent", "@@u", "steam://rungameid/287390", "@@"]);
    assert_eq!((size(&metro.art.cover), size(&metro.art.hero), size(&metro.art.icon)), ((300, 450), (1280, 420), (256, 256)));
    assert_eq!(by("steam_app_2900000001").exec[6], "steam://rungameid/12455405162728521728");

    let crash = by("nexus-9NJ2-96d7");
    assert_eq!(crash.exec, ["/opt/Nexus Launcher.AppImage", "--launch-game", "9NJ2-96d7"]);
    assert_eq!((crash.windows.as_slice(), crash.size), (&["crashbandicoot.exe".to_string()][..], 31_000_000_000));
    // Sin portada vertical ni fondo propios: se componen.
    assert_eq!((size(&crash.art.cover), size(&crash.art.hero)), ((400, 600), (1280, 420)));

    let hades = by("epic-Min");
    assert_eq!(hades.exec.iter().find(|a| a.contains("://")).unwrap(), "com.epicgames.launcher://apps/min%3Ai1%3AMin?action=launch&silent=true");
    assert_eq!((hades.windows.as_slice(), &hades.art.cover), (&["hades.exe".to_string()][..], &None));

    // Nada de la cuenta de nadie acaba en la copia.
    let saved = std::fs::read_to_string(places.library()).unwrap();
    assert!(!saved.contains("example.com") && !saved.contains("licenseAccount"));
    std::fs::remove_dir_all(&places.home).unwrap();
}

#[test]
fn la_persona_decide_y_lo_jugado_va_primero() {
    let places = account("decide");
    scan(&places).unwrap();
    choose(&places, "org.supertuxproject.SuperTux", false).unwrap();
    assert!(!names(&places).contains(&"SuperTux".to_string()));
    choose(&places, "com.brave.Browser", true).unwrap();
    assert!(outdated(&places));
    scan(&places).unwrap();
    assert!(names(&places).contains(&"Brave".to_string()));
    choose(&places, "org.supertuxproject.SuperTux", true).unwrap();
    note_played(&places, "org.supertuxproject.SuperTux");
    note_played(&places, "no-es-un-juego");
    assert_eq!(names(&places)[0], "SuperTux");
    assert!(!std::fs::read_to_string(places.played()).unwrap().contains("no-es"));

    // Al desinstalar uno se van también sus imágenes.
    std::fs::remove_file(places.home.join("disco/SteamLibrary/steamapps/appmanifest_287390.acf")).unwrap();
    scan(&places).unwrap();
    let left = std::fs::read_dir(places.cache()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("287390"));
    assert!(!left && !names(&places).contains(&"Metro: Last Light Redux".to_string()));
    std::fs::remove_dir_all(&places.home).unwrap();
}

#[test]
fn en_el_lanzador_no_salen_dos_veces() {
    let places = account("lanzador");
    scan(&places).unwrap();
    let mut apps = crate::apps::catalog_in(&places.applications(), "es");
    add_to(&mut apps, library(&places));
    // Metro ya tiene acceso directo y SuperTux su entrada.
    let games: Vec<&str> = apps.iter().filter(|a| a.id.starts_with("steam_app") || a.id.starts_with("nexus-") || a.id.starts_with("epic-")).map(|a| a.name.as_str()).collect();
    assert_eq!(games, ["Crash Bandicoot N. Sane Trilogy", "Hades", "Juego suelto"]);
    assert_eq!(apps.iter().filter(|a| a.name == "SuperTux").count(), 1);
    assert_eq!(crate::apps::dock_id_for("crashbandicoot.exe", &apps), "nexus-9NJ2-96d7");
    assert!(apps.iter().find(|a| a.name == "Hades").unwrap().matches("epic had"));
    std::fs::remove_dir_all(&places.home).unwrap();
}

#[test]
fn se_maneja_con_flechas_y_con_el_raton() {
    let _l = crate::i18n::test_lock();
    crate::i18n::set("es");
    let places = account("ventana");
    scan(&places).unwrap();
    let mut ui = ui::Games::new(places.clone(), Desktop::default());
    let draw = |ui: &mut ui::Games| {
        ui.paint(900, 640, &mut NoText);
    };
    draw(&mut ui);
    assert_eq!(ui.selected_name(), "Metro: Last Light Redux");
    ui.key(Key::Down);
    ui.key(Key::Right);
    assert_eq!(ui.selected_name(), "Crash Bandicoot N. Sane Trilogy");
    ui.key(Key::Up);
    ui.key(Key::Right);
    assert_eq!(ui.selected_name(), "Hades");
    for c in ["t", "u", "x"] {
        ui.key(Key::Text(c.into()));
    }
    assert_eq!(ui.selected_name(), "SuperTux");
    ui.key(Key::Text("zzz".into()));
    draw(&mut ui);
    assert_eq!(ui.selected_name(), "");
    ui.key(Key::Enter);
    ui.key(Key::Escape);
    draw(&mut ui);
    assert_eq!(ui.selected_name(), "Metro: Last Light Redux");
    // Menú de una portada: «No es un juego» y deshacer.
    let (x, y) = ui.middle_of("Card(0)");
    ui.context(x, y);
    draw(&mut ui);
    let (x, y) = ui.middle_of("Menu(2)");
    ui.press(x, y, false, false);
    assert!(!names(&places).contains(&"Metro: Last Light Redux".to_string()));
    draw(&mut ui);
    let (x, y) = ui.middle_of("Undo");
    ui.press(x, y, false, false);
    assert!(names(&places).contains(&"Metro: Last Light Redux".to_string()));
    // Añadir una app desde la hoja.
    draw(&mut ui);
    let (x, y) = ui.middle_of("Add");
    ui.press(x, y, false, false);
    for c in "brav".chars() {
        ui.key(Key::Text(c.into()));
    }
    draw(&mut ui);
    let (x, y) = ui.middle_of("Row");
    ui.press(x, y, false, false);
    scan(&places).unwrap();
    assert!(names(&places).contains(&"Brave".to_string()));
    std::fs::remove_dir_all(&places.home).unwrap();
}

/// Textos que se traducen a partir de una variable.
#[test]
fn textos_traducidos() {
    let _l = crate::i18n::test_lock();
    crate::i18n::set("en");
    for key in ["Jugar", "Abrir carpeta", "No es un juego", "Seguir jugando", "Listo para jugar", "Volver a mostrar", "Añadir"] {
        assert_ne!(crate::i18n::tr(key), key);
    }
    crate::i18n::set("es");
}

#[test]
fn el_compositor_sabe_que_ventanas_son_juegos() {
    use crate::game_meter::known_window;
    let places = account("ventanas");
    assert_eq!(known_window(&places.home, "steam_app_287390"), None, "sin mirar aún");
    scan(&places).unwrap();
    assert_eq!(known_window(&places.home, "steam_app_287390"), Some(true));
    assert_eq!(known_window(&places.home, "metro"), Some(true), "nativo de Linux: se llama como su programa");
    assert_eq!(known_window(&places.home, "metro-tools"), Some(true));
    for other in ["brave", "play.sh", "libmetro.so", "content.vfs0"] {
        assert_eq!(known_window(&places.home, other), None, "{other}");
    }
    assert_eq!(known_window(&places.home, "CrashBandicoot.exe"), Some(true), "Wine cambia las mayúsculas");
    assert_eq!(known_window(&places.home, "org.supertuxproject.SuperTux"), Some(true));
    assert_eq!(known_window(&places.home, "com.brave.Browser"), None);
    choose(&places, "org.supertuxproject.SuperTux", false).unwrap();
    scan(&places).unwrap();
    assert_eq!(known_window(&places.home, "org.supertuxproject.SuperTux"), Some(false), "la persona dijo que no");
    std::fs::remove_dir_all(&places.home).unwrap();
}

#[test]
fn las_partidas_llevan_el_nombre_del_juego() {
    let places = account("partidas");
    scan(&places).unwrap();
    let line = |app: &str, at: u32| titled(app, "", at);
    fn titled(app: &str, title: &str, at: u32) -> String {
        format!("{{\"app\":\"{app}\",\"title\":\"{title}\",\"started\":{at},\"seconds\":620.5,\"fps\":58.2,\"low\":41.0,\"gpu\":null}}\n")
    }
    let text = line("steam_app_287390", 1) + "a medias{\n" + &line("Otro.exe", 2) + &line("crashbandicoot.exe", 3);
    let all = sessions(&text, &library(&places), 8);
    let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Crash Bandicoot N. Sane Trilogy", "Otro", "Metro: Last Light Redux"]);
    assert_eq!((all[0].fps, all[0].low), (58.2, 41.));
    assert_eq!(sessions(&text, &[], 1).len(), 1);
    // Los de Nexus comparten nombre de ventana.
    let nexus = titled("steam_app_0", "Crash Bandicoot™ N. Sane Trilogy", 4) + &titled("steam_app_0", "Otro juego", 5);
    let names: Vec<String> = sessions(&nexus, &library(&places), 8).into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["Otro juego", "Crash Bandicoot N. Sane Trilogy"]);
    std::fs::remove_dir_all(&places.home).unwrap();
}

#[test]
fn el_dock_sabe_de_que_juego_es_cada_ventana() {
    let places = account("ventanas-dock");
    scan(&places).unwrap();
    let mut apps = crate::apps::catalog_in(&places.applications(), "es");
    apps.retain(|a| a.id != "metro");
    add_to(&mut apps, library(&places));
    assert_eq!(crate::apps::dock_id_for("metro", &apps), "steam_app_287390");
    assert_eq!(crate::apps::dock_id_for("brave", &apps), "com.brave.Browser");
    let crash = Some("nexus-9NJ2-96d7".to_string());
    assert_eq!(by_title("steam_app_0", "Crash Bandicoot™ N. Sane Trilogy", &apps), crash);
    assert_eq!(by_title("steam_app_0", "Crash Bandicoot", &apps), crash, "título acortado");
    for title in ["", "Cra", "Crash Bandi", "Brave", "Otro juego"] {
        assert_eq!(by_title("steam_app_0", title, &apps), None, "{title}");
    }
    assert_eq!(by_title("steam_app_287390", "Crash Bandicoot", &apps), None, "ya trae su nombre");
    // Con el acceso directo que crea Steam, la ventana es de ese acceso.
    let mut apps = crate::apps::catalog_in(&places.applications(), "es");
    add_to(&mut apps, library(&places));
    for window in ["metro", "metro-tools", "steam_app_287390"] {
        assert_eq!(crate::apps::dock_id_for(window, &apps), "metro");
    }
    std::fs::remove_dir_all(&places.home).unwrap();
}

#[test]
fn el_juego_que_se_ejecuta() {
    let root = std::env::temp_dir().join(format!("cairn-procesos-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (proc, halo, metro) = (root.join("proc"), root.join("juegos/Halo"), root.join("juegos/Metro"));
    let game = |id: &str, dir: &Path| Game { id: id.into(), name: id.into(), source: Source::Xbox, exec: vec![], dir: Some(dir.into()), windows: vec![], last_played: 0, size: 0, art: Art::default(), hidden: false };
    let games = [game("halo", &halo), game("metro", &metro)];
    let process = |pid: &str, cwd: &Path, order: &str| {
        write(proc.join(pid).join("cmdline"), order);
        std::os::unix::fs::symlink(cwd, proc.join(pid).join("cwd")).unwrap();
    };
    process("1", Path::new("/"), "init\0");
    process("self", &metro, "no es un proceso\0");
    process("20", &root.join("juegos/Halo 2"), "otro\0");
    assert_eq!(running(&proc, &games), None);
    process("30", &halo, "Z:\\HaloInfinite.exe\0");
    process("31", Path::new("/"), &format!("lanzador\0{}/x.exe\0", halo.display()));
    assert_eq!(running(&proc, &games).as_deref(), Some("halo"));
    process("40", &metro, "metro\0");
    assert_eq!(running(&proc, &games), None, "hay dos");
    assert_eq!(running(&root.join("nada"), &games), None);
    std::fs::remove_dir_all(&root).unwrap();
}

/// Con `CAIRN_GAMES_PREVIEW=<carpeta>` guarda la ventana con los juegos de esta cuenta.
#[test]
fn vista_previa() {
    let Some(out) = std::env::var_os("CAIRN_GAMES_PREVIEW").map(PathBuf::from) else { return };
    let _l = crate::i18n::test_lock();
    crate::i18n::set("es");
    let places = Places { home: std::env::var_os("CAIRN_GAMES_HOME").map(PathBuf::from).unwrap(), data: crate::apps::data_dirs() };
    let mut text = crate::text::FontText::new().expect("fuentes del escritorio");
    for dark in [true, false] {
        let mut prefs = Desktop::default();
        prefs.mode = if dark { crate::preferences::Mode::Dark } else { crate::preferences::Mode::Light };
        let bg = crate::settings::Kit::new(&crate::preferences::theme(&prefs)).bg;
        let mut ui = ui::Games::new(places.clone(), prefs);
        let mut save = |ui: &mut ui::Games, name: &str, (w, h): (u32, u32)| {
            ui.paint(w, h, &mut text);
            ui.settle();
            let window = ui.paint(w, h, &mut text);
            let mut c = crate::paint::Canvas::new(w as usize, h as usize);
            c.fill_rect(crate::paint::Rect::new(0., 0., w as f32, h as f32), bg);
            c.draw_canvas(&window, 0, 0);
            std::fs::write(out.join(format!("{name}-{}.ppm", if dark { "oscuro" } else { "claro" })), c.to_ppm()).unwrap();
        };
        save(&mut ui, "juegos", (1120, 740));
        ui.key(Key::Down);
        ui.key(Key::Right);
        save(&mut ui, "seleccion", (1120, 740));
        ui.paint(760, 560, &mut crate::desktop_render::NoText);
        save(&mut ui, "pequena", (760, 560));
        let (x, y) = ui.middle_of("Add");
        ui.press(x, y, false, false);
        save(&mut ui, "anadir", (1120, 740));
    }
}
