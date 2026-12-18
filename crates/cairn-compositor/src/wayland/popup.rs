//! Menús emergentes (`xdg_popup`): menús contextuales, desplegables, sugerencias
//! y tooltips de las aplicaciones. Se colocan dentro de la salida según su
//! `positioner`, se dibujan con su ventana y, cuando la app lo pide, toman el
//! teclado y el puntero hasta que se cierran (un clic fuera los descarta).

use smithay::desktop::{
    PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy, find_popup_root_surface,
    get_popup_toplevel_coords,
};
use smithay::input::Seat;
use smithay::input::pointer::Focus;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::utils::Serial;
use smithay::wayland::shell::xdg::{PopupSurface, PositionerState};

use super::CairnState;

impl CairnState {
    pub(super) fn popup_created(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        self.unconstrain_popup(&surface);
        match self.popups.track_popup(PopupKind::Xdg(surface)) {
            Ok(()) => eprintln!("{{\"popup\":\"new\"}}"),
            Err(error) => eprintln!("cairn-compositor: popup: {error}"),
        }
    }

    pub(super) fn popup_repositioned(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        self.unconstrain_popup(&surface);
        surface.send_repositioned(token);
    }

    /// Primer commit: el popup recibe su configure; después se sigue su estado.
    pub(super) fn popup_commit(
        &mut self,
        surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
    ) {
        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
            && let Err(error) = popup.send_configure()
        {
            eprintln!("cairn-compositor: popup configure: {error}");
        }
    }

    /// Mueve o voltea el popup para que quepa en la pantalla de su ventana.
    fn unconstrain_popup(&self, popup: &PopupSurface) {
        let kind = PopupKind::Xdg(popup.clone());
        let Ok(root) = find_popup_root_surface(&kind) else {
            return;
        };
        let Some(window) = self
            .space
            .elements()
            .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &root))
        else {
            return;
        };
        let Some(location) = self.space.element_location(window) else {
            return;
        };
        // La pantalla en la que está la ventana, no siempre la principal: si no,
        // el menú de una ventana del segundo monitor se desplaza a la principal.
        let mut target = self.area_of(window);
        target.loc -= location;
        target.loc -= get_popup_toplevel_coords(&kind);
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }

    /// `xdg_popup.grab`: teclado y puntero para el menú hasta que se cierre.
    pub(super) fn popup_grab(&mut self, surface: PopupSurface, seat: WlSeat, serial: Serial) {
        let Some(seat) = Seat::<Self>::from_resource(&seat) else {
            return;
        };
        let kind = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&kind) else {
            return;
        };
        let mut grab = match self.popups.grab_popup(root, kind, &seat, serial) {
            Ok(grab) => grab,
            Err(error) => {
                eprintln!("{{\"popup\":\"grab-denied\",\"reason\":\"{error:?}\"}}");
                return;
            }
        };
        if let Some(keyboard) = seat.get_keyboard() {
            if keyboard.is_grabbed()
                && !(keyboard.has_grab(serial)
                    || keyboard.has_grab(grab.previous_serial().unwrap_or(serial)))
            {
                eprintln!("{{\"popup\":\"grab-denied\",\"reason\":\"keyboard\"}}");
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            keyboard.set_focus(self, grab.current_grab(), serial);
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        if let Some(pointer) = seat.get_pointer() {
            if pointer.is_grabbed()
                && !(pointer.has_grab(serial)
                    || pointer.has_grab(grab.previous_serial().unwrap_or_else(|| grab.serial())))
            {
                eprintln!("{{\"popup\":\"grab-denied\",\"reason\":\"pointer\"}}");
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        }
        eprintln!("{{\"popup\":\"grab\"}}");
    }
}
