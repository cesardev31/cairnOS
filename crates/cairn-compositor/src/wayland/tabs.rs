//! Pestañas de ventanas: varias ventanas comparten un marco y la cabecera
//! enseña una pestaña por cada una. Solo la visible está en el `Space`; las
//! demás esperan fuera, en su escritorio, sin salir en el dock ni en Alt+Tab.
//!
//! Una app pide la siguiente ventana como pestaña con `tab` por el canal
//! privado (la Terminal lo hace con Ctrl+T): la próxima ventana nueva de la
//! misma app se une al grupo de la ventana con el foco.

use std::time::{Duration, Instant};

use smithay::desktop::Window;
use smithay::utils::{IsAlive, Logical, Rectangle, SERIAL_COUNTER};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;

use super::CairnState;

/// Tiempo que espera una petición de pestaña a que la app abra su ventana.
const PENDING: Duration = Duration::from_secs(5);

/// No quitar el foco a la pestaña anterior hasta que la nueva pueda adoptarse.
pub(super) struct DeferredFocus;

#[derive(Default)]
pub struct Tabs {
    /// Grupos de ventanas; `active` es la que se ve.
    pub groups: Vec<Group>,
    /// Ventana que recibirá la próxima nueva de su app como pestaña.
    pending: Option<(Window, Instant)>,
}

pub struct Group {
    pub windows: Vec<Window>,
    pub active: usize,
    /// El cliente puede retirar su buffer antes de destruir el toplevel.
    /// Se conserva el último rectángulo válido para mostrar la pestaña siguiente.
    placement: Rectangle<i32, Logical>,
}

impl Tabs {
    pub(super) fn group_of(&self, window: &Window) -> Option<usize> {
        self.groups.iter().position(|g| g.windows.contains(window))
    }

    /// Pestaña agrupada que no se ve.
    pub fn hidden(&self, window: &Window) -> bool {
        self.groups.iter().any(|g| g.windows.iter().enumerate().any(|(i, w)| w == window && i != g.active))
    }
}

pub fn app_id(window: &Window) -> String {
    window
        .toplevel()
        .and_then(|t| with_states(t.wl_surface(), |s| s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())))
        .unwrap_or_default()
}

pub fn title(window: &Window) -> String {
    window
        .toplevel()
        .and_then(|t| with_states(t.wl_surface(), |s| s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())))
        .unwrap_or_default()
}

impl CairnState {
    pub fn pending_tab(&self) -> bool {
        self.tabs.pending.as_ref().is_some_and(|(w, at)| w.alive() && at.elapsed() <= PENDING)
    }

    pub fn refresh_tab_placements(&mut self) {
        for i in 0..self.tabs.groups.len() {
            let group = &self.tabs.groups[i];
            let Some(window) = group.windows.get(group.active) else { continue };
            if let Some(content) = self.content_rect(window)
                && content.size.w > 1 && content.size.h > 1
            {
                self.tabs.groups[i].placement = content;
            }
        }
    }

    pub fn terminal_tabbar(&self, window: &Window) -> bool {
        app_id(window) == "org.cairnos.Terminal" && self.tab_count(window) > 1
    }

    pub fn decoration_height(&self, window: &Window) -> i32 {
        if super::decoration::own_header(window) || self.frameless(window) { return 0; }
        cairn_shell::decoration::header_height(self.terminal_tabbar(window))
    }

    /// En el modo consola una ventana entera no lleva marco, salvo que ahí estén sus pestañas.
    pub fn frameless(&self, window: &Window) -> bool {
        super::stage::bare(window) && !self.terminal_tabbar(window) && self.tab_count(window) < 2
    }

    /// Títulos de las pestañas del grupo de `window` (vacío si va sola).
    pub fn tab_titles(&self, window: &Window) -> Vec<String> {
        let Some(g) = self.tabs.group_of(window) else { return Vec::new() };
        self.tabs.groups[g].windows.iter().map(title).collect()
    }

    pub fn tab_index(&self, window: &Window) -> usize {
        self.tabs.group_of(window).map_or(0, |g| self.tabs.groups[g].active)
    }

    pub fn tab_count(&self, window: &Window) -> usize {
        self.tabs.group_of(window).map_or(0, |g| self.tabs.groups[g].windows.len())
    }

    /// `tab` por el canal privado: la próxima ventana de la app con el foco
    /// será una pestaña suya.
    pub fn request_tab(&mut self) -> bool {
        let Some(window) = self.space.elements().next_back().cloned() else { return false };
        // Las pestañas van en la cabecera de Cairn, que esta no tiene.
        if super::decoration::own_header(&window) { return false; }
        eprintln!("{{\"tabs\":\"request\",\"app_id\":{:?}}}", app_id(&window));
        self.tabs.pending = Some((window, Instant::now()));
        true
    }

    /// Ventana nueva: si hay una petición de pestaña de su app, se une al
    /// grupo, en el sitio y con el tamaño de la ventana que la pidió. Se llama
    /// en el primer commit, cuando la app ya dijo su `app_id`.
    pub fn adopt_tab(&mut self, window: &Window) {
        let Some((parent, at)) = self.tabs.pending.take() else { return };
        if at.elapsed() > PENDING || !parent.alive() || parent == *window || app_id(&parent) != app_id(window) {
            return;
        }
        let (Some(mut location), Some(mut content)) = (self.space.element_location(&parent), self.content_rect(&parent)) else {
            return;
        };
        // La segunda pestaña reserva su fila dentro del marco existente.
        if app_id(&parent) == "org.cairnos.Terminal" && self.tab_count(&parent) <= 1 {
            let extra = cairn_shell::decoration::TERMINAL_TABBAR_H;
            self.adjust_tab_restore(&parent, extra);
            if !super::decoration::is_fullscreen(&parent) {
                location.y += extra;
                content.size.h = (content.size.h - extra).max(1);
            }
        }
        let g = match self.tabs.group_of(&parent) {
            Some(g) => g,
            None => {
                self.tabs.groups.push(Group { windows: vec![parent.clone()], active: 0, placement: Rectangle::new(location, content.size) });
                self.tabs.groups.len() - 1
            }
        };
        let group = &mut self.tabs.groups[g];
        let at = group.windows.iter().position(|w| *w == parent).map_or(group.windows.len(), |i| i + 1);
        group.windows.insert(at, window.clone());
        group.active = at;
        self.copy_tab_layout(&parent, window);
        self.place_tab(window, location, content.size);
        self.space.unmap_elem(&parent);
        self.focus_window(window, SERIAL_COUNTER.next_serial());
        self.sync_toplevels();
        eprintln!("{{\"tabs\":\"adopted\",\"count\":{}}}", self.tabs.groups[g].windows.len());
    }

    /// Une `window` al grupo de `parent` sin enseñarla ni darle el foco, detrás
    /// de las pestañas que `before` señale. `parent` puede estar minimizada o en
    /// otro escritorio.
    pub fn join_tab(&mut self, parent: &Window, window: &Window, before: impl Fn(&Window) -> bool) {
        if super::decoration::own_header(parent) || super::decoration::own_header(window) { return; }
        let shown = self.tabs.group_of(parent).map_or_else(|| parent.clone(), |g| self.tabs.groups[g].windows[self.tabs.groups[g].active].clone());
        let Some((key, _, saved)) = self.workspace_windows.iter().find(|(_, w, _)| *w == shown).cloned() else { return };
        let minimized = self.toplevels.minimized.iter().position(|(w, _)| *w == shown);
        let mut location = minimized.map(|i| self.toplevels.minimized[i].1).or_else(|| self.space.element_location(&shown)).unwrap_or(saved);
        let mut size = shown.toplevel().and_then(|t| t.with_pending_state(|s| s.size)).unwrap_or_else(|| shown.geometry().size);
        if self.tabs.group_of(&shown).is_none() {
            if app_id(&shown) == "org.cairnos.Terminal" {
                let extra = cairn_shell::decoration::TERMINAL_TABBAR_H;
                self.adjust_tab_restore(&shown, extra);
                if !super::decoration::is_fullscreen(&shown) {
                    location.y += extra;
                    size.h = (size.h - extra).max(1);
                }
            }
            self.tabs.groups.push(Group { windows: vec![shown.clone()], active: 0, placement: Rectangle::new(location, size) });
            // La que se ve cede la fila de pestañas sin cambiar de altura en la pila.
            if let Some(i) = minimized {
                self.toplevels.minimized[i].1 = location;
            } else if self.space.element_location(&shown).is_some() {
                let above: Vec<Window> = self.space.elements().skip_while(|w| **w != shown).skip(1).cloned().collect();
                self.space.map_element(shown.clone(), location, false);
                for other in &above {
                    self.space.raise_element(other, false);
                }
            }
            if let Some(entry) = self.workspace_windows.iter_mut().find(|(_, w, _)| *w == shown) {
                entry.2 = location;
            }
            if let Some(top) = shown.toplevel() {
                top.with_pending_state(|s| s.size = Some(size));
                top.send_pending_configure();
            }
        }
        let Some(g) = self.tabs.group_of(&shown) else { return };
        let group = &mut self.tabs.groups[g];
        let at = group.windows.iter().position(|w| !before(w)).unwrap_or(group.windows.len());
        group.windows.insert(at, window.clone());
        if at <= group.active {
            group.active += 1;
        }
        self.copy_tab_layout(&shown, window);
        self.space.unmap_elem(window);
        let space = self.workspaces.window_space(key).map(str::to_owned);
        if let Some(entry) = self.workspace_windows.iter_mut().find(|(_, w, _)| w == window) {
            entry.2 = location;
            if let Some(space) = space {
                self.workspaces.move_window(entry.0, &space);
            }
        }
        if let Some(top) = window.toplevel() {
            top.with_pending_state(|s| {
                s.size = Some(size);
                s.states.unset(smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Activated);
            });
            top.send_pending_configure();
        }
        self.sync_toplevels();
        eprintln!("{{\"tabs\":\"joined\",\"count\":{}}}", self.tabs.groups[g].windows.len());
    }

    /// Pone `window` donde estaba la pestaña anterior, con su tamaño.
    fn place_tab(&mut self, window: &Window, location: smithay::utils::Point<i32, smithay::utils::Logical>, size: smithay::utils::Size<i32, smithay::utils::Logical>) {
        if let Some(g) = self.tabs.group_of(window) {
            self.tabs.groups[g].placement = Rectangle::new(location, size);
        }
        self.space.map_element(window.clone(), location, true);
        if let Some(entry) = self.workspace_windows.iter_mut().find(|(_, w, _)| w == window) {
            entry.2 = location;
        }
        if let Some(top) = window.toplevel() {
            top.with_pending_state(|s| s.size = Some(size));
            top.send_pending_configure();
        }
    }

    /// Muestra la pestaña `index` del grupo de `window`.
    pub fn show_tab(&mut self, window: &Window, index: usize) {
        let Some(g) = self.tabs.group_of(window) else { return };
        let group = &self.tabs.groups[g];
        let (Some(current), Some(next)) = (group.windows.get(group.active).cloned(), group.windows.get(index).cloned()) else { return };
        if current == next {
            self.focus_window(&next, SERIAL_COUNTER.next_serial());
            return;
        }
        let (Some(location), Some(content)) = (self.space.element_location(&current), self.content_rect(&current)) else { return };
        self.tabs.groups[g].active = index;
        self.copy_tab_layout(&current, &next);
        self.space.unmap_elem(&current);
        self.place_tab(&next, location, content.size);
        self.focus_window(&next, SERIAL_COUNTER.next_serial());
        self.sync_toplevels();
    }

    /// Lleva una ventana a otro escritorio y la quita de la vista. Sus pestañas
    /// van con ella: comparten marco, así que nunca quedan repartidas.
    pub fn move_window_to_workspace(&mut self, window: &Window, space: &str) -> bool {
        let group = self.tabs.group_of(window).map_or_else(|| vec![window.clone()], |g| self.tabs.groups[g].windows.clone());
        let location = group.iter().find_map(|w| self.space.element_location(w));
        let mut moved = false;
        for (key, _, saved) in self.workspace_windows.iter_mut().filter(|(_, w, _)| group.contains(w)) {
            if self.workspaces.move_window(*key, space) {
                moved = true;
                *saved = location.unwrap_or(*saved);
            }
        }
        if moved {
            for window in &group {
                self.space.unmap_elem(window);
            }
        }
        moved
    }

    /// Ctrl+Tab y Ctrl+Mayús+Tab: la pestaña siguiente o la anterior de la
    /// ventana con el foco, si tiene.
    pub fn step_tab(&mut self, forward: bool) {
        let Some(window) = self.space.elements().next_back().cloned() else { return };
        let Some(g) = self.tabs.group_of(&window) else { return };
        let n = self.tabs.groups[g].windows.len();
        let active = self.tabs.groups[g].active;
        let next = if forward { (active + 1) % n } else { (active + n - 1) % n };
        self.show_tab(&window, next);
    }

    /// La × de una pestaña: pide a esa ventana que se cierre.
    pub fn close_tab(&mut self, window: &Window, index: usize) {
        let Some(g) = self.tabs.group_of(window) else { return };
        if let Some(window) = self.tabs.groups[g].windows.get(index).cloned() {
            self.request_close_tab(&window);
        }
    }

    /// Una ventana se cierra: sale de su grupo; si era la visible, se ve la de
    /// al lado en su sitio. Con una sola ventana el grupo desaparece.
    pub fn tab_closed(&mut self, window: &Window) {
        let Some(g) = self.tabs.group_of(window) else { return };
        let place = self.tabs.groups[g].placement;
        let group = &mut self.tabs.groups[g];
        let index = group.windows.iter().position(|w| w == window).unwrap_or(0);
        let was_active = index == group.active;
        group.windows.remove(index);
        if group.active > index || group.active >= group.windows.len() {
            group.active = group.active.saturating_sub(1);
        }
        let next = group.windows.get(group.active).cloned();
        let collapse = group.windows.len() == 1 && app_id(window) == "org.cairnos.Terminal";
        if group.windows.len() <= 1 {
            self.tabs.groups.remove(g);
        }
        if (was_active || collapse) && let Some(next) = next {
            if was_active { self.copy_tab_layout(window, &next); }
            let mut location = place.loc;
            let mut size = place.size;
            if collapse {
                let extra = cairn_shell::decoration::TERMINAL_TABBAR_H;
                self.adjust_tab_restore(&next, -extra);
                if !super::decoration::is_fullscreen(&next) {
                    location.y -= extra;
                    size.h += extra;
                }
            }
            if was_active { self.space.unmap_elem(window); }
            self.place_tab(&next, location, size);
            if was_active { self.focus_window(&next, SERIAL_COUNTER.next_serial()); }
        }
        self.sync_toplevels();
    }
}
