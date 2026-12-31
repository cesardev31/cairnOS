//! Ajustes de CairnOS: escritorio, cuenta, idioma y sistema.
//!
//! `cairn-settings --render-ppm RUTA [--update-password [--wrong]] [--laptop] [--section cuenta|red|apariencia|dock|caja|isla|animaciones|idioma|apps|almacenamiento|actualizaciones|seguridad|atajos|acerca]
//!  [--light] [--size AxB] [--pick zona|idioma|region|teclado [--query TEXTO]]
//!  [--language es|en|pt|fr|de|it] [--region es_CO] [--keyboard latam,us-intl] [--search TEXTO] [--scroll PX]
//!  [--wifi-password] [--zoneinfo DIR] [--xkb-rules ARCHIVO] [--locales DIR]`
//! dibuja una sección en CPU para capturas de referencia.
fn main() {
    cairn_shell::clock::follow_system_zone();
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--set-wallpaper")) {
        let mut args = std::env::args_os().skip(2);
        let (Some(path), None) = (args.next(), args.next()) else {
            eprintln!("cairn-settings --set-wallpaper RUTA");
            std::process::exit(2);
        };
        if let Err(e) = cairn_shell::wallpaper::set_from_file(path.into()) {
            eprintln!("cairn-settings: {e}");
            std::process::exit(1);
        }
        return;
    }
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    if let Some(path) = value("--render-ppm") {
        #[cfg(all(target_os = "linux", feature = "fonts", feature = "wayland-layer-shell"))]
        {
            use cairn_shell::preferences::{Desktop, Mode};
            use cairn_shell::settings::region::Pick;
            use cairn_shell::settings::{Disk, Interface, Package, Section, Settings, System};
            let (w, h) = value("--size")
                .and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
                .unwrap_or((980u32, 660u32));
            let mut prefs = Desktop::default();
            if args.iter().any(|a| a == "--light") {
                prefs.mode = Mode::Light;
            }
            prefs.name = "Ana Restrepo".into();
            for (flag, field) in [("--language", &mut prefs.language), ("--region", &mut prefs.region), ("--keyboard", &mut prefs.keyboard)] {
                if let Some(v) = value(flag) {
                    *field = v;
                }
            }
            cairn_shell::i18n::set(&prefs.language);
            let home = std::path::PathBuf::from("/home/ana");
            // Datos de ejemplo: las capturas no deben depender del anfitrión.
            let sys = System {
                user: "ana".into(),
                admin: true,
                host: "cairn".into(),
                kernel: "7.3.8-cairn".into(),
                cpu: "Intel Core i5-1135G7 · 8 hilos".into(),
                memory: 16 * 1024 * 1024 * 1024,
                version: "en desarrollo".into(),
                timezone: "America/Bogota".into(),
                interfaces: vec![
                    Interface { name: "enp2s0".into(), wireless: false, up: true, ipv4: vec!["192.168.1.24/24".into()], mac: "52:54:00:12:34:56".into() },
                    Interface { name: "wlan0".into(), wireless: true, up: false, ipv4: vec![], mac: "52:54:00:ab:cd:ef".into() },
                ],
                packages: vec![
                    Package { name: "bash".into(), version: "5.2.37-1".into(), desc: "The GNU Bourne Again shell".into(), bytes: 9_400_000 },
                    Package { name: "cairn-desktop".into(), version: "0.1-1".into(), desc: "Escritorio de CairnOS".into(), bytes: 14_800_000 },
                    Package { name: "linux-cairn".into(), version: "7.3.8-1".into(), desc: "Núcleo de CairnOS".into(), bytes: 142_000_000 },
                    Package { name: "mesa".into(), version: "25.3.1-1".into(), desc: "Open-source OpenGL drivers".into(), bytes: 96_000_000 },
                    Package { name: "pacman".into(), version: "7.0.0-1".into(), desc: "A library-based package manager".into(), bytes: 5_100_000 },
                ],
                disk: Disk { total: 256_000_000_000, free: 231_000_000_000, system: 3_900_000_000, home: 18_600_000_000, trash: 420_000_000, trash_items: 7, measured: true },
                signed_repo: true,
                encrypted: false,
            };
            let mut ui = Settings::new(prefs, sys, home);
            ui.section = value("--section").and_then(|id| Section::named(&id)).unwrap_or(Section::Appearance);
            let played = |name: &str, minutes: f64, fps, low| cairn_shell::games::Played { name: name.into(), started: 1_798_740_000, seconds: minutes * 60., fps, low };
            ui.played = vec![played("Hades", 25., 59.4, 44.), played("Metro: Last Light Redux", 72., 47.6, 31.2)];
            for (flag, path) in [("--zoneinfo", &mut ui.zoneinfo), ("--xkb-rules", &mut ui.xkb_rules), ("--locales", &mut ui.locales)] {
                if let Some(v) = value(flag) {
                    *path = v.into();
                }
            }
            let network = |ssid: &str, signal, security, saved, active| cairn_wifi::Network { ssid: ssid.into(), signal, security, saved, active };
            use cairn_wifi::Security;
            ui.wifi.receive(Ok(cairn_wifi::Report {
                adapter: true,
                enabled: true,
                networks: vec![
                    network("Casa", 82, Security::Password, false, false),
                    network("Biblioteca", 64, Security::Open, false, false),
                    network("Trabajo", 41, Security::Password, true, false),
                    network("Vecina 5G", 22, Security::Password, false, false),
                ],
                ..cairn_wifi::Report::default()
            }));
            if args.iter().any(|a| a == "--wifi-password") {
                use cairn_shell::{settings::Action, wifi::Press};
                ui.activate(Action::Wifi(Press::Choose("Casa".into())), (0., 0.));
                ui.input("clave segura");
            }
            if args.iter().any(|a| a == "--laptop") {
                use cairn_shell::controls::{Battery, Profile};
                ui.energy = cairn_shell::settings::energy::Energy {
                    battery: Some(Battery { percent: 64, charging: false, full: false, minutes: Some(185) }),
                    lid: true,
                    profiles: Profile::ALL.to_vec(),
                    profile: Some(Profile::Balanced),
                    can_suspend: true,
                };
            }
            if args.iter().any(|a| a == "--update-password") {
                ui.update.offer = vec![
                    ("cairn-desktop".into(), "2026.12.17.1623-1".into(), "2026.12.17.2049-1".into()),
                    ("cairn-kernel".into(), "7.3.8-3".into(), "7.3.8-4".into()),
                ];
                ui.update.password = Some("clave".into());
                ui.update.wrong = args.iter().any(|a| a == "--wrong");
                ui.focus = Some(cairn_shell::settings::Field::UpdatePassword);
            }
            let kind = match value("--pick").as_deref() {
                Some("zona") => Some(Pick::Zone),
                Some("idioma") => Some(Pick::Language),
                Some("region") => Some(Pick::Region),
                Some("teclado") => Some(Pick::Keyboard),
                _ => None,
            };
            if let Some(kind) = kind {
                ui.open_picker(kind);
                if let Some(q) = value("--query") {
                    ui.input(&q);
                }
            }
            if let Some(q) = value("--search") {
                ui.focus = Some(cairn_shell::settings::Field::Search);
                ui.input(&q);
            }
            if let Some(s) = value("--scroll").and_then(|v| v.parse::<f32>().ok()) {
                let _ = ui.paint(w, h, &mut cairn_shell::desktop_render::NoText);
                ui.scroll_by(s);
            }
            let mut text = cairn_shell::text::FontText::new().unwrap_or_else(|e| {
                eprintln!("cairn-settings: {e}");
                std::process::exit(1)
            });
            if let Err(e) = std::fs::write(&path, ui.paint(w, h, &mut text).to_ppm()) {
                eprintln!("cairn-settings: {e}");
                std::process::exit(1)
            }
            return;
        }
        #[cfg(not(all(target_os = "linux", feature = "fonts", feature = "wayland-layer-shell")))]
        {
            let _ = path;
            eprintln!("cairn-settings: compilado sin fuentes");
            std::process::exit(1)
        }
    }
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    if let Err(e) = cairn_shell::settings_wayland::run() {
        eprintln!("cairn-settings: {e}");
        std::process::exit(1)
    }
}
