//! Quién se queda delante. Mientras alguien juega o ve un vídeo a pantalla completa, las
//! ventanas que abren otros programas (los avisos y tiendas de Steam, un chat) esperan
//! detrás: antes le quitaban el teclado y sacaban la barra y el dock.

use std::time::{Duration, Instant};

use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;

use super::CairnState;
use super::decoration::is_fullscreen;
use super::pointer::root_of;

/// Lo que se abre desde el escritorio (la caja de apps, un aviso) sí pasa delante: se ha
/// pedido. Es lo que puede tardar en salir la ventana de una app.
const ASKED: Duration = Duration::from_secs(30);

/// Marca de la ventana que nació con algo a pantalla completa delante.
pub struct Waiting;

/// Lo que se mira de una ventana para decidir.
#[derive(Default)]
struct Face {
    app: String,
    fullscreen: bool,
    parent: Option<WlSurface>,
}

fn face(window: &Window) -> Face {
    let Some(top) = window.toplevel() else { return Face::default() };
    let app = with_states(top.wl_surface(), |states| {
        states.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())
    });
    Face { app: app.unwrap_or_default(), fullscreen: is_fullscreen(window), parent: top.parent() }
}

pub fn app_of(window: &Window) -> String {
    face(window).app
}

pub fn title_of(window: &Window) -> String {
    let Some(top) = window.toplevel() else { return String::new() };
    let title = with_states(top.wl_surface(), |states| {
        states.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())
    });
    title.unwrap_or_default()
}

/// Ventanas de juegos de Windows: las de Steam (`steam_app_<id>`) y las de otros lanzadores.
pub fn is_game(app: &str) -> bool {
    app.starts_with("steam_app_") || app.to_ascii_lowercase().ends_with(".exe")
}

/// ¿Puede ponerse delante de lo que está a pantalla completa? Sí las suyas (un diálogo o un
/// error del juego), otro juego, lo que también pide pantalla completa y las preguntas del
/// sistema.
fn may_cover(front: &str, child: bool, app: &str, fullscreen: bool) -> bool {
    child || fullscreen || (!app.is_empty() && app == front) || is_game(app) || app == cairn_shell::DIALOG_APP_ID
}

impl CairnState {
    /// La ventana a pantalla completa que se está usando y no debe taparse. La Terminal
    /// no cuenta: lo que se abre desde ella se pidió en ella.
    pub fn front(&self) -> Option<Window> {
        if self.desktop_used.is_some_and(|at| at.elapsed() < ASKED) {
            return None;
        }
        self.focused_fullscreen().filter(|w| face(w).app != "org.cairnos.Terminal")
    }

    fn focused_fullscreen(&self) -> Option<Window> {
        self.window_in_use().filter(is_fullscreen)
    }

    /// La ventana que tiene el teclado, aunque lo tenga un menú suyo.
    pub fn window_in_use(&self) -> Option<Window> {
        let focus = root_of(&self.seat.get_keyboard()?.current_focus()?);
        self.space.elements().find(|w| w.toplevel().is_some_and(|t| *t.wl_surface() == focus)).cloned()
    }

    /// `window` puede pasar delante de `front`.
    pub fn may_cover(&self, front: &Window, window: &Window) -> bool {
        let new = face(window);
        let child = new.parent.is_some() && new.parent.as_ref() == front.toplevel().map(|t| t.wl_surface());
        may_cover(&face(front).app, child, &new.app, new.fullscreen)
    }

    /// Primera imagen de una ventana que nació detrás: ya se sabe de quién es.
    pub fn settle_waiting(&mut self, window: &Window) {
        if window.user_data().get::<Waiting>().is_none() {
            return;
        }
        if self.front().is_none_or(|front| self.may_cover(&front, window)) {
            self.focus_window(window, SERIAL_COUNTER.next_serial());
        } else {
            eprintln!("{{\"window\":\"behind\",\"app_id\":{:?}}}", face(window).app);
        }
    }

    /// Si se fue la ventana que tenía el teclado (`gone`, o cualquiera ya muerta), lo
    /// recibe la que queda delante. Antes no lo tenía nadie hasta el siguiente clic.
    pub fn recover_focus(&mut self, gone: Option<&WlSurface>) {
        if self.lock.active {
            return;
        }
        let lost = |s: &WlSurface| !s.is_alive() || Some(s) == gone;
        let next = self.space.elements().next_back().cloned();
        if self.layer_keyboard_restore.as_ref().is_some_and(lost) {
            self.layer_keyboard_restore = next.as_ref().and_then(|w| w.toplevel()).map(|t| t.wl_surface().clone());
        }
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        if !keyboard.current_focus().as_ref().is_some_and(lost) {
            return;
        }
        match next {
            Some(window) => self.focus_window(&window, SERIAL_COUNTER.next_serial()),
            None => keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial()),
        }
    }

    pub fn focus_tick(&mut self) {
        self.recover_focus(None);
        // Una ventana de detrás que se maximiza o cambia de sitio sube en la pila: la que
        // está a pantalla completa con el teclado sigue siendo la de delante.
        if let Some(front) = self.focused_fullscreen()
            && self.space.elements().next_back() != Some(&front)
        {
            self.space.raise_element(&front, true);
        }
    }

    /// La persona usó el escritorio: lo que se abra ahora lo ha pedido.
    pub fn desktop_was_used(&mut self) {
        self.desktop_used = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::{is_game, may_cover};

    #[test]
    fn delante_de_un_juego_solo_lo_suyo() {
        let metro = "steam_app_412020";
        assert!(!may_cover(metro, false, "steam", false), "un aviso de Steam espera detrás");
        assert!(!may_cover(metro, false, "", false), "sin nombre, también");
        assert!(may_cover(metro, false, metro, false), "sus propias ventanas");
        assert!(may_cover(metro, true, "zenity", false), "sus diálogos");
        assert!(may_cover("steam", false, metro, false), "un juego que abre el modo Big Picture");
        assert!(may_cover("steam", false, "hl2_linux", true), "o uno de Linux a pantalla completa");
        assert!(may_cover(metro, false, cairn_shell::DIALOG_APP_ID, false), "las preguntas del sistema");
        assert!(is_game("CrashBandicoot.EXE") && !is_game("steam"));
    }
}
