//! Asistente de instalación de CairnOS.
//!
//! `cairn-onboarding --render-ppm RUTA [--step N] [--state instalando|instalado] [--size AxB]`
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
            ui.step = value("--step").and_then(|v| v.parse().ok()).unwrap_or(0).min(8);
            ui.reached = ui.step;
            ui.clock = ("15:42".into(), "martes, 15 de diciembre".into());
            if ui.step >= 4 {
                ui.selected = Some(0);
                ui.plan = Plan::new(&ui.disks[0], 512, 0).ok();
            }
            if ui.step > 4 {
                ui.fields = ["Cesar".into(), "cesar".into(), "contraseña larga".into(), "contraseña larga".into()];
            }
            ui.advanced = args.iter().any(|a| a == "--advanced");
            if args.iter().any(|a| a == "--menu") {
                ui.menu = true;
            }
            match value("--state").as_deref() {
                Some("instalando") => {
                    ui.installing = true;
                    ui.progress = 46;
                    ui.message = "Copiando el sistema al disco".into();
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
