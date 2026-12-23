//! Asistente de instalación de CairnOS.
//!
//! `cairn-onboarding --render-ppm RUTA [--step N] [--elegidas] [--buscar TEXTO] [--iconos] [--idioma ID] [--state instalando|instalado] [--size AxB]`
//! compone un paso en CPU para capturas de referencia, con discos de ejemplo.
fn main() {
    cairn_shell::clock::follow_system_zone();
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    if let Some(path) = value("--render-ppm") {
        #[cfg(all(target_os = "linux", feature = "fonts"))]
        {
            use cairn_installer::{Disk, GIB, Plan};
            use cairn_shell::onboarding::Onboarding;
            let (w, h) = value("--size")
                .and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
                .unwrap_or((1280u32, 800u32));
            let mut ui = Onboarding::default();
            ui.disks = vec![
                Disk { id: "a".into(), name: "Samsung SSD 980 PRO".into(), path: "/dev/nvme0n1".into(), bytes: 512 * GIB, partitions: vec![], blocked: None },
                Disk { id: "b".into(), name: "Memoria USB de instalación".into(), path: "/dev/sda".into(), bytes: 32 * GIB, partitions: vec![], blocked: Some("medio".into()) },
            ];
            ui.step = value("--step").and_then(|v| v.parse().ok()).unwrap_or(0).min(7);
            ui.reached = ui.step;
            ui.clock = ("15:42".into(), "martes, 15 de diciembre".into());
            if ui.step >= 4 {
                ui.selected = Some(0);
                ui.plan = Plan::new(&ui.disks[0], 512, 0).ok();
            }
            if ui.step > 4 {
                ui.fields = ["Cesar".into(), "cesar".into(), "contraseña larga".into(), "contraseña larga".into(), String::new(), String::new()];
            }
            // Con `--elegidas` (o desde el resumen) hay navegador y algunas apps marcadas.
            if ui.step > 6 || args.iter().any(|a| a == "--elegidas") {
                ui.browser = Some(1);
                for i in [0, 4, 9] {
                    if let Some(on) = ui.picked.get_mut(i) {
                        *on = true;
                    }
                }
            }
            // Con `--iconos` descarga de Flathub los iconos reales, como el asistente.
            if args.iter().any(|a| a == "--iconos") {
                for id in ui.missing_icons() {
                    if let Some(icon) = cairn_shell::store::flathub_icon(&id) {
                        ui.set_icon(id, &icon);
                    }
                }
            }
            if let Some(q) = value("--buscar") {
                ui.fields[4] = q;
            }
            ui.advanced = args.iter().any(|a| a == "--advanced");
            use cairn_shell::onboarding::Menu;
            ui.menu = match value("--menu").as_deref() {
                Some("idioma") => Some(Menu::Language),
                Some("region") => Some(Menu::Region),
                Some("teclado") => Some(Menu::Keyboard),
                _ => None,
            };
            if let Some(l) = value("--idioma") {
                if let Some(i) = cairn_shell::i18n::index(&l) {
                    ui.activate(cairn_shell::onboarding::Action::Language(i));
                    cairn_shell::i18n::set(&l);
                }
            }
            // Redes de ejemplo; con `--wifi elegida` se pide la contraseña de una.
            if let Some(mode) = value("--wifi") {
                use cairn_wifi::{Link, Network, Report, Security};
                let net = |name: &str, signal, security, saved, active| Network { ssid: name.into(), signal, security, saved, active };
                ui.wifi.known = true;
                ui.wifi.report = Report {
                    adapter: true, enabled: true, link: Link::Idle, ssid: Vec::new(), signal: 0,
                    networks: vec![net("Casa", 82, Security::Password, false, false), net("Vecina", 64, Security::Password, false, false), net("Cafetería", 41, Security::Open, false, false), net("Oficina 5G", 33, Security::Password, true, false)],
                    ..Default::default()
                };
                if mode == "elegida" {
                    ui.wifi.chosen = Some(b"Casa".to_vec());
                    ui.fields[5] = "clave-segura".into();
                }
            }
            match value("--state").as_deref() {
                Some("instalando") => {
                    ui.installing = true;
                    ui.progress = 46;
                    ui.message = "Copiando CairnOS".into();
                }
                Some("instalado") => ui.done = true,
                _ => {}
            }
            let mut text = match cairn_shell::text::FontText::new() {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("cairn-onboarding: {e}");
                    std::process::exit(1)
                }
            };
            let canvas = ui.paint(w, h, &mut text);
            if args.iter().any(|a| a == "--widgets") {
                for wd in &ui.widgets {
                    let r = wd.rect;
                    println!("{:?} centro=({:.0},{:.0}) activo={}", wd.action, r.x + r.w / 2., r.y + r.h / 2., wd.enabled);
                }
            }
            if let Err(e) = std::fs::write(&path, canvas.to_ppm()) {
                eprintln!("cairn-onboarding: {e}");
                std::process::exit(1)
            }
            return;
        }
    }
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    match cairn_shell::onboarding_wayland::run() {
        // Código 0 solo si CairnOS quedó instalado: la sesión del medio apaga el equipo.
        Ok(true) => {}
        Ok(false) => std::process::exit(3),
        Err(error) => {
            eprintln!("cairn-onboarding: {error}");
            std::process::exit(1)
        }
    }
    #[cfg(not(all(target_os = "linux", feature = "wayland-layer-shell")))]
    eprintln!("El asistente requiere Wayland en Linux");
}
