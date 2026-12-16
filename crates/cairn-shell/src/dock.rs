//! Modelo del Dock (flotante, barra completa y lateral) con magnificación por resorte.
//!
//! Geometría y movimiento de `DockItem` en `App.jsx`: mosaicos de `base` px con
//! 8 px de separación y de relleno, magnificación lineal hasta `base * 1.65` a
//! menos de 120 px del puntero, resorte `0.1 / 170 / 14`, rebote al abrir una
//! aplicación (`y: [0, -18, 0, -9, 0]` en 0,75 s) y escala 0,92 al pulsar.
//!
//! Organización como en macOS: apps fijadas, separador, apps abiertas que no
//! están fijadas, separador y el botón Aplicaciones. Mantener pulsado y
//! arrastrar reordena; soltar por encima del dock quita la app.

use crate::i18n::tr;
use cairn_theme::motion::{MotionSpec, SpringIntegrator};

use crate::window::Rect;

/// Tres variantes del dock definidas en `App.jsx` (`DOCKS`) y `visual-contract.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockMode {
    Floating,
    FullBar,
    Lateral,
}

/// Separación entre iconos y relleno del contenedor (`gap-2`, `px-2`, `pb-2`).
pub const DOCK_GAP: f32 = 8.0;
pub const DOCK_PADDING: f32 = 8.0;
/// Grosor de la línea que separa las secciones.
pub const SEPARATOR_W: f32 = 1.0;
/// Distancia al borde de la pantalla (`bottom-3`).
pub const DOCK_MARGIN: f32 = 12.0;
/// Factor y alcance de la magnificación (`useTransform(dist, [-120, 0, 120], …)`).
pub const MAGNIFY_FACTOR: f32 = 1.65;
pub const MAGNIFY_REACH: f32 = 120.0;
/// Rebote al abrir: fotogramas clave en px y duración.
const BOUNCE_KEYS: [f32; 5] = [0.0, -18.0, 0.0, -9.0, 0.0];
const BOUNCE_SECS: f32 = 0.75;
/// Escala del icono pulsado (`whileTap={{ scale: 0.92 }}`).
pub const PRESS_SCALE: f32 = 0.92;
/// Distancia por encima del dock a partir de la cual soltar quita la app.
pub const REMOVE_DISTANCE: f32 = 48.0;
/// Movimiento mínimo con el botón pulsado para empezar a arrastrar.
pub const DRAG_THRESHOLD: f32 = 6.0;
/// Id del botón que abre el lanzador de aplicaciones.
pub const LAUNCHER_ID: &str = "lanzador";
/// Iconos de la barra completa (`desktop-*-barra.png`).
pub const BAR_ICON_PX: f32 = 36.0;
/// Alto de la barra completa.
pub const BAR_H: f32 = BAR_ICON_PX + DOCK_PADDING * 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    App,
    Launcher,
}

#[derive(Debug, Clone)]
pub struct DockItem {
    pub id: String,
    pub label: String,
    pub kind: ItemKind,
    pub pinned: bool,
    pub running: bool,
    pub minimized: bool,
    pub size: SpringIntegrator,
    /// Segundos transcurridos del rebote de apertura, si está en curso.
    pub bounce: Option<f32>,
    pub pressed: bool,
}

impl DockItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>, base_size: f32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: ItemKind::App,
            pinned: true,
            running: false,
            minimized: false,
            size: SpringIntegrator::new(base_size, MotionSpec::DOCK_MAGNIFY),
            bounce: None,
            pressed: false,
        }
    }

    /// Desplazamiento del rebote hacia fuera del dock (negativo = hacia arriba).
    pub fn bounce_offset(&self) -> f32 {
        let Some(t) = self.bounce else {
            return 0.0;
        };
        let segments = (BOUNCE_KEYS.len() - 1) as f32;
        let progress = (t / BOUNCE_SECS).clamp(0.0, 1.0) * segments;
        let index = (progress.floor() as usize).min(BOUNCE_KEYS.len() - 2);
        let local = progress - index as f32;
        // `ease: "easeOut"` en cada tramo.
        let eased = 1.0 - (1.0 - local).powi(3);
        BOUNCE_KEYS[index] + (BOUNCE_KEYS[index + 1] - BOUNCE_KEYS[index]) * eased
    }
}

/// Elemento de la fila visible del dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Item(usize),
    /// Hueco donde caerá el icono arrastrado.
    Placeholder,
    Separator,
}

/// Arrastre de un icono con el botón pulsado.
#[derive(Debug, Clone, PartialEq)]
pub struct DockDrag {
    pub index: usize,
    /// Posición del puntero en coordenadas de la salida.
    pub pointer: (f32, f32),
    /// Posición de inserción entre los demás iconos de app.
    pub target: usize,
    /// El puntero está lo bastante lejos del dock como para quitar la app.
    pub remove: bool,
}

/// Resultado de soltar un icono arrastrado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropOutcome {
    /// Quedó fijado en una nueva posición.
    Moved,
    /// Se quitó del dock (sigue visible si la app está abierta).
    Removed(String),
    Cancelled,
}

/// Estado del dock con magnificación reactiva al puntero y respeto por `reduced-motion`.
#[derive(Debug, Clone)]
pub struct DockState {
    pub mode: DockMode,
    pub magnify: bool,
    pub base_icon_px: f32,
    pub max_icon_px: f32,
    pub items: Vec<DockItem>,
    /// Icono bajo el puntero: muestra su nombre (`.tip`).
    pub hover: Option<usize>,
    pub drag: Option<DockDrag>,
    /// Sin etiqueta: las vistas previas ocupan su sitio (dock lateral).
    pub hide_tip: bool,
}

impl DockState {
    pub fn new(mode: DockMode, items: Vec<(&str, &str)>) -> Self {
        Self::with_base(mode, items, 48.0)
    }

    pub fn with_base(mode: DockMode, items: Vec<(&str, &str)>, base_icon_px: f32) -> Self {
        let mut all: Vec<DockItem> = items
            .into_iter()
            .map(|(id, label)| DockItem::new(id, label, base_icon_px))
            .collect();
        let mut launcher = DockItem::new(LAUNCHER_ID, tr("Aplicaciones"), base_icon_px);
        launcher.kind = ItemKind::Launcher;
        all.push(launcher);
        Self {
            mode,
            magnify: mode != DockMode::FullBar,
            base_icon_px,
            max_icon_px: (base_icon_px * MAGNIFY_FACTOR).round(),
            items: all,
            hover: None,
            drag: None,
            hide_tip: false,
        }
    }

    /// Cambia el estilo en caliente (Ajustes → Panel y dock). La barra usa
    /// iconos más pequeños y, como una barra de tareas, no magnifica.
    pub fn set_mode(&mut self, mode: DockMode, floating_base: f32) {
        self.mode = mode;
        self.magnify = mode != DockMode::FullBar;
        self.base_icon_px = if mode == DockMode::FullBar { BAR_ICON_PX } else { floating_base };
        self.max_icon_px = (self.base_icon_px * MAGNIFY_FACTOR).round();
        for item in &mut self.items {
            item.size = SpringIntegrator::new(self.base_icon_px, MotionSpec::DOCK_MAGNIFY);
        }
        self.hover = None;
        self.drag = None;
        self.hide_tip = false;
    }

    /// Tamaño base del prototipo según el ancho de la salida:
    /// `max(30, min(48, floor((w - 120) / (n * 1.15))))`.
    pub fn base_for_output(output_w: f32, count: usize) -> f32 {
        ((output_w - 120.0) / (count.max(1) as f32 * 1.15))
            .floor()
            .clamp(30.0, 48.0)
    }

    // ── Secciones ───────────────────────────────────────────────────────────

    pub fn pinned_ids(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|i| i.kind == ItemKind::App && i.pinned)
            .map(|i| i.id.clone())
            .collect()
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }

    /// Mantiene el orden: fijadas, abiertas sin fijar y el botón Aplicaciones.
    fn normalize_order(&mut self) {
        let rank = |i: &DockItem| match (i.kind, i.pinned) {
            (ItemKind::App, true) => 0,
            (ItemKind::App, false) => 1,
            (ItemKind::Launcher, _) => 2,
        };
        self.items.sort_by_key(rank);
        // Las apps sin fijar que ya no están abiertas desaparecen.
        self.items
            .retain(|i| i.kind != ItemKind::App || i.pinned || i.running);
    }

    /// Fija `id` al final de las fijadas (o la marca si ya estaba como abierta).
    pub fn pin(&mut self, id: &str, label: &str) {
        match self.index_of(id) {
            Some(index) => {
                let mut item = self.items.remove(index);
                item.pinned = true;
                let at = self.items.iter().filter(|i| i.kind == ItemKind::App && i.pinned).count();
                self.items.insert(at, item);
            }
            None => {
                let at = self.items.iter().filter(|i| i.kind == ItemKind::App && i.pinned).count();
                self.items.insert(at, DockItem::new(id, label, self.base_icon_px));
            }
        }
        self.normalize_order();
    }

    /// Sustituye las fijadas por `pinned` (`(id, nombre)`, en orden), p. ej. al
    /// cargar `dock.conf`. Las abiertas se conservan en su sección.
    pub fn set_pinned(&mut self, pinned: &[(String, String)]) {
        for item in &mut self.items {
            if item.kind == ItemKind::App {
                item.pinned = false;
            }
        }
        for (at, (id, label)) in pinned.iter().enumerate() {
            let item = match self.index_of(id) {
                Some(index) => self.items.remove(index),
                None => DockItem::new(id.clone(), label.clone(), self.base_icon_px),
            };
            let mut item = item;
            item.pinned = true;
            self.items.insert(at.min(self.items.len()), item);
        }
        self.hover = None;
        self.normalize_order();
    }

    /// Quita `id` del dock; si está abierta queda en la sección de abiertas.
    pub fn unpin(&mut self, id: &str) {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id && i.kind == ItemKind::App) {
            item.pinned = false;
        }
        self.hover = None;
        self.normalize_order();
    }

    /// Refleja las apps con ventanas: `(id, nombre, todas minimizadas)`.
    /// Devuelve los ids cuyo estado cambió.
    pub fn sync_running(&mut self, running: &[(String, String, bool)]) -> Vec<String> {
        let mut changed = Vec::new();
        for item in &mut self.items {
            if item.kind != ItemKind::App {
                continue;
            }
            let state = running.iter().find(|(id, _, _)| *id == item.id);
            let (now_running, now_min) = (state.is_some(), state.is_some_and(|s| s.2));
            if item.running != now_running || item.minimized != now_min {
                changed.push(item.id.clone());
            }
            item.running = now_running;
            item.minimized = now_min;
        }
        for (id, label, minimized) in running {
            if self.index_of(id).is_none() {
                let mut item = DockItem::new(id.clone(), label.clone(), self.base_icon_px);
                item.pinned = false;
                item.running = true;
                item.minimized = *minimized;
                let at = self.items.len() - 1;
                self.items.insert(at, item);
                changed.push(id.clone());
            }
        }
        if self.drag.is_none() {
            let before = self.items.len();
            self.normalize_order();
            if before != self.items.len() {
                self.hover = None;
            }
        }
        changed
    }

    // ── Geometría ───────────────────────────────────────────────────────────

    /// Fila visible: iconos, separadores entre secciones y, al arrastrar, el
    /// hueco de inserción (el icono arrastrado no ocupa sitio).
    pub fn row(&self) -> Vec<Slot> {
        let dragged = self.drag.as_ref().map(|d| d.index);
        let placeholder = self.drag.as_ref().filter(|d| !d.remove).map(|d| d.target);
        let mut slots = Vec::new();
        let mut previous: Option<(ItemKind, bool)> = None;
        let mut apps_seen = 0;
        for (index, item) in self.items.iter().enumerate() {
            if item.kind == ItemKind::App && Some(index) != dragged {
                if placeholder == Some(apps_seen) {
                    slots.push(Slot::Placeholder);
                    previous = Some((ItemKind::App, true));
                }
                apps_seen += 1;
            } else if item.kind == ItemKind::Launcher && placeholder == Some(apps_seen) {
                slots.push(Slot::Placeholder);
                previous = Some((ItemKind::App, true));
            }
            if Some(index) == dragged {
                continue;
            }
            let section = (item.kind, item.pinned);
            if let Some(prev) = previous
                && prev != section
            {
                slots.push(Slot::Separator);
            }
            previous = Some(section);
            slots.push(Slot::Item(index));
        }
        slots
    }

    fn slot_size(&self, slot: Slot, animated: bool) -> f32 {
        match slot {
            Slot::Item(i) if animated => self.items[i].size.value,
            Slot::Item(_) | Slot::Placeholder => self.base_icon_px,
            Slot::Separator => SEPARATOR_W,
        }
    }

    /// Inicio de cada elemento de la fila a lo largo del dock, medido desde el
    /// borde interior del relleno. `animated` usa los tamaños magnificados.
    pub fn layout(&self, animated: bool) -> Vec<(Slot, f32, f32)> {
        let mut start = 0.0;
        self.row()
            .into_iter()
            .map(|slot| {
                let size = self.slot_size(slot, animated);
                let entry = (slot, start, size);
                start += size + DOCK_GAP;
                entry
            })
            .collect()
    }

    /// Actualiza los tamaños objetivo según la posición del puntero en el eje principal del dock.
    pub fn set_pointer_axis(&mut self, pointer_pos: Option<f32>, reduced_motion: bool) {
        self.hover = pointer_pos
            .and_then(|pos| self.item_at(pos))
            .filter(|_| self.drag.is_none());
        let centers: Vec<(usize, f32)> = self
            .layout(false)
            .into_iter()
            .filter_map(|(slot, start, size)| match slot {
                Slot::Item(i) => Some((i, start + size * 0.5)),
                _ => None,
            })
            .collect();
        for (idx, item) in self.items.iter_mut().enumerate() {
            let center = centers.iter().find(|(i, _)| *i == idx).map(|c| c.1);
            let target = match (pointer_pos, center) {
                (Some(pos), Some(center)) if self.magnify && !reduced_motion => {
                    let influence = (1.0 - (pos - center).abs() / MAGNIFY_REACH).clamp(0.0, 1.0);
                    self.base_icon_px + (self.max_icon_px - self.base_icon_px) * influence
                }
                _ => self.base_icon_px,
            };
            item.size.set_target(target, reduced_motion);
        }
    }

    /// Empieza el rebote de apertura del icono `id`.
    pub fn bounce(&mut self, id: &str, reduced_motion: bool) {
        if reduced_motion {
            return;
        }
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.bounce = Some(0.0);
        }
    }

    /// Marca el icono pulsado (o ninguno al soltar). Devuelve si cambió.
    pub fn set_pressed(&mut self, index: Option<usize>) -> bool {
        let mut changed = false;
        for (i, item) in self.items.iter_mut().enumerate() {
            let pressed = Some(i) == index;
            changed |= item.pressed != pressed;
            item.pressed = pressed;
        }
        changed
    }

    pub fn tick(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        let mut active = false;
        for item in &mut self.items {
            if item.size.step(dt_secs, reduced_motion) {
                active = true;
            }
            if let Some(t) = item.bounce {
                let t = t + dt_secs;
                item.bounce = (t < BOUNCE_SECS && !reduced_motion).then_some(t);
                active = true;
            }
        }
        active
    }

    /// Índice del icono bajo `axis` (posición a lo largo del dock medida desde
    /// el borde interior del relleno, como en `set_pointer_axis`).
    pub fn item_at(&self, axis: f32) -> Option<usize> {
        self.layout(false).into_iter().find_map(|(slot, start, size)| match slot {
            // La mitad del hueco a cada lado también cuenta para el icono.
            Slot::Item(i) if axis >= start - DOCK_GAP * 0.5 && axis < start + size + DOCK_GAP * 0.5 => {
                Some(i)
            }
            _ => None,
        })
    }

    /// Calcula el rectángulo contenedor del dock sobre una salida de tamaño `(output_w, output_h)`.
    pub fn container_rect(&self, output_w: f32, output_h: f32) -> Rect {
        self.rect_for(output_w, output_h, true)
    }

    /// Contenedor con los iconos magnificados (`animated`) o en reposo.
    fn rect_for(&self, output_w: f32, output_h: f32, animated: bool) -> Rect {
        let layout = self.layout(animated);
        let primary = layout.last().map(|(_, start, size)| start + size).unwrap_or(0.0)
            + DOCK_PADDING * 2.0;
        let thickness = self.base_icon_px + DOCK_PADDING * 2.0;

        match self.mode {
            DockMode::Floating => Rect::new(
                (output_w - primary) * 0.5,
                output_h - thickness - DOCK_MARGIN,
                primary,
                thickness,
            ),
            // Iconos centrados; el fondo de la barra ocupa todo el ancho (`bar_rect`).
            DockMode::FullBar => Rect::new((output_w - primary) * 0.5, output_h - thickness, primary, thickness),
            DockMode::Lateral => Rect::new(
                DOCK_MARGIN,
                (output_h - primary) * 0.5,
                thickness,
                primary,
            ),
        }
    }

    /// Fondo de la barra completa, de borde a borde.
    pub fn bar_rect(output_w: f32, output_h: f32) -> Rect {
        Rect::new(0.0, output_h - BAR_H, output_w, BAR_H)
    }

    /// Posición del puntero a lo largo del dock, medida como en `item_at`.
    ///
    /// Se mide sobre el dock en reposo: la magnificación lo ensancha, y medir
    /// sobre el dock ya ensanchado haría que el icono se alejara del puntero
    /// (y la pulsación cayera en el vecino) según crece.
    pub fn axis(&self, output: (f32, f32), x: f32, y: f32) -> f32 {
        let r = self.rect_for(output.0, output.1, false);
        match self.mode {
            DockMode::Lateral => y - r.y - DOCK_PADDING,
            _ => x - r.x - DOCK_PADDING,
        }
    }

    /// Rectángulo en reposo (sin magnificar) del icono `index`, en la salida.
    /// Es el destino de la animación de minimizar.
    pub fn icon_rect(&self, output: (f32, f32), index: usize) -> Option<Rect> {
        let r = self.rect_for(output.0, output.1, false);
        let size = self.base_icon_px;
        let start = self.layout(false).into_iter().find_map(|(slot, start, _)| match slot {
            Slot::Item(i) if i == index => Some(start),
            _ => None,
        })?;
        Some(match self.mode {
            DockMode::Lateral => Rect::new(r.x + DOCK_PADDING, r.y + DOCK_PADDING + start, size, size),
            _ => Rect::new(r.x + DOCK_PADDING + start, r.y + DOCK_PADDING, size, size),
        })
    }

    /// Altura que ocupa el dock desde el borde inferior de la salida, con los
    /// iconos magnificados y la etiqueta: tamaño mínimo de su superficie.
    pub fn reach(&self) -> f32 {
        DOCK_MARGIN + DOCK_PADDING + self.max_icon_px + 12.0 + 30.0 - BOUNCE_KEYS[1]
    }

    /// Distancia del borde izquierdo a la que acaban los iconos magnificados
    /// del dock lateral, con la separación de la etiqueta.
    pub fn side_reach(&self) -> f32 {
        DOCK_MARGIN + DOCK_PADDING + self.max_icon_px + 14.0
    }

    // ── Arrastre ────────────────────────────────────────────────────────────

    /// Empieza a arrastrar el icono `index` (solo apps, no el botón Aplicaciones).
    pub fn begin_drag(&mut self, index: usize, pointer: (f32, f32)) -> bool {
        if self.items.get(index).is_none_or(|i| i.kind != ItemKind::App) {
            return false;
        }
        let target = self.items[..index].iter().filter(|i| i.kind == ItemKind::App).count();
        self.drag = Some(DockDrag { index, pointer, target, remove: false });
        self.hover = None;
        self.set_pressed(None);
        true
    }

    /// Mueve el arrastre: calcula el hueco de inserción y si está en zona de quitar.
    pub fn drag_to(&mut self, output: (f32, f32), pointer: (f32, f32)) {
        let Some(drag) = self.drag.clone() else { return };
        // Zona de quitar: por encima del dock (o a la derecha del lateral).
        let rect = self.container_rect(output.0, output.1);
        let remove = match self.mode {
            DockMode::Lateral => pointer.0 > rect.x + rect.w + REMOVE_DISTANCE,
            _ => pointer.1 < rect.y - REMOVE_DISTANCE,
        };
        // Hueco: delante del primer icono de app cuyo centro supera al puntero.
        let probe = DockState { drag: Some(DockDrag { remove: true, ..drag.clone() }), ..self.clone() };
        let axis = probe.axis(output, pointer.0, pointer.1);
        let mut target = 0;
        for (slot, start, size) in probe.layout(false) {
            if let Slot::Item(i) = slot
                && self.items[i].kind == ItemKind::App
                && axis > start + size * 0.5
            {
                target += 1;
            }
        }
        self.drag = Some(DockDrag { pointer, target, remove, ..drag });
    }

    /// Suelta el icono arrastrado.
    pub fn end_drag(&mut self) -> DropOutcome {
        let Some(drag) = self.drag.take() else {
            return DropOutcome::Cancelled;
        };
        let item = &self.items[drag.index];
        if drag.remove {
            if !item.pinned {
                return DropOutcome::Cancelled;
            }
            let id = item.id.clone();
            self.unpin(&id);
            return DropOutcome::Removed(id);
        }
        let mut item = self.items.remove(drag.index);
        item.pinned = true;
        // Posición entre los demás iconos de app (antes del botón Aplicaciones).
        let mut seen = 0;
        let mut at = self.items.len() - 1;
        for (i, other) in self.items.iter().enumerate() {
            if other.kind != ItemKind::App {
                continue;
            }
            if seen == drag.target {
                at = i;
                break;
            }
            seen += 1;
            at = i + 1;
        }
        self.items.insert(at, item);
        self.normalize_order();
        DropOutcome::Moved
    }
}

/// Apps fijadas guardadas en `~/.config/cairn/dock.conf` (`pinned=id,id,…`).
pub fn load_pinned(home: &std::path::Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(home.join(".config/cairn/dock.conf")).ok()?;
    text.lines().find_map(|line| {
        line.strip_prefix("pinned=").map(|ids| {
            ids.split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty() && *id != LAUNCHER_ID)
                .map(str::to_string)
                .collect()
        })
    })
}

pub fn save_pinned(home: &std::path::Path, ids: &[String]) -> std::io::Result<()> {
    let dir = home.join(".config/cairn");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("dock.conf");
    let tmp = dir.join("dock.conf.tmp");
    std::fs::write(&tmp, format!("pinned={}\n", ids.join(",")))?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cambiar_de_estilo_ajusta_tamano_y_geometria() {
        let mut dock = DockState::new(DockMode::Floating, vec![("archivos", "Archivos"), ("terminal", "Terminal")]);
        dock.set_mode(DockMode::FullBar, 48.0);
        assert_eq!(dock.base_icon_px, BAR_ICON_PX);
        assert!(!dock.magnify);
        let r = dock.container_rect(1366.0, 768.0);
        assert_eq!(r.h, BAR_H);
        assert!((r.x + r.w * 0.5 - 683.0).abs() < 0.5, "centrada: {r:?}");
        dock.set_mode(DockMode::Lateral, 48.0);
        let r = dock.container_rect(1366.0, 768.0);
        assert_eq!(r.x, DOCK_MARGIN);
        assert!(r.h > r.w);
        // Como el flotante: crece bajo el puntero, a lo largo del borde.
        assert!(dock.magnify);
        dock.set_pointer_axis(Some(24.0), false);
        for _ in 0..90 {
            dock.tick(1.0 / 60.0, false);
        }
        assert!((dock.items[0].size.value - dock.max_icon_px).abs() < 0.5);
        let grown = dock.container_rect(1366.0, 768.0);
        assert!(grown.h > r.h && grown.w == r.w);
        dock.set_mode(DockMode::FullBar, 48.0);
        dock.set_pointer_axis(Some(20.0), false);
        assert!(!dock.tick(1.0 / 60.0, false), "la barra no se anima al pasar");
        assert_eq!(dock.hover, Some(0));
        dock.set_mode(DockMode::Lateral, 48.0);
        let icon = dock.icon_rect((1366.0, 768.0), 0).unwrap();
        assert_eq!(dock.item_at(dock.axis((1366.0, 768.0), icon.x + 10.0, icon.y + 10.0)), Some(0));
    }

    fn dock() -> DockState {
        DockState::new(
            DockMode::Floating,
            vec![("files", "Archivos"), ("settings", "Ajustes"), ("terminal", "Terminal")],
        )
    }

    fn ids(dock: &DockState) -> Vec<&str> {
        dock.items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn dock_magnifies_under_pointer_and_disables_under_reduced_motion() {
        let mut dock = dock();
        dock.set_pointer_axis(Some(24.0), false);
        for _ in 0..90 {
            dock.tick(1.0 / 60.0, false);
        }
        // Justo debajo del puntero llega a `base * 1.65`.
        assert!((dock.items[0].size.value - 79.0).abs() < 0.5);
        assert!(dock.items[0].size.value > dock.items[2].size.value);
        assert_eq!(dock.hover, Some(0));

        // Con reduced-motion no se magnifica y vuelve de inmediato al tamaño base.
        dock.set_pointer_axis(Some(24.0), true);
        assert_eq!(dock.items[0].size.value, dock.base_icon_px);
    }

    #[test]
    fn icono_bajo_el_puntero_con_separador() {
        let dock = dock();
        let step = dock.base_icon_px + DOCK_GAP;
        assert_eq!(dock.item_at(1.0), Some(0));
        assert_eq!(dock.item_at(step + 1.0), Some(1));
        assert_eq!(dock.item_at(2.0 * step + 1.0), Some(2));
        // Separador de 1 px antes del botón Aplicaciones.
        assert_eq!(dock.row()[3], Slot::Separator);
        assert_eq!(dock.item_at(3.0 * step + SEPARATOR_W + DOCK_GAP + 1.0), Some(3));
        assert_eq!(dock.items[3].kind, ItemKind::Launcher);
        assert_eq!(dock.item_at(-20.0), None);
        assert_eq!(dock.item_at(10.0 * step), None);
    }

    #[test]
    fn tamano_base_segun_la_salida() {
        assert_eq!(DockState::base_for_output(1920.0, 9), 48.0);
        assert_eq!(DockState::base_for_output(1366.0, 9), 48.0);
        assert_eq!(DockState::base_for_output(800.0, 9), 48.0);
        assert_eq!(DockState::base_for_output(400.0, 9), 30.0);
    }

    #[test]
    fn rebote_al_abrir_sube_y_vuelve() {
        let mut dock = dock();
        dock.bounce("terminal", false);
        let mut lowest: f32 = 0.0;
        for _ in 0..60 {
            dock.tick(1.0 / 60.0, false);
            lowest = lowest.min(dock.items[2].bounce_offset());
        }
        assert!(lowest < -15.0, "{lowest}");
        assert!(dock.items[2].bounce.is_none());
        assert_eq!(dock.items[2].bounce_offset(), 0.0);
        dock.bounce("terminal", true);
        assert!(dock.items[2].bounce.is_none());
    }

    #[test]
    fn pulsacion_marca_un_solo_icono() {
        let mut dock = dock();
        assert!(dock.set_pressed(Some(1)));
        assert!(dock.items[1].pressed && !dock.items[0].pressed);
        assert!(!dock.set_pressed(Some(1)));
        assert!(dock.set_pressed(None));
        assert!(dock.items.iter().all(|i| !i.pressed));
    }

    #[test]
    fn apps_abiertas_sin_fijar_en_su_seccion() {
        let mut dock = dock();
        let changed = dock.sync_running(&[
            ("terminal".into(), "Terminal".into(), false),
            ("org.xfce.mousepad".into(), "Editor".into(), true),
        ]);
        assert_eq!(changed, ["terminal", "org.xfce.mousepad"]);
        assert_eq!(ids(&dock), ["files", "settings", "terminal", "org.xfce.mousepad", LAUNCHER_ID]);
        assert!(!dock.items[3].pinned && dock.items[3].minimized);
        assert_eq!(
            dock.row(),
            [Slot::Item(0), Slot::Item(1), Slot::Item(2), Slot::Separator, Slot::Item(3), Slot::Separator, Slot::Item(4)]
        );
        // Al cerrarse desaparece; las fijadas se quedan.
        dock.sync_running(&[]);
        assert_eq!(ids(&dock), ["files", "settings", "terminal", LAUNCHER_ID]);
        assert!(!dock.items[2].running);
    }

    #[test]
    fn fijar_y_quitar() {
        let mut dock = dock();
        dock.sync_running(&[("org.xfce.mousepad".into(), "Editor".into(), false)]);
        dock.pin("org.xfce.mousepad", "Editor");
        assert_eq!(dock.pinned_ids(), ["files", "settings", "terminal", "org.xfce.mousepad"]);
        // Quitar una abierta la deja en la sección de abiertas.
        dock.unpin("org.xfce.mousepad");
        assert_eq!(dock.pinned_ids(), ["files", "settings", "terminal"]);
        assert_eq!(dock.index_of("org.xfce.mousepad"), Some(3));
        // Quitar una cerrada la elimina.
        dock.unpin("settings");
        assert_eq!(ids(&dock), ["files", "terminal", "org.xfce.mousepad", LAUNCHER_ID]);
        // Fijar algo que no estaba lo añade al final de las fijadas.
        dock.pin("navegador", "Navegador");
        assert_eq!(dock.pinned_ids(), ["files", "terminal", "navegador"]);
    }

    #[test]
    fn arrastrar_reordena_y_soltar_fuera_quita() {
        let output = (1280.0, 800.0);
        let mut dock = dock();
        let rect = dock.container_rect(output.0, output.1);
        let y = rect.y + rect.h * 0.5;
        let step = dock.base_icon_px + DOCK_GAP;
        let base = dock.base_icon_px;
        let x_of = |i: f32| rect.x + DOCK_PADDING + i * step + base * 0.5;
        // Terminal (2) a la primera posición.
        assert!(dock.begin_drag(2, (x_of(2.0), y)));
        dock.drag_to(output, (x_of(0.0) - 10.0, y));
        assert_eq!(dock.drag.as_ref().unwrap().target, 0);
        assert_eq!(dock.row()[0], Slot::Placeholder);
        assert_eq!(dock.end_drag(), DropOutcome::Moved);
        assert_eq!(ids(&dock), ["terminal", "files", "settings", LAUNCHER_ID]);

        // Arrastrar Ajustes por encima del dock lo quita.
        assert!(dock.begin_drag(2, (x_of(2.0), y)));
        dock.drag_to(output, (x_of(2.0), rect.y - REMOVE_DISTANCE - 5.0));
        assert!(dock.drag.as_ref().unwrap().remove);
        assert!(!dock.row().contains(&Slot::Placeholder));
        assert_eq!(dock.end_drag(), DropOutcome::Removed("settings".into()));
        assert_eq!(ids(&dock), ["terminal", "files", LAUNCHER_ID]);

        // El botón Aplicaciones no se arrastra.
        assert!(!dock.begin_drag(2, (0.0, 0.0)));
    }

    #[test]
    fn soltar_una_abierta_dentro_la_fija() {
        let output = (1280.0, 800.0);
        let mut dock = dock();
        dock.sync_running(&[("org.xfce.mousepad".into(), "Editor".into(), false)]);
        let rect = dock.container_rect(output.0, output.1);
        assert!(dock.begin_drag(3, (0.0, 0.0)));
        dock.drag_to(output, (rect.x + DOCK_PADDING + 2.0, rect.y + 10.0));
        assert_eq!(dock.end_drag(), DropOutcome::Moved);
        assert_eq!(dock.pinned_ids(), ["org.xfce.mousepad", "files", "settings", "terminal"]);
    }

    #[test]
    fn guarda_y_lee_las_fijadas() {
        let home = std::env::temp_dir().join(format!("cairn-dock-{}", std::process::id()));
        save_pinned(&home, &["terminal".into(), "org.xfce.mousepad".into()]).unwrap();
        assert_eq!(load_pinned(&home).unwrap(), ["terminal", "org.xfce.mousepad"]);
        std::fs::remove_dir_all(&home).unwrap();
        assert!(load_pinned(&home).is_none());
    }
}

#[cfg(test)]
mod geometry_tests {
    use super::*;

    /// La magnificación ensancha el dock, pero el icono bajo el puntero sigue
    /// siendo el mismo en cualquier punto de su ranura.
    #[test]
    fn icono_bajo_el_puntero_estable_con_magnificacion() {
        let output = (1280.0, 800.0);
        let mut shell = crate::scene::DesktopShell::new(output.0, output.1, false);
        shell.dock.sync_running(&[("prueba".into(), "Prueba".into(), false)]);
        let dock = &mut shell.dock;
        for index in 0..dock.items.len() {
            let r = dock.icon_rect(output, index).unwrap();
            for dx in [-16.0, 0.0, 16.0] {
                let x = r.x + r.w * 0.5 + dx;
                dock.set_pointer_axis(Some(dock.axis(output, x, 756.0)), false);
                for _ in 0..120 {
                    dock.tick(1.0 / 60.0, false);
                }
                assert_eq!(dock.item_at(dock.axis(output, x, 756.0)), Some(index), "icono {index}, dx {dx}");
                assert_eq!(dock.hover, Some(index));
            }
        }
    }

    /// Centros de los iconos a 1280x800 (salida del banco de pruebas): el banco
    /// pulsa estas coordenadas, así que un cambio de geometría debe verse aquí.
    #[test]
    fn centros_a_1280x800() {
        let shell = crate::scene::DesktopShell::new(1280.0, 800.0, true);
        let dock = &shell.dock;
        let rect = dock.container_rect(1280.0, 800.0);
        let centers: Vec<(String, f32)> = dock
            .layout(false)
            .into_iter()
            .filter_map(|(slot, start, size)| match slot {
                Slot::Item(i) => Some((dock.items[i].id.clone(), rect.x + DOCK_PADDING + start + size * 0.5)),
                _ => None,
            })
            .collect();
        assert_eq!(rect.y + rect.h * 0.5, 756.0);
        let terminal = dock.index_of("terminal").unwrap();
        let icon = dock.icon_rect((1280.0, 800.0), terminal).unwrap();
        assert_eq!(icon.x + icon.w * 0.5, 635.5);
        assert_eq!(icon.y + icon.h * 0.5, 756.0);

        // Una app abierta sin fijar (separador + icono) desplaza 32,5 px las
        // fijadas a la izquierda y el botón Aplicaciones a la derecha.
        let mut shell = crate::scene::DesktopShell::new(1280.0, 800.0, true);
        shell.dock.sync_running(&[("prueba".into(), "Prueba".into(), false)]);
        let dock = &shell.dock;
        let center = |id: &str| {
            let r = dock.icon_rect((1280.0, 800.0), dock.index_of(id).unwrap()).unwrap();
            r.x + r.w * 0.5
        };
        assert_eq!(center("archivos"), 355.5 - 32.5);
        assert_eq!(center("terminal"), 635.5 - 32.5);
        assert_eq!(center(LAUNCHER_ID), 924.5 + 32.5);
        let at = |id: &str| centers.iter().find(|(i, _)| i == id).unwrap().1;
        assert_eq!(at("archivos"), 355.5);
        assert_eq!(at("navegador"), 411.5);
        assert_eq!(at("fotos"), 523.5);
        assert_eq!(at("terminal"), 635.5);
        assert_eq!(at(LAUNCHER_ID), 924.5);
    }
}
