//! El modo consola visto desde el compositor: quién lo llama (el botón central del mando o
//! Super + G) y qué se está jugando. La consola en sí es una capa de `cairn-console`.

use std::time::{Duration, Instant};

use cairn_shell::gamepad::{GUIDE_HELD, GuideFinder};
use cairn_shell::hotkeys::{self, Hotkey};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};

use super::CairnState;

/// Nombre de su capa.
const LAYER: &str = cairn_shell::CONSOLE_LAYER;
/// Cada cuánto se buscan mandos nuevos.
const LOOK: Duration = Duration::from_secs(2);
/// Tecla con la que el núcleo entrega el botón central cuando se lo quita a los programas:
/// `KEY_GAMES`, más los 8 que suma xkb.
pub const GUIDE_KEY: u32 = 0x1a1 + 8;

fn call(key: Hotkey) {
    let sent = hotkeys::send(key);
    eprintln!("{{\"input\":\"hotkey\",\"key\":\"{}\",\"sent\":{sent}}}", key.name());
}

/// Vigila el botón central de los mandos que haya y de los que se conecten.
pub fn watch(handle: &LoopHandle<'static, CairnState>) -> Result<(), String> {
    let (mut finder, events) = (GuideFinder::default(), handle.clone());
    let look = move |_, _: &mut (), _: &mut CairnState| {
        for guide in finder.fresh() {
            let source = Generic::new(guide, Interest::READ, Mode::Level);
            let added = events.insert_source(source, |_, guide, state| {
                // SAFETY: solo se lee; el descriptor sigue siendo de la fuente.
                let Some(seen) = (unsafe { guide.get_mut() }).read() else { return Ok(PostAction::Remove) };
                seen.into_iter().for_each(|down| state.guide_pressed(down));
                Ok(PostAction::Continue)
            });
            if let Err(e) = added {
                eprintln!("cairn-compositor: no se pudo vigilar un mando: {e}");
            }
        }
        TimeoutAction::ToDuration(LOOK)
    };
    handle.insert_source(Timer::immediate(), look).map(drop).map_err(|e| format!("no se pudieron vigilar los mandos: {e}"))
}

impl CairnState {
    /// Un toque abre la consola o su panel, al soltar; mantenerlo saca lo que hay abierto sin
    /// esperar a soltarlo.
    pub fn guide_pressed(&mut self, down: bool) {
        self.pad_used();
        if self.lock.active {
            self.guide_held = None;
            return;
        }
        if !down {
            // Si ya contó como mantenido, soltarlo no es otra cosa.
            if self.guide_held.take().is_some() {
                call(Hotkey::Console);
            }
            return;
        }
        let now = Instant::now();
        self.guide_held = Some(now);
        let held = self.timers.insert_source(Timer::from_duration(GUIDE_HELD), move |_, _, state| {
            if state.guide_held == Some(now) {
                state.guide_held = None;
                call(Hotkey::ConsoleOpen);
            }
            TimeoutAction::Drop
        });
        if let Err(e) = held {
            eprintln!("cairn-compositor: {e}");
        }
    }

    /// Alguien usa el mando: cuenta como tocar el teclado.
    pub fn pad_used(&mut self) {
        self.last_use = std::time::Instant::now();
        self.lock.input();
        if self.power.input() {
            self.wake();
        }
    }

    /// La consola está delante, con el teclado.
    pub fn console_in_front(&self) -> bool {
        let Some(surface) = self.seat.get_keyboard().and_then(|k| k.current_focus()) else { return false };
        self.layer_home(&surface).is_some_and(|(output, _)| {
            smithay::desktop::layer_map_for_output(&output)
                .layer_for_surface(&surface, smithay::desktop::WindowSurfaceType::TOPLEVEL)
                .is_some_and(|l| l.namespace() == LAYER)
        })
    }
}
