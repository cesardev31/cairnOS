//! Modelo de espacios (escritorios virtuales) y gestión de ventanas por espacio.

use cairn_theme::motion::MotionSpec;

use crate::window::{Rect, ShellWindow, SnapEdge};

/// Nombre visible de un escritorio: los numerados van en el idioma elegido.
pub fn display_name(name: &str) -> String {
    match name.strip_prefix("Escritorio ").map(str::parse::<u32>) {
        Some(Ok(n)) => crate::i18n::trf("Escritorio {}", &[&n]),
        _ => name.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    pub id: String,
    pub label: String,
}

/// Gestor de espacios virtuales y orden de foco (análogo a `SpacesPanel.jsx`).
#[derive(Debug, Clone)]
pub struct SpacesState {
    pub spaces: Vec<Space>,
    pub active_space_id: String,
    pub windows: Vec<ShellWindow>,
    next_space_num: u32,
    next_z: u32,
    /// Progreso `[0.0, 1.0]` de la transición de cambio de espacio (280 ms).
    pub switch_progress: f32,
}

impl Default for SpacesState {
    fn default() -> Self {
        Self::new()
    }
}

impl SpacesState {
    pub fn new() -> Self {
        Self {
            spaces: vec![Space {
                id: String::from("d1"),
                label: String::from("Escritorio 1"),
            }],
            active_space_id: String::from("d1"),
            windows: Vec::new(),
            next_space_num: 2,
            next_z: 1,
            switch_progress: 1.0,
        }
    }

    pub fn add_space(&mut self) -> String {
        let num = self.next_space_num;
        self.next_space_num += 1;
        let id = format!("d{num}");
        self.spaces.push(Space {
            id: id.clone(),
            label: format!("Escritorio {num}"),
        });
        id
    }

    /// Elimina un espacio (nunca el último) y reubica sus ventanas al primer espacio restante.
    pub fn remove_space(&mut self, space_id: &str) -> bool {
        if self.spaces.len() <= 1 {
            return false;
        }
        let Some(pos) = self.spaces.iter().position(|s| s.id == space_id) else {
            return false;
        };
        self.spaces.remove(pos);
        let fallback = self.spaces[0].id.clone();
        for win in &mut self.windows {
            if win.space_id == space_id {
                win.space_id = fallback.clone();
            }
        }
        if self.active_space_id == space_id {
            self.active_space_id = fallback;
        }
        true
    }

    pub fn switch_to(&mut self, space_id: &str, reduced_motion: bool) -> bool {
        if !self.spaces.iter().any(|s| s.id == space_id) {
            return false;
        }
        if self.active_space_id != space_id {
            self.active_space_id = space_id.to_owned();
            self.switch_progress = if reduced_motion { 1.0 } else { 0.0 };
        }
        true
    }

    pub fn open_window(
        &mut self,
        id: impl Into<String>,
        title: impl Into<String>,
        rect: Rect,
        reduced_motion: bool,
    ) {
        let z = self.next_z;
        self.next_z += 1;
        let win = ShellWindow::new(id, title, self.active_space_id.clone(), rect, z, reduced_motion);
        self.windows.push(win);
    }

    pub fn move_window_to_space(&mut self, win_id: &str, space_id: &str) -> bool {
        if !self.spaces.iter().any(|s| s.id == space_id) {
            return false;
        }
        if let Some(win) = self.windows.iter_mut().find(|w| w.id == win_id) {
            win.space_id = space_id.to_owned();
            return true;
        }
        false
    }

    pub fn focus_window(&mut self, win_id: &str, reduced_motion: bool) -> bool {
        let Some(target_space) = self
            .windows
            .iter()
            .find(|w| w.id == win_id)
            .map(|w| w.space_id.clone())
        else {
            return false;
        };
        self.switch_to(&target_space, reduced_motion);
        let z = self.next_z;
        self.next_z += 1;
        if let Some(win) = self.windows.iter_mut().find(|w| w.id == win_id) {
            win.minimized = false;
            win.z_order = z;
        }
        true
    }

    pub fn snap_window(&mut self, win_id: &str, edge: Option<SnapEdge>, maximized: bool) -> bool {
        if let Some(win) = self.windows.iter_mut().find(|w| w.id == win_id) {
            win.maximized = maximized;
            win.snap = if maximized { None } else { edge };
            return true;
        }
        false
    }

    pub fn visible_windows(&self) -> Vec<&ShellWindow> {
        let mut list: Vec<&ShellWindow> = self
            .windows
            .iter()
            .filter(|w| w.space_id == self.active_space_id && !w.minimized)
            .collect();
        list.sort_by_key(|w| w.z_order);
        list
    }

    pub fn tick(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        let mut active = false;
        if self.switch_progress < 1.0 {
            if reduced_motion {
                self.switch_progress = 1.0;
            } else {
                let dur_secs = MotionSpec::SPACE_SWITCH.duration_ms as f32 / 1000.0;
                self.switch_progress = (self.switch_progress + dt_secs / dur_secs).min(1.0);
                if self.switch_progress < 1.0 {
                    active = true;
                }
            }
        }
        for win in &mut self.windows {
            if win.tick(dt_secs, reduced_motion) {
                active = true;
            }
        }
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manages_spaces_window_migration_and_switch_animation() {
        let mut spaces = SpacesState::new();
        let d2 = spaces.add_space();
        spaces.open_window("notes", "Notas", Rect::new(100.0, 100.0, 600.0, 400.0), true);
        assert_eq!(spaces.visible_windows().len(), 1);

        assert!(spaces.move_window_to_space("notes", &d2));
        assert_eq!(spaces.visible_windows().len(), 0);

        assert!(spaces.switch_to(&d2, false));
        assert_eq!(spaces.switch_progress, 0.0);
        assert_eq!(spaces.visible_windows().len(), 1);

        // Avanza 280 ms -> transición completa.
        spaces.tick(0.28, false);
        assert_eq!(spaces.switch_progress, 1.0);

        // Al eliminar d2, la ventana migra a d1 y no se pierde.
        assert!(spaces.remove_space(&d2));
        assert_eq!(spaces.active_space_id, "d1");
        assert_eq!(spaces.visible_windows().len(), 1);
        // No se puede eliminar el último espacio.
        assert!(!spaces.remove_space("d1"));
    }
}
