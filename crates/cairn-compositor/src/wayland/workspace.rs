//! Modelo y pertenencia real de ventanas a escritorios.
use std::collections::BTreeMap;

pub const MAX_CONTROL_REQUEST: usize = 4096;

/// Acumula una sola petición de línea sin permitir crecimiento ilimitado.
#[derive(Debug, Default)]
pub struct ControlLine(Vec<u8>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlLineError {
    TooLarge,
    InvalidUtf8,
}

impl ControlLine {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Option<&str>, ControlLineError> {
        if self.0.len().saturating_add(bytes.len()) > MAX_CONTROL_REQUEST {
            return Err(ControlLineError::TooLarge);
        }
        self.0.extend_from_slice(bytes);
        let end = self.0.iter().position(|byte| *byte == b'\n');
        let Some(end) = end else { return Ok(None) };
        let line =
            std::str::from_utf8(&self.0[..end]).map_err(|_| ControlLineError::InvalidUtf8)?;
        Ok(Some(line))
    }

    pub fn finish(&self) -> Result<Option<&str>, ControlLineError> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let line = std::str::from_utf8(&self.0).map_err(|_| ControlLineError::InvalidUtf8)?;
        Ok(Some(line.trim_end_matches('\r')))
    }
}

/// Resultado de leer lo disponible en una conexión del canal de control.
#[derive(Debug, PartialEq, Eq)]
pub enum ControlPump {
    /// Aún no hay línea completa; esperar más datos.
    Pending,
    /// Petición completa (sin el salto de línea).
    Line(String),
    /// Fin, error o petición inválida: cerrar la conexión sin responder.
    Closed,
}

/// Lee de un socket no bloqueante sin bloquear nunca el bucle del compositor.
/// Cierra en fin de archivo, error, UTF-8 inválido o petición demasiado larga.
pub fn pump_control(stream: &mut impl std::io::Read, request: &mut ControlLine) -> ControlPump {
    let mut chunk = [0u8; 512];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => {
                return match request.finish() {
                    Ok(Some(line)) => ControlPump::Line(line.to_owned()),
                    _ => ControlPump::Closed,
                };
            }
            Ok(count) => match request.push(&chunk[..count]) {
                Ok(Some(line)) => return ControlPump::Line(line.to_owned()),
                Ok(None) => {}
                Err(error) => {
                    eprintln!("cairn-compositor: petición de espacios rechazada: {error:?}");
                    return ControlPump::Closed;
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                return ControlPump::Pending;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return ControlPump::Closed,
        }
    }
}

/// Escribe la respuesta sin bloquear; si el cliente no la lee, se descarta.
pub fn reply_control(stream: &mut impl std::io::Write, response: &[u8]) {
    let mut written = 0;
    while written < response.len() {
        match stream.write(&response[written..]) {
            Ok(0) => break,
            Ok(count) => written += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct WorkspaceModel {
    pub spaces: Vec<Workspace>,
    pub active: String,
    members: BTreeMap<u64, String>,
    next_space: u64,
    next_window: u64,
}

impl Default for WorkspaceModel {
    fn default() -> Self {
        Self {
            spaces: vec![Workspace {
                id: "workspace-1".into(),
                name: "Escritorio 1".into(),
            }],
            active: "workspace-1".into(),
            members: BTreeMap::new(),
            next_space: 2,
            next_window: 1,
        }
    }
}

impl WorkspaceModel {
    pub fn create(&mut self, name: Option<&str>) -> String {
        let number = self.next_space;
        self.next_space += 1;
        let id = format!("workspace-{number}");
        self.spaces.push(Workspace {
            id: id.clone(),
            name: name
                .filter(|n| !n.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Escritorio {number}")),
        });
        id
    }

    pub fn remove(&mut self, id: &str) -> bool {
        if self.spaces.len() == 1 {
            return false;
        }
        let Some(index) = self.spaces.iter().position(|s| s.id == id) else {
            return false;
        };
        let fallback = self.spaces[if index == 0 { 1 } else { index - 1 }]
            .id
            .clone();
        self.spaces.remove(index);
        for member in self.members.values_mut() {
            if member == id {
                *member = fallback.clone();
            }
        }
        if self.active == id {
            self.active = fallback;
        }
        true
    }

    pub fn assign_new_window(&mut self) -> u64 {
        let id = self.next_window;
        self.next_window += 1;
        self.members.insert(id, self.active.clone());
        id
    }

    pub fn close_window(&mut self, id: u64) {
        self.members.remove(&id);
    }
    pub fn window_space(&self, id: u64) -> Option<&str> {
        self.members.get(&id).map(String::as_str)
    }
    pub fn move_window(&mut self, window: u64, space: &str) -> bool {
        if !self.spaces.iter().any(|s| s.id == space) {
            return false;
        }
        let Some(member) = self.members.get_mut(&window) else {
            return false;
        };
        *member = space.to_owned();
        true
    }
    pub fn switch(&mut self, space: &str) -> bool {
        if !self.spaces.iter().any(|s| s.id == space) {
            return false;
        }
        self.active = space.to_owned();
        true
    }
    pub fn adjacent(&self, direction: i32) -> String {
        let at = self
            .spaces
            .iter()
            .position(|s| s.id == self.active)
            .unwrap_or(0);
        let next = (at as i32 + direction).rem_euclid(self.spaces.len() as i32) as usize;
        self.spaces[next].id.clone()
    }
}

impl super::CairnState {
    /// Pulsa en la Terminal, si es la ventana de delante, las teclas de una acción
    /// del menú del clic derecho.
    fn terminal_action(&mut self, action: &str) -> bool {
        // Códigos de evdev; copiar y pegar tienen tecla propia, igual en todos los teclados.
        let keys: &[u32] = match action {
            "copy" => &[133],
            "paste" => &[135],
            "search" => &[29, 42, 33],
            "new" => &[29, 42, 49],
            _ => return false,
        };
        let Some(window) = self.space.elements().next_back().cloned() else {
            return false;
        };
        let is_terminal = window.toplevel().is_some_and(|top| {
            smithay::wayland::compositor::with_states(top.wl_surface(), |states| {
                states
                    .data_map
                    .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                    .is_some_and(|data| data.lock().unwrap().app_id.as_deref() == Some("org.cairnos.Terminal"))
            })
        });
        let Some(keyboard) = self.seat.get_keyboard().filter(|_| is_terminal) else {
            return false;
        };
        self.focus_window(&window, smithay::utils::SERIAL_COUNTER.next_serial());
        use smithay::backend::input::KeyState;
        let press = keys.iter().map(|k| (*k, KeyState::Pressed));
        let release = keys.iter().rev().map(|k| (*k, KeyState::Released));
        for (key, state) in press.chain(release) {
            let time = std::time::Duration::from(self.clock.now()).as_millis() as u32;
            keyboard.input::<(), _>(
                self,
                (key + 8).into(),
                state,
                smithay::utils::SERIAL_COUNTER.next_serial(),
                time,
                |_, _, _| smithay::input::keyboard::FilterResult::Forward,
            );
        }
        true
    }

    /// Canal privado del shell: `list`, `pointer`, `terminal<TAB>acción` o
    /// `move<TAB>workspace<TAB>clave`.
    pub fn workspace_control(&mut self, command: &str) -> String {
        if command.trim() == "prepare-exit" { return if self.restore_tick(true) { "ok\n" } else { "error guardando sesión\n" }.into(); }
        if command.trim() == "lock" { self.lock_session(); return "ok\n".into(); }
        if self.lock.active { return "error sesión bloqueada\n".into(); }
        if command.trim() == "tab" { return if self.request_tab() { "ok\n" } else { "error sin ventana\n" }.into(); }
        if command.trim() == "pointer" {
            return format!("{}\t{}\n", self.pointer_location.x, self.pointer_location.y);
        }
        if let Some(action) = command.trim().strip_prefix("terminal\t") {
            return if self.terminal_action(action) { "ok\n" } else { "error\n" }.into();
        }
        if command.trim() == "list" {
            let mut out = String::new();
            for (key, window, location) in &self.workspace_windows {
                let Some(space) = self.workspaces.window_space(*key) else {
                    continue;
                };
                let Some(top) = window.toplevel() else {
                    continue;
                };
                // Fuera de `with_states`: `geometry()` bloquea el mismo estado
                // de la superficie y anidarlo deja colgado el compositor.
                let geometry = window.geometry();
                let (app_id, title) =
                    smithay::wayland::compositor::with_states(top.wl_surface(), |states| {
                        states
                            .data_map
                            .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                            .map(|data| {
                                let data = data.lock().unwrap();
                                (data.app_id.clone(), data.title.clone())
                            })
                            .unwrap_or_default()
                    });
                let clean = |v: Option<String>| v.unwrap_or_default().replace(['\t', '\n', '\r'], " ");
                let line = format!(
                    "{space}\t{key}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    clean(app_id),
                    clean(title),
                    location.x,
                    location.y,
                    geometry.size.w,
                    geometry.size.h,
                );
                if out.len() + line.len() <= MAX_CONTROL_REQUEST {
                    out.push_str(&line);
                }
            }
            return out;
        }
        let mut fields = command.trim_end().split('\t');
        if fields.next() != Some("move") {
            return "error\n".into();
        }
        let (Some(space), Some(key), None) = (
            fields.next(),
            fields.next().and_then(|k| k.parse::<u64>().ok()),
            fields.next(),
        ) else {
            return "error\n".into();
        };
        let Some(window) = self
            .workspace_windows
            .iter()
            .find(|(id, _, _)| *id == key)
            .map(|(_, window, _)| window.clone())
        else {
            return "error\n".into();
        };
        let app_id = window
            .toplevel()
            .and_then(|top| {
                smithay::wayland::compositor::with_states(top.wl_surface(), |states| {
                    states
                        .data_map
                        .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                        .and_then(|data| data.lock().unwrap().app_id.clone())
                })
            })
            .unwrap_or_default();
        if !self.workspaces.move_window(key, space) {
            return "error\n".into();
        }
        eprintln!(
            "{{\"workspace\":\"move-window\",\"app_id\":{app_id:?},\"key\":{key},\"to\":{space:?}}}"
        );
        if let Some(location) = self.space.element_location(&window)
            && let Some((_, _, saved)) = self
                .workspace_windows
                .iter_mut()
                .find(|(id, _, _)| *id == key)
        {
            *saved = location;
        }
        self.space.unmap_elem(&window);
        let next = self.space.elements().next_back().cloned();
        if let Some(next) = next {
            self.focus_window(&next, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.sync_toplevels();
        "ok\n".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_pump_never_blocks_and_closes_on_eof_or_garbage() {
        struct Feed(Vec<std::io::Result<Vec<u8>>>);
        impl std::io::Read for Feed {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    return Err(std::io::ErrorKind::WouldBlock.into());
                }
                let bytes = self.0.remove(0)?;
                buf[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
        }
        // Cliente que conecta y no envía nada: esperar, sin bloquear.
        let mut request = ControlLine::default();
        assert_eq!(pump_control(&mut Feed(vec![]), &mut request), ControlPump::Pending);
        // Cierra sin datos: la conexión se retira (sin bucle en EOF).
        assert_eq!(pump_control(&mut Feed(vec![Ok(vec![])]), &mut request), ControlPump::Closed);
        // Línea por partes.
        let mut request = ControlLine::default();
        assert_eq!(pump_control(&mut Feed(vec![Ok(b"li".to_vec())]), &mut request), ControlPump::Pending);
        assert_eq!(
            pump_control(&mut Feed(vec![Ok(b"st\n".to_vec())]), &mut request),
            ControlPump::Line("list".into())
        );
        // Petición sin salto de línea pero cerrada: se acepta.
        let mut request = ControlLine::default();
        assert_eq!(
            pump_control(&mut Feed(vec![Ok(b"list".to_vec()), Ok(vec![])]), &mut request),
            ControlPump::Line("list".into())
        );
        // Basura enorme o binaria: se cierra.
        let mut request = ControlLine::default();
        let flood = (0..20).map(|_| Ok(vec![b'x'; 512])).collect();
        assert_eq!(pump_control(&mut Feed(flood), &mut request), ControlPump::Closed);
        let mut request = ControlLine::default();
        assert_eq!(pump_control(&mut Feed(vec![Ok(vec![0xff, b'\n'])]), &mut request), ControlPump::Closed);
        // Error de lectura: se cierra.
        let mut request = ControlLine::default();
        assert_eq!(
            pump_control(&mut Feed(vec![Err(std::io::ErrorKind::ConnectionReset.into())]), &mut request),
            ControlPump::Closed
        );
    }

    #[test]
    fn control_line_waits_for_newline_and_rejects_oversized_input() {
        let mut line = ControlLine::default();
        assert_eq!(line.push(b"move\tworkspace-2").unwrap(), None);
        assert_eq!(
            line.push(b"\tterminal\tShell\n").unwrap(),
            Some("move\tworkspace-2\tterminal\tShell")
        );
        let mut oversized = ControlLine::default();
        assert_eq!(
            oversized.push(&vec![b'x'; MAX_CONTROL_REQUEST + 1]),
            Err(ControlLineError::TooLarge)
        );
    }

    #[test]
    fn new_windows_are_assigned_to_the_active_space() {
        let mut model = WorkspaceModel::default();
        let one = model.assign_new_window();
        let two = model.create(None);
        let two_window = model.assign_new_window();
        assert_eq!(model.window_space(one), Some("workspace-1"));
        assert_eq!(model.window_space(two_window), Some("workspace-1"));
        assert!(model.switch(&two));
        let three = model.assign_new_window();
        assert_eq!(model.window_space(three), Some(two.as_str()));
    }

    #[test]
    fn switching_spaces_changes_the_active_space_and_adjacent_target() {
        let mut model = WorkspaceModel::default();
        let two = model.create(None);
        assert!(model.switch(&two));
        assert_eq!(model.adjacent(-1), "workspace-1");
    }

    #[test]
    fn moving_a_window_changes_its_membership() {
        let mut model = WorkspaceModel::default();
        let one = model.assign_new_window();
        let two = model.create(None);
        assert!(model.move_window(one, &two));
        assert_eq!(model.window_space(one), Some(two.as_str()));
    }

    #[test]
    fn removing_a_space_reassigns_windows_and_protects_the_last_space() {
        let mut model = WorkspaceModel::default();
        let one = model.assign_new_window();
        let two = model.create(None);
        let two_window = model.assign_new_window();
        assert!(model.move_window(two_window, &two));
        assert!(model.switch(&two));
        assert!(model.remove(&two));
        assert_eq!(model.window_space(one), Some("workspace-1"));
        assert_eq!(model.window_space(two_window), Some("workspace-1"));
        assert!(!model.remove("workspace-1"));
        model.close_window(one);
        assert_eq!(model.window_space(one), None);
    }

    #[test]
    fn a_first_move_can_create_its_adjacent_destination() {
        let mut model = WorkspaceModel::default();
        let window = model.assign_new_window();
        assert_eq!(model.adjacent(1), model.active);
        let destination = model.create(None);
        assert!(model.move_window(window, &destination));
        assert_eq!(model.window_space(window), Some(destination.as_str()));
    }
}
