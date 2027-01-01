//! Inventario y control de ventanas para el dock mediante el protocolo estándar
//! `wlr-foreign-toplevel-management-v1` (versión 2: también la pantalla completa).
use super::CairnState;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::desktop::{WindowSurfaceType, layer_map_for_output};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1 as Handle},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER};

use super::animation::{AnimationKind, frame_of};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;

/// Versión del protocolo que se ofrece.
pub const VERSION: u32 = 2;
/// `zwlr_foreign_toplevel_handle_v1.state.fullscreen`.
const FULLSCREEN: u32 = 3;

#[derive(Default)]
pub struct Toplevels {
    pub minimized: Vec<(Window, Point<i32, Logical>)>,
    managers: Vec<Manager>,
    handles: Vec<(Manager, Window, Handle, Snapshot)>,
    /// Icono de cada ventana en el dock (`set_rectangle`), en la salida.
    icons: Vec<(Window, Rectangle<i32, Logical>)>,
}

impl Toplevels {
    pub fn icon_rect(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        self.icons
            .iter()
            .find(|(w, _)| w == window)
            .map(|(_, r)| *r)
    }
}

#[derive(Default, PartialEq)]
struct Snapshot {
    title: String,
    app_id: String,
    states: Vec<u32>,
    /// Pantalla en la que se ve; ninguna si está minimizada o en otro escritorio.
    output: Option<Output>,
}

impl Snapshot {
    /// La ventana pasa de una pantalla a otra. Un cliente que aún no conoce la nueva se queda
    /// sin saberlo.
    fn send_output(&self, previous: Option<&Output>, handle: &Handle) {
        let Some(client) = handle.client() else { return };
        for output in previous.into_iter().flat_map(|o| o.client_outputs(&client)) {
            handle.output_leave(&output);
        }
        for output in self.output.iter().flat_map(|o| o.client_outputs(&client)) {
            handle.output_enter(&output);
        }
    }

    /// Los estados que entiende este cliente: la pantalla completa es de la versión 2.
    fn send_states(&self, handle: &Handle) {
        let known = self.states.iter().filter(|s| **s != FULLSCREEN || handle.version() >= 2);
        handle.state(known.flat_map(|s| s.to_ne_bytes()).collect());
    }
}

impl CairnState {
    pub fn minimize_window(&mut self, window: &Window) {
        let Some(location) = self.space.element_location(window) else {
            return;
        };
        if let Some(content) = self.content_rect(window) {
            let target = self.dock_target(window);
            self.start_animation(
                window,
                AnimationKind::Minimize,
                frame_of(content, self.decoration_height(&window)),
                target,
                content,
            );
        }
        self.space.unmap_elem(window);
        self.leave(window);
        self.toplevels.minimized.push((window.clone(), location));
        self.decorations.drag = None;
        self.resize = None;
        let next = self.space.elements().next_back().cloned();
        if let Some(next) = next {
            self.focus_window(&next, SERIAL_COUNTER.next_serial());
        } else if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        eprintln!("{{\"window\":\"minimize\"}}");
    }

    pub fn restore_window(&mut self, window: &Window, activate: bool) {
        if activate
            && let Some((key, _, _)) = self.workspace_windows.iter().find(|(_, w, _)| w == window)
            && let Some(space) = self.workspaces.window_space(*key).map(str::to_owned)
        {
            self.switch_workspace(&space);
        }
        if let Some(index) = self
            .toplevels
            .minimized
            .iter()
            .position(|(w, _)| w == window)
        {
            let (window, location) = self.toplevels.minimized.remove(index);
            self.space.map_element(window.clone(), location, false);
            if let Some(content) = self.content_rect(&window) {
                let icon = self.dock_target(&window);
                self.start_animation(
                    &window,
                    AnimationKind::Restore,
                    icon,
                    frame_of(content, self.decoration_height(&window)),
                    content,
                );
            }
            eprintln!("{{\"window\":\"unminimize\"}}");
        }
        if activate {
            self.focus_window(window, SERIAL_COUNTER.next_serial());
        }
    }

    fn snapshot(&self, window: &Window) -> Snapshot {
        let Some(top) = window.toplevel() else {
            return Snapshot::default();
        };
        let (title, app_id) = with_states(top.wl_surface(), |states| {
            let data = states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .unwrap()
                .lock()
                .unwrap();
            (
                data.title.clone().unwrap_or_default(),
                data.app_id.clone().unwrap_or_default(),
            )
        });
        let mut flags = Vec::new();
        if top.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized)) {
            flags.push(0u32);
        }
        if self.toplevels.minimized.iter().any(|(w, _)| w == window) {
            flags.push(1);
        }
        // Con la consola encima, lo que se usa sigue siendo lo de antes: la barra y el dock no
        // vuelven a asomar sobre el juego.
        let focus = match self.console_in_front() {
            true => self.layer_keyboard_restore.clone(),
            false => self.seat.get_keyboard().and_then(|k| k.current_focus()),
        };
        if focus.as_ref() == Some(top.wl_surface()) {
            flags.push(2);
        }
        if super::decoration::is_fullscreen(window) {
            flags.push(FULLSCREEN);
        }
        Snapshot {
            title,
            app_id,
            states: flags,
            output: self.space.element_location(window).and_then(|_| {
                let area = self.area_of(window);
                self.desktop_outputs().into_iter().find(|(_, corner)| *corner == area.loc).map(|(output, _)| output)
            }),
        }
    }

    /// Publica solo cambios; un dock que se reconecta recibe también las ocultas.
    pub fn sync_toplevels(&mut self) {
        self.refresh_tab_placements();
        self.toplevels
            .minimized
            .retain(|(window, _)| window.alive());
        self.toplevels.icons.retain(|(window, _)| window.alive());
        self.prune_animations();
        let windows: Vec<_> = self
            .space
            .elements()
            .cloned()
            .chain(self.workspace_windows.iter().map(|(_, w, _)| w.clone()))
            .chain(self.toplevels.minimized.iter().map(|(w, _)| w.clone()))
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .filter(|w| w.alive() && w.geometry().size.w > 0 && !self.tabs.hidden(w))
            .collect();
        let listed: Vec<_> = windows
            .iter()
            .map(|window| {
                let snapshot = self.snapshot(window);
                (window.clone(), snapshot.title, snapshot.app_id)
            })
            .collect();
        self.capture.sync(&listed);
        // Las dos listas de ventanas van en el mismo orden: el escritorio
        // empareja por él las que comparten app y título.
        let windows = self.capture.windows();
        self.toplevels.managers.retain(Resource::is_alive);
        let mut handles = std::mem::take(&mut self.toplevels.handles);
        handles.retain(|(manager, window, handle, _)| {
            if !windows.contains(window) {
                if handle.is_alive() {
                    handle.closed();
                }
                false
            } else {
                // Un handle destruido por el cliente queda como marca: no se
                // vuelve a anunciar esa ventana al mismo manager.
                handle.is_alive() || manager.is_alive()
            }
        });
        for manager in &self.toplevels.managers {
            let Some(client) = manager.client() else {
                continue;
            };
            for window in &windows {
                if !handles
                    .iter()
                    .any(|(m, w, _, _)| m == manager && w == window)
                    && let Ok(handle) = client.create_resource::<Handle, _, Self>(
                        &self.display_handle,
                        manager.version(),
                        window.clone(),
                    )
                {
                    manager.toplevel(&handle);
                    let snapshot = self.snapshot(window);
                    handle.title(snapshot.title.clone());
                    handle.app_id(snapshot.app_id.clone());
                    snapshot.send_output(None, &handle);
                    snapshot.send_states(&handle);
                    handle.done();
                    handles.push((manager.clone(), window.clone(), handle, snapshot));
                }
            }
        }
        for (_, window, handle, previous) in &mut handles {
            if !handle.is_alive() {
                continue;
            }
            let next = self.snapshot(window);
            if *previous != next {
                if previous.title != next.title {
                    handle.title(next.title.clone());
                }
                if previous.app_id != next.app_id {
                    handle.app_id(next.app_id.clone());
                }
                if previous.output != next.output {
                    next.send_output(previous.output.as_ref(), handle);
                }
                if previous.states != next.states {
                    next.send_states(handle);
                }
                handle.done();
                *previous = next;
            }
        }
        self.toplevels.handles = handles;
    }
}

impl GlobalDispatch<Manager, ()> for CairnState {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<Manager>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        state.toplevels.managers.push(init.init(resource, ()));
        state.sync_toplevels();
    }
}
impl Dispatch<Manager, ()> for CairnState {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &Manager,
        request: manager::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let manager::Request::Stop = request {
            state.toplevels.managers.retain(|m| m != resource);
            resource.finished();
        }
    }
}
impl Dispatch<Handle, Window> for CairnState {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &Handle,
        request: handle::Request,
        window: &Window,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if !window.alive() {
            return;
        }
        match request {
            handle::Request::SetMinimized => state.minimize_window(window),
            handle::Request::UnsetMinimized => state.restore_window(window, false),
            handle::Request::Activate { seat } => {
                if smithay::input::Seat::<Self>::from_resource(&seat).as_ref() == Some(&state.seat)
                {
                    state.person_chose(window);
                    state.restore_window(window, true);
                }
            }
            handle::Request::Close => state.request_close(window),
            handle::Request::SetMaximized => {
                state.restore_window(window, false);
                if let Some(top) = window.toplevel() {
                    state.maximize(top);
                }
            }
            handle::Request::UnsetMaximized => {
                if let Some(top) = window.toplevel() {
                    state.unmaximize(top);
                }
            }
            handle::Request::SetFullscreen { output } => {
                state.restore_window(window, false);
                if let Some(top) = window.toplevel() {
                    let on = state.requested_area(output.as_ref());
                    state.fullscreen(top, on);
                }
            }
            handle::Request::UnsetFullscreen => {
                if let Some(top) = window.toplevel() {
                    state.unfullscreen(top);
                }
            }
            handle::Request::SetRectangle { width, height, .. } if width < 0 || height < 0 => {
                resource.post_error(handle::Error::InvalidRectangle, "dimensiones negativas");
            }
            handle::Request::SetRectangle {
                surface,
                x,
                y,
                width,
                height,
            } => {
                state.toplevels.icons.retain(|(w, _)| w != window);
                // Tamaño cero: el cliente retira la sugerencia.
                if width == 0 || height == 0 {
                    return;
                }
                let origin = state.layer_home(&surface).and_then(|(output, corner)| {
                    let map = layer_map_for_output(&output);
                    let layer = map.layer_for_surface(&surface, WindowSurfaceType::TOPLEVEL)?;
                    map.layer_geometry(layer).map(|geometry| corner + geometry.loc)
                });
                if let Some(origin) = origin {
                    let rect = Rectangle::new(origin + Point::from((x, y)), (width, height).into());
                    state.toplevels.icons.push((window.clone(), rect));
                }
            }
            _ => {}
        }
    }
}
