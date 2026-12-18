//! Guardado de colocación a baja frecuencia; las escrituras salen del hilo gráfico.
use super::{CairnState, XdgToplevelSurfaceData};
use cairn_shell::session_restore::{self, Window as Saved};
use smithay::{
    desktop::Window,
    utils::{IsAlive, Logical, Point},
    wayland::compositor::with_states,
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

enum Save {
    Windows(Vec<Saved>, Option<mpsc::SyncSender<bool>>),
    Remove,
}
pub struct Restore {
    pending: Vec<Saved>,
    enabled: bool,
    /// Guardado final al salir: hasta un minuto después no se pisa. Si la salida
    /// se canceló, se vuelve a guardar con normalidad.
    frozen: Option<Instant>,
    next: Instant,
    started: Instant,
    last: Vec<Saved>,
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
            state.pending =
                session_restore::path().map_or_else(Vec::new, |p| session_restore::load(&p));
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
        if !freeze
            && !self.restore.pending.is_empty()
            && self.restore.started.elapsed() < Duration::from_secs(30)
        {
            return true;
        }
        let mut windows = Vec::new();
        for (key, window, saved) in &self.workspace_windows {
            if !window.alive() {
                continue;
            }
            let Some(top) = window.toplevel() else {
                continue;
            };
            let app = with_states(top.wl_surface(), |states| {
                states
                    .data_map
                    .get::<XdgToplevelSurfaceData>()
                    .and_then(|data| data.lock().unwrap().app_id.clone())
                    .unwrap_or_default()
            });
            let size = window.geometry().size;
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
            let location = self.space.element_location(window).unwrap_or(*saved);
            let space = self.workspaces.window_space(*key);
            let workspace = self
                .workspaces
                .spaces
                .iter()
                .position(|s| Some(s.id.as_str()) == space)
                .unwrap_or(0);
            let maximized=top.with_pending_state(|s|s.states.contains(smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Maximized));
            windows.push(Saved {
                app,
                workspace,
                x: location.x,
                y: location.y,
                width: size.w,
                height: size.h,
                maximized,
                minimized: self.toplevels.minimized.iter().any(|(w, _)| w == window),
            });
            if windows.len() == session_restore::MAX_WINDOWS {
                break;
            }
        }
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
        if windows != self.restore.last {
            if let Some(writer) = self.restore.writer()
                && writer
                    .try_send(Save::Windows(windows.clone(), None))
                    .is_ok()
            {
                self.restore.last = windows;
            }
        }
        true
    }
    pub fn restore_window_placement(&mut self, window: &Window) {
        struct Placed;
        if window.user_data().get::<Placed>().is_some() || self.restore.pending.is_empty() {
            return;
        }
        let Some(top) = window.toplevel() else { return };
        let app = with_states(top.wl_surface(), |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|data| data.lock().unwrap().app_id.clone())
                .unwrap_or_default()
        });
        let Some(at) = self.restore.pending.iter().position(|w| w.app == app) else {
            return;
        };
        let saved = self.restore.pending.remove(at);
        window.user_data().insert_if_missing(|| Placed);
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
            }
        }
        self.wake();
    }
}
