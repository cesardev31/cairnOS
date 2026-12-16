//! Teclados elegidos en Ajustes: se aplican a las ventanas abiertas sin cerrar
//! la sesión, y Super + Espacio pasa de uno a otro.
use super::CairnState;
use smithay::input::keyboard::XkbConfig;
use std::time::Duration;

/// Cada cuánto se mira si Ajustes guardó otros teclados (solo lee la fecha del archivo).
pub const POLL: Duration = Duration::from_millis(400);

impl CairnState {
    pub fn reload_keyboards(&mut self) {
        let Some(wanted) = cairn_shell::preferences::cached().1.map(|p| p.keyboard) else {
            return;
        };
        if self.keyboards.as_ref() == Some(&wanted) {
            return;
        }
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let (layout, variant) = cairn_shell::keyboards::xkb(&wanted);
        let config = XkbConfig { layout: &layout, variant: &variant, ..XkbConfig::default() };
        match keyboard.set_xkb_config(self, config) {
            Ok(()) => {
                eprintln!("{{\"compositor\":\"keyboards\",\"layouts\":{wanted:?}}}");
                publish(0);
            }
            // Se conserva el anterior: siempre hay con qué escribir.
            Err(error) => eprintln!("cairn-compositor: teclado {wanted:?}: {error}"),
        }
        self.keyboards = Some(wanted);
    }

    /// Pasa al siguiente teclado; no hace nada si solo hay uno.
    pub fn next_keyboard(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let active = keyboard.with_xkb_state(self, |mut context| {
            let count = context.xkb().lock().unwrap().layouts().count();
            (count > 1).then(|| {
                context.cycle_next_layout();
                context.xkb().lock().unwrap().active_layout().0
            })
        });
        if let Some(active) = active {
            eprintln!("{{\"compositor\":\"keyboard\",\"active\":{active}}}");
            publish(active);
        }
    }
}

/// Deja a la vista del escritorio qué teclado está activo.
fn publish(active: u32) {
    if let Some(path) = cairn_shell::keyboards::active_path()
        && let Err(error) = std::fs::write(&path, active.to_string())
    {
        eprintln!("cairn-compositor: {}: {error}", path.display());
    }
}
