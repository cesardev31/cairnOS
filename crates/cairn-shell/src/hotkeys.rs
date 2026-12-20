//! Teclas especiales del teclado y de las teclas Fn de los portátiles.
//!
//! El compositor las recibe antes que nadie (`XF86AudioRaiseVolume`,
//! `XF86MonBrightnessUp`…) y las anota, una por línea, al final de
//! `$XDG_RUNTIME_DIR/cairn-keys`. El escritorio lee lo nuevo, hace el cambio con
//! los mismos controles que el panel rápido y lo enseña en la isla.
//!
//! Lo que no necesita al escritorio (panel táctil, suspender) lo resuelve el
//! compositor y solo avisa del resultado con [`Hotkey::TouchpadOn`] u
//! [`Hotkey::TouchpadOff`].
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

/// Cuánto sube o baja el volumen o el brillo en cada pulsación.
pub const STEP: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    VolumeUp,
    VolumeDown,
    Mute,
    MicMute,
    BrightnessUp,
    BrightnessDown,
    PlayPause,
    Next,
    Previous,
    /// Tecla de modo avión (`KEY_RFKILL`, `XF86WLAN`).
    Airplane,
    TouchpadOn,
    TouchpadOff,
    /// Tecla de pantallas (`XF86Display`, Super + P): cambia cómo se usan.
    Displays,
    /// Super + V: historial del portapapeles.
    Clipboard,
    Overview,
    /// Vista de todas las ventanas del escritorio (tres dedos hacia arriba, Super + ↑).
    Windows,
    /// Tres dedos hacia abajo: cierra la vista de ventanas.
    WindowsClose,
    WindowNext,
    WindowPrevious,
    /// Se soltó Alt/Super tras Alt + Tab: activar la ventana elegida.
    WindowCommit,
    /// Esc durante Alt + Tab: cerrar el selector sin cambiar.
    WindowCancel,
    /// La captura de pantalla ya está guardada (la manda el compositor).
    Screenshot,
    /// Pantalla congelada lista para elegir zona o ventana (Super + Mayús + S).
    Snip,
}

impl Hotkey {
    const ALL: [(Self, &'static str); 23] = [
        (Self::VolumeUp, "volume-up"),
        (Self::VolumeDown, "volume-down"),
        (Self::Mute, "mute"),
        (Self::MicMute, "mic-mute"),
        (Self::BrightnessUp, "brightness-up"),
        (Self::BrightnessDown, "brightness-down"),
        (Self::PlayPause, "play-pause"),
        (Self::Next, "next"),
        (Self::Previous, "previous"),
        (Self::Airplane, "airplane"),
        (Self::TouchpadOn, "touchpad-on"),
        (Self::TouchpadOff, "touchpad-off"),
        (Self::Displays, "displays"),
        (Self::Clipboard, "clipboard"),
        (Self::Overview, "overview"),
        (Self::Windows, "windows"),
        (Self::WindowsClose, "windows-close"),
        (Self::WindowNext, "window-next"),
        (Self::WindowPrevious, "window-previous"),
        (Self::WindowCommit, "window-commit"),
        (Self::WindowCancel, "window-cancel"),
        (Self::Screenshot, "screenshot"),
        (Self::Snip, "snip"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(k, _)| *k == self).map_or("", |(_, n)| n)
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
    }
}

/// Selección circular estable, incluso sin foco o con una sola ventana.
pub fn next_window(active: Option<usize>, count: usize, reverse: bool) -> Option<usize> {
    if count == 0 { return None; }
    Some(match (active.filter(|i| *i < count), reverse) {
        (Some(i), true) => (i + count - 1) % count,
        (Some(i), false) => (i + 1) % count,
        (None, true) => count - 1,
        (None, false) => 0,
    })
}

/// Pantalla congelada para el recorte (Super + Mayús + S), la deja el compositor.
pub fn snip_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-snip.png"))
}

pub fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-keys"))
}

/// Lo usa el compositor: añade la tecla al final del archivo.
pub fn send(key: Hotkey) -> bool {
    let Some(path) = path() else { return false };
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(format!("{}\n", key.name()).as_bytes()))
        .is_ok()
}

/// Lo usa el escritorio: recuerda hasta dónde leyó. Al empezar salta lo que ya
/// había, que es de una sesión del escritorio anterior.
pub struct Reader {
    offset: u64,
}

impl Reader {
    pub fn new() -> Self {
        let offset = path().and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len());
        Self { offset }
    }

    /// Teclas pulsadas desde la última vez.
    pub fn poll(&mut self) -> Vec<Hotkey> {
        let Some(path) = path() else { return Vec::new() };
        let Ok(len) = std::fs::metadata(&path).map(|m| m.len()) else { return Vec::new() };
        if len < self.offset {
            // El compositor empezó de nuevo con un archivo vacío.
            self.offset = 0;
        }
        if len == self.offset {
            return Vec::new();
        }
        let mut text = String::new();
        let read = std::fs::File::open(&path).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.offset))?;
            f.read_to_string(&mut text)
        });
        if read.is_err() {
            return Vec::new();
        }
        // Una línea a medio escribir se deja para la próxima vez.
        let complete = text.rfind('\n').map_or(0, |i| i + 1);
        self.offset += complete as u64;
        text[..complete].lines().filter_map(Hotkey::parse).collect()
    }
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

/// Nuevo valor tras subir o bajar un paso, entre `min` y 100.
pub fn stepped(current: u8, up: bool, min: u8) -> u8 {
    let next = if up { current.saturating_add(STEP) } else { current.saturating_sub(STEP) };
    // Se cae en múltiplos del paso: de 47 se sube a 50, no a 52.
    let next = if up { next / STEP * STEP } else { next.div_ceil(STEP) * STEP };
    next.clamp(min, 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorre_ventanas_en_ambos_sentidos() {
        assert_eq!(next_window(None, 0, false), None);
        assert_eq!(next_window(None, 3, false), Some(0));
        assert_eq!(next_window(None, 3, true), Some(2));
        assert_eq!(next_window(Some(2), 3, false), Some(0));
        assert_eq!(next_window(Some(0), 3, true), Some(2));
        assert_eq!(next_window(Some(0), 1, true), Some(0));
    }

    #[test]
    fn los_nombres_van_y_vuelven() {
        for (key, name) in Hotkey::ALL {
            assert_eq!(Hotkey::parse(name), Some(key));
            assert_eq!(key.name(), name);
        }
        assert_eq!(Hotkey::parse("otra"), None);
    }

    #[test]
    fn los_pasos_caen_en_multiplos_y_no_se_salen() {
        assert_eq!(stepped(47, true, 0), 50);
        assert_eq!(stepped(47, false, 0), 45);
        assert_eq!(stepped(50, true, 0), 55);
        assert_eq!(stepped(98, true, 0), 100);
        assert_eq!(stepped(3, false, 0), 0);
        assert_eq!(stepped(3, false, 1), 1);
    }

    #[test]
    fn el_lector_ve_solo_lo_nuevo_y_lineas_enteras() {
        let dir = std::env::temp_dir().join(format!("cairn-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: la prueba es la única que mira esta variable en este proceso.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        std::fs::write(dir.join("cairn-keys"), "mute\n").unwrap();
        let mut reader = Reader::new();
        assert!(reader.poll().is_empty());
        assert!(send(Hotkey::VolumeUp) && send(Hotkey::Airplane));
        let mut f = std::fs::OpenOptions::new().append(true).open(dir.join("cairn-keys")).unwrap();
        f.write_all(b"next").unwrap();
        assert_eq!(reader.poll(), vec![Hotkey::VolumeUp, Hotkey::Airplane]);
        f.write_all(b"\n").unwrap();
        assert_eq!(reader.poll(), vec![Hotkey::Next]);
        std::fs::write(dir.join("cairn-keys"), "").unwrap();
        assert!(send(Hotkey::Mute));
        assert_eq!(reader.poll(), vec![Hotkey::Mute]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
