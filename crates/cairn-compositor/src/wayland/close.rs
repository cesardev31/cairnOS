//! Cerrar una ventana entera, con todas sus pestañas. Si en la Terminal se
//! perdería algo, antes lo pregunta `cairn-dialog`.
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use cairn_shell::terminal_close::close_question;
use smithay::{
    desktop::Window,
    utils::{IsAlive, SERIAL_COUNTER},
};

use super::CairnState;

/// Pregunta abierta: qué se cerrará si la respuesta es sí.
pub struct Question {
    window: Window,
    whole: bool,
    answer: Receiver<bool>,
}

impl CairnState {
    /// Cierra `window` y las pestañas que comparten su marco.
    pub fn request_close(&mut self, window: &Window) {
        self.ask_close(window, true);
    }

    /// Cierra solo esa pestaña.
    pub fn request_close_tab(&mut self, window: &Window) {
        self.ask_close(window, false);
    }

    fn windows_to_close(&self, window: &Window, whole: bool) -> Vec<Window> {
        match self.tabs.group_of(window) {
            Some(g) if whole => self.tabs.groups[g].windows.clone(),
            _ => vec![window.clone()],
        }
    }

    fn ask_close(&mut self, window: &Window, whole: bool) {
        let windows = self.windows_to_close(window, whole);
        let running: Vec<String> = windows.iter().filter_map(|w| self.terminal_program(w)).collect();
        let Some(arguments) = close_question(windows.len(), &running) else {
            return close_all(&windows);
        };
        // Una pregunta a la vez: otra pulsación trae la que ya está abierta.
        if self.closing.is_some() {
            let dialog = self.space.elements().find(|w| super::tabs::app_id(w) == cairn_shell::DIALOG_APP_ID).cloned();
            if let Some(dialog) = dialog {
                self.focus_window(&dialog, SERIAL_COUNTER.next_serial());
            }
            return;
        }
        let (send, answer) = channel();
        let mut dialog = cairn_shell::launch::localized("cairn-dialog");
        dialog
            .args(arguments)
            .env("WAYLAND_DISPLAY", &self.socket_name)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        std::thread::spawn(move || {
            // 1 es «Cancelar». Si no se pudo preguntar, el botón cierra igualmente.
            let close = dialog.status().map_or(true, |status| matches!(status.code(), Some(0 | 2)));
            let _ = send.send(close);
        });
        eprintln!("{{\"close\":\"ask\",\"windows\":{},\"running\":{}}}", windows.len(), running.len());
        self.closing = Some(Question { window: window.clone(), whole, answer });
    }

    /// Recoge la respuesta. Las pestañas se miran ahora: pudieron cambiar.
    pub fn close_tick(&mut self) {
        let Some(question) = &self.closing else { return };
        let close = match question.answer.try_recv() {
            Ok(close) => close,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => false,
        };
        let Some(question) = self.closing.take() else { return };
        eprintln!("{{\"close\":\"answer\",\"accepted\":{close}}}");
        if close {
            close_all(&self.windows_to_close(&question.window, question.whole));
        } else if question.window.alive() && self.space.element_location(&question.window).is_some() {
            self.focus_window(&question.window, SERIAL_COUNTER.next_serial());
        }
        self.wake();
    }
}

fn close_all(windows: &[Window]) {
    for top in windows.iter().filter(|w| w.alive()).filter_map(Window::toplevel) {
        top.send_close();
    }
}
