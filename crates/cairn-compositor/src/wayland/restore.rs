//! Guardado de colocación a baja frecuencia; las escrituras salen del hilo gráfico.
use super::CairnState;
use cairn_shell::session_restore::{self, Window as Saved};
use smithay::{
    desktop::Window,
    utils::{IsAlive, Logical, Point, Rectangle},
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// Ventana que volvió: su puesto (0 era la de delante), su grupo y su pestaña.
struct Placed {
    rank: usize,
    group: u32,
    tab: usize,
}
/// Proceso del shell de una Terminal, para no buscarlo cada vez.
#[derive(Default)]
struct Shell(std::cell::Cell<Option<i32>>);

fn is_terminal(app: &str) -> bool {
    app == "foot" || app == session_restore::TERMINAL
}

enum Save {
    Windows(Vec<Saved>, Option<mpsc::SyncSender<bool>>),
    Remove,
}
/// Hasta cuándo se espera a las ventanas de la sesión anterior.
const RESTORING: Duration = Duration::from_secs(180);
/// Un cambio se escribe cuando lleva este tiempo quieto: menos disco, y al
/// apagar no se guarda la sesión a medio cerrar.
const SETTLED: Duration = Duration::from_secs(3);

pub struct Restore {
    /// Ventanas por volver y su puesto: la 0 era la de delante.
    pending: Vec<(usize, Saved)>,
    enabled: bool,
    /// Guardado final al salir: hasta un minuto después no se pisa. Si la salida
    /// se canceló, se vuelve a guardar con normalidad.
    frozen: Option<Instant>,
    next: Instant,
    started: Instant,
    last: Vec<Saved>,
    /// Estado aún sin escribir y desde cuándo está así.
    changed: Option<(Vec<Saved>, Instant)>,
    /// Primer número de grupo que no usó la sesión anterior.
    groups: u32,
    writer: Option<mpsc::SyncSender<Save>>,
}
impl Default for Restore {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            pending: Vec::new(),
            enabled: false,
            frozen: None,
            next: now,
            started: now,
            last: Vec::new(),
            changed: None,
            groups: 1,
            writer: None,
        }
    }
}
impl Restore {
    pub fn new() -> Self {
        let mut state = Self::default();
        state.enabled = cairn_shell::preferences::cached()
            .1
            .is_some_and(|p| p.restore_session);
        if state.enabled {
            state.last =
                session_restore::path().map_or_else(Vec::new, |p| session_restore::load(&p));
            state.groups = state.last.iter().map(|w| w.group).max().unwrap_or(0).saturating_add(1);
            state.pending = state.last.iter().cloned().enumerate().collect();
        }
        state
    }
    fn writer(&mut self) -> Option<&mpsc::SyncSender<Save>> {
        if self.writer.is_none() {
            let path = session_restore::path()?;
            let (tx, rx) = mpsc::sync_channel(2);
            std::thread::spawn(move || {
                while let Ok(work) = rx.recv() {
                    match work {
                        Save::Windows(windows, ack) => {
                            let ok = session_restore::save(&path, &windows).is_ok();
                            if let Some(ack) = ack {
                                let _ = ack.send(ok);
                            }
                        }
                        Save::Remove => {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                }
            });
            self.writer = Some(tx);
        }
        self.writer.as_ref()
    }
}
impl CairnState {
    fn terminal_process(&self, window: &Window) -> Option<i32> {
        use smithay::reexports::wayland_server::Resource;
        let client = window.toplevel()?.wl_surface().client()?;
        Some(client.get_credentials(&self.display_handle).ok()?.pid)
    }
    /// Programa en marcha en una Terminal; `None` en las demás ventanas.
    pub(super) fn terminal_program(&self, window: &Window) -> Option<String> {
        if !is_terminal(&super::tabs::app_id(window)) {
            return None;
        }
        let shell = window.user_data().get_or_insert(Shell::default);
        let mut known = shell.0.get();
        let program = session_restore::running_program(self.terminal_process(window)?, &mut known);
        shell.0.set(known);
        program
    }
    pub fn restore_tick(&mut self, freeze: bool) -> bool {
        let now = Instant::now();
        let frozen = self.restore.frozen.is_some_and(|at| now.duration_since(at) < Duration::from_secs(60));
        if !freeze && (frozen || now < self.restore.next) {
            return true;
        }
        self.restore.next = now + Duration::from_secs(1);
        let enabled = cairn_shell::preferences::cached()
            .1
            .is_some_and(|p| p.restore_session);
        if !enabled {
            if self.restore.enabled {
                self.restore.pending.clear();
                if let Some(writer) = self.restore.writer() {
                    let _ = writer.send(Save::Remove);
                }
            }
            self.restore.enabled = false;
            return true;
        }
        self.restore.enabled = true;
        // Las que no volvieron a tiempo ya no se esperan: abrir esa app horas
        // después no debe llevarla al sitio de la sesión anterior.
        if self.restore.started.elapsed() > RESTORING {
            self.restore.pending.clear();
        }
        let stack: Vec<&Window> = self.space.elements().rev().collect();
        let mut windows = Vec::new();
        for (key, window, saved) in &self.workspace_windows {
            if !window.alive() {
                continue;
            }
            let Some(top) = window.toplevel() else {
                continue;
            };
            let mut app = super::tabs::app_id(window);
            // De una pestaña oculta valen el sitio y el estado de la que se ve.
            let group = self.tabs.group_of(window);
            let tab = group.map_or(0, |g| self.tabs.groups[g].windows.iter().position(|w| w == window).unwrap_or(0));
            let shown = group.map_or(window, |g| &self.tabs.groups[g].windows[self.tabs.groups[g].active]);
            let size = shown.geometry().size;
            if !session_restore::valid_app(&app)
                || size.w <= 0
                || size.h <= 0
                || matches!(
                    app.as_str(),
                    "org.cairnos.Dialog"
                        | "org.cairnos.Greeter"
                        | "org.cairnos.Installer"
                        | "org.cairnos.Onboarding"
                )
            {
                continue;
            }
            let mut location = self.space.element_location(shown).unwrap_or(*saved);
            let mut size = size;
            let space = self.workspaces.window_space(*key);
            let workspace = self
                .workspaces
                .spaces
                .iter()
                .position(|s| Some(s.id.as_str()) == space)
                .unwrap_or(0);
            let maximized=shown.toplevel().unwrap_or(top).with_pending_state(|s|s.states.contains(smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Maximized));
            // De una maximizada interesa el tamaño al que volverá.
            if maximized && let Some(before) = super::decoration::before_maximize(shown) {
                (location, size) = (before.loc, before.size);
            }
            // Al volver, la fila de pestañas se reserva de nuevo dentro del marco.
            if self.terminal_tabbar(shown) {
                // Fuera de la vista no repinta: su tamaño es el último que se le pidió.
                if !maximized && self.space.element_location(shown).is_none() {
                    size = shown.toplevel().unwrap_or(top).with_pending_state(|s| s.size).unwrap_or(size);
                }
                location.y -= cairn_shell::decoration::TERMINAL_TABBAR_H;
                size.h += cairn_shell::decoration::TERMINAL_TABBAR_H;
            }
            let directory = if is_terminal(&app) {
                app = session_restore::TERMINAL.into();
                let shell = window.user_data().get_or_insert(Shell::default);
                let mut known = shell.0.get();
                let directory = self.terminal_process(window).and_then(|foot| session_restore::shell_directory(foot, &mut known));
                shell.0.set(known);
                directory
            } else {
                None
            };
            // El número que ya tenía el grupo lo comparte con las que faltan por volver.
            let known = |w: &Window| w.user_data().get::<Placed>().map(|p| p.group).filter(|g| *g != 0);
            let group = match group {
                Some(g) => self.tabs.groups[g].windows.iter().find_map(known).unwrap_or(self.restore.groups.saturating_add(g as u32)),
                None => known(window).unwrap_or(0),
            };
            let minimized = self.toplevels.minimized.iter().any(|(w, _)| w == shown);
            let depth = stack.iter().position(|w| *w == shown).unwrap_or(usize::MAX);
            let hidden = space != Some(self.workspaces.active.as_str());
            windows.push(((hidden, minimized, depth, group, window != shown, tab), Saved {
                app,
                workspace,
                x: location.x,
                y: location.y,
                width: size.w,
                height: size.h,
                maximized,
                minimized,
                group,
                tab,
                directory,
            }));
        }
        // Se reabren en este orden: primero lo que se tenía delante; al final, lo
        // minimizado y los otros escritorios. Las que faltan por volver no se pierden.
        windows.sort_by_key(|(order, _)| *order);
        let mut windows: Vec<Saved> = windows.into_iter().map(|(_, w)| w).collect();
        windows.extend(self.restore.pending.iter().map(|(_, w)| w.clone()));
        windows.truncate(session_restore::MAX_WINDOWS);
        if freeze {
            let (tx, rx) = mpsc::sync_channel(1);
            if self
                .restore
                .writer()
                .is_none_or(|writer| writer.send(Save::Windows(windows, Some(tx))).is_err())
            {
                return false;
            }
            self.restore.frozen = Some(now);
            return rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false);
        }
        if windows == self.restore.last {
            self.restore.changed = None;
            return true;
        }
        match &self.restore.changed {
            Some((waiting, since)) if *waiting == windows => {
                if now.duration_since(*since) >= SETTLED
                    && let Some(writer) = self.restore.writer()
                    && writer.try_send(Save::Windows(windows.clone(), None)).is_ok()
                {
                    self.restore.last = windows;
                    self.restore.changed = None;
                }
            }
            _ => self.restore.changed = Some((windows, now)),
        }
        true
    }
    pub fn restore_window_placement(&mut self, window: &Window) {
        if window.user_data().get::<Placed>().is_some() || self.restore.pending.is_empty() {
            return;
        }
        let Some(top) = window.toplevel() else { return };
        let app = super::tabs::app_id(window);
        let at = if is_terminal(&app) {
            // Cada Terminal se reconoce por la carpeta en la que se pidió abrir. La
            // que la persona abra mientras tanto no ocupa el sitio de otra.
            if self.pending_tab() {
                return;
            }
            let asked = self.terminal_process(window).and_then(session_restore::requested_directory);
            self.restore.pending.iter().position(|(_, w)| {
                w.app == session_restore::TERMINAL && w.directory.as_ref().filter(|d| d.is_dir()) == asked.as_ref()
            })
        } else {
            self.restore.pending.iter().position(|(_, w)| w.app == app)
        };
        let Some(at) = at else { return };
        let (rank, saved) = self.restore.pending.remove(at);
        window.user_data().insert_if_missing(|| Placed { rank, group: saved.group, tab: saved.tab });
        // La primera de su grupo trae el marco; las demás se unen sin enseñarse.
        if saved.group != 0
            && let Some(parent) = self
                .workspace_windows
                .iter()
                .map(|(_, w, _)| w)
                .find(|w| *w != window && w.alive() && w.user_data().get::<Placed>().is_some_and(|p| p.group == saved.group))
                .cloned()
        {
            self.join_tab(&parent, window, |w| w.user_data().get::<Placed>().is_some_and(|p| p.tab < saved.tab));
            let front = self.space.elements().next_back().cloned();
            if let Some(front) = front {
                self.focus_window(&front, smithay::utils::SERIAL_COUNTER.next_serial());
            } else if let Some(keyboard) = self.seat.get_keyboard() {
                keyboard.set_focus(self, None, smithay::utils::SERIAL_COUNTER.next_serial());
            }
            self.wake();
            return;
        }
        while self.workspaces.spaces.len() <= saved.workspace {
            self.create_workspace(None);
        }
        let position = Point::<i32, Logical>::from((saved.x, saved.y));
        let area = self
            .desktop_areas()
            .into_iter()
            .find(|area| area.contains(position))
            .unwrap_or_else(|| self.primary_area());
        let width = saved.width.min(area.size.w).max(1);
        let height = saved.height.min(area.size.h - 34).max(1);
        let location = (
            saved
                .x
                .clamp(area.loc.x, area.loc.x + (area.size.w - width).max(0)),
            saved
                .y
                .clamp(area.loc.y + 34, area.loc.y + (area.size.h - height).max(34)),
        );
        self.space.map_element(window.clone(), location, false);
        top.with_pending_state(|s| s.size = Some((width, height).into()));
        top.send_configure();
        if saved.maximized {
            self.maximize(top);
            // Aún no ha pintado: su tamaño normal es el guardado.
            super::decoration::set_before_maximize(window, Rectangle::new(location.into(), (width, height).into()));
        }
        if saved.minimized {
            self.minimize_window(window);
        }
        let placed = self
            .space
            .element_location(window)
            .unwrap_or(Point::from(location));
        if let Some((key, _, location)) = self
            .workspace_windows
            .iter_mut()
            .find(|(_, w, _)| w == window)
        {
            *location = placed;
            let target = self.workspaces.spaces[saved.workspace].id.clone();
            self.workspaces.move_window(*key, &target);
            if target != self.workspaces.active {
                self.space.unmap_elem(window);
                // Se vuelve al escritorio en el que se estaba.
                if rank == 0 {
                    self.switch_workspace(&target);
                }
            }
        }
        // Llega detrás de lo que tenía delante y de lo que la persona haya abierto
        // mientras tanto, sin quitarle el teclado.
        let above: Vec<Window> = self
            .space
            .elements()
            .filter(|w| *w != window && w.user_data().get::<Placed>().is_none_or(|p| p.rank < rank))
            .cloned()
            .collect();
        for other in &above {
            self.space.raise_element(other, false);
        }
        if let Some(front) = above.last() {
            self.focus_window(front, smithay::utils::SERIAL_COUNTER.next_serial());
        } else if self.space.element_location(window).is_none()
            && let Some(keyboard) = self.seat.get_keyboard()
        {
            // Quedó minimizada o en otro escritorio: no debe recibir teclas.
            keyboard.set_focus(self, None, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.wake();
    }
}
