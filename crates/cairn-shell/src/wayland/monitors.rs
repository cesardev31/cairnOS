//! Varias pantallas. La barra, el dock y las islas viven en la principal; lo que se abre un
//! momento (vista de ventanas, caja de apps, Alt + Tab, recorte, menús) sale en la del puntero.
//!
//! Una capa no puede cambiar de pantalla. Para enseñar un panel en otra se crea ahí una capa
//! igual, que ocupa el sitio de la de siempre en `App::surfaces`; la de siempre espera vacía y
//! vuelve cuando hace falta en la principal, con su orden respecto al dock y las islas intacto.
use super::*;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry;
use wayland_client::Proxy;

pub(super) struct Monitor {
    /// Número del objeto global, que no cambia mientras siga conectada.
    id: u32,
    output: WlOutput,
    /// Parte del escritorio que muestra; la principal empieza en (0, 0).
    area: Rect,
}

/// Una capa que está en otra pantalla y la suya de siempre.
struct Lent {
    kind: Kind,
    monitor: u32,
    home: Surface,
}

pub(super) struct Monitors {
    list: Vec<Monitor>,
    lent: Vec<Lent>,
    layer_shell: ZwlrLayerShellV1,
    effects: Option<ExtBackgroundEffectManagerV1>,
    fader: Option<WpAlphaModifierV1>,
}

impl Monitors {
    pub fn new(
        layer_shell: ZwlrLayerShellV1,
        effects: Option<ExtBackgroundEffectManagerV1>,
        fader: Option<WpAlphaModifierV1>,
    ) -> Self {
        Self { list: Vec::new(), lent: Vec::new(), layer_shell, effects, fader }
    }

    pub fn connect(&mut self, registry: &WlRegistry, id: u32, version: u32, qh: &QueueHandle<App>) {
        let output = registry.bind(id, version.min(4), qh, id);
        self.list.push(Monitor { id, output, area: Rect::new(0.0, 0.0, 0.0, 0.0) });
    }

    /// La pantalla que enseña ese punto del escritorio; `None` si es la principal.
    fn at(&self, x: f32, y: f32) -> Option<u32> {
        self.list.iter().find(|m| m.away() && m.area.contains(x, y)).map(|m| m.id)
    }

    fn area(&self, id: u32) -> Option<Rect> {
        self.list.iter().find(|m| m.id == id).map(|m| m.area)
    }

    /// La ventana está en una pantalla que no es la principal.
    pub fn away(&self, output: &WlOutput) -> bool {
        self.list.iter().any(|m| m.output == *output && m.away())
    }

    /// Búfer de una de las capas que esperan.
    pub fn waiting_buffer(&mut self, buffer: &WlBuffer) -> Option<&mut Buffer> {
        self.lent.iter_mut().flat_map(|l| &mut l.home.buffers).find(|b| b.buffer == *buffer)
    }

    /// La capa `layer` si es una de las que esperan en la principal.
    pub fn waiting(&mut self, layer: &ZwlrLayerSurfaceV1) -> Option<&mut Surface> {
        self.lent.iter_mut().map(|l| &mut l.home).find(|s| s._layer == *layer)
    }
}

impl Monitor {
    fn away(&self) -> bool {
        (self.area.x, self.area.y) != (0.0, 0.0)
    }
}

fn point(answer: &str) -> Option<(f32, f32)> {
    let (x, y) = answer.trim().split_once('\t')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

/// Punto del escritorio que contesta el compositor a `request`.
pub(super) fn ask(request: &str) -> Option<(f32, f32)> {
    compositor_request(request).and_then(|answer| point(&answer))
}

impl App {
    /// La pantalla en la que está el puntero, si no es la principal.
    pub(super) fn here(&self) -> Option<u32> {
        if self.monitors.list.len() < 2 {
            return None;
        }
        let (x, y) = ask("pointer")?;
        self.monitors.at(x, y)
    }

    /// Pantalla congelada para el recorte, si no es la principal.
    pub(super) fn snipped(&self) -> Option<u32> {
        if self.monitors.list.len() < 2 {
            return None;
        }
        let (x, y) = ask("snip")?;
        self.monitors.at(x, y)
    }

    /// En qué pantalla está ahora la capa, si no es la principal.
    pub(super) fn lent(&self, kind: Kind) -> Option<u32> {
        self.monitors.lent.iter().find(|l| l.kind == kind).map(|l| l.monitor)
    }

    /// Dónde empieza en el escritorio la pantalla de esa capa.
    pub(super) fn corner(&self, kind: Kind) -> (f32, f32) {
        self.lent(kind).and_then(|id| self.monitors.area(id)).map_or((0.0, 0.0), |a| (a.x, a.y))
    }

    /// Tamaño de una capa a pantalla completa, esté donde esté.
    pub(super) fn room(&self, kind: Kind) -> (f32, f32) {
        if self.lent(kind).is_none() {
            return self.output();
        }
        let s = &self.surfaces[kind as usize];
        (s.width as f32, s.height as f32)
    }

    /// `rect`, del escritorio, en la pantalla de la capa; `None` si está en otra.
    pub(super) fn on_screen_of(&self, kind: Kind, rect: Rect) -> Option<Rect> {
        let center = self.monitors.at(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        let (x, y) = self.corner(kind);
        (center == self.lent(kind)).then(|| Rect::new(rect.x - x, rect.y - y, rect.w, rect.h))
    }

    /// El menú, en la pantalla de ese punto del escritorio. Devuelve el punto en ella.
    pub(super) fn lend_at(&mut self, kind: Kind, (x, y): (f32, f32)) -> (f32, f32) {
        self.lend(kind, self.monitors.at(x, y));
        let (left, top) = self.corner(kind);
        (x - left, y - top)
    }

    /// Lleva la capa a la pantalla `monitor` o, sin ella, de vuelta a la principal.
    pub(super) fn lend(&mut self, kind: Kind, monitor: Option<u32>) {
        if self.lent(kind) == monitor {
            return;
        }
        self.empty(kind);
        if let Some(i) = self.monitors.lent.iter().position(|l| l.kind == kind) {
            let home = self.monitors.lent.remove(i).home;
            std::mem::replace(&mut self.surfaces[kind as usize], home).destroy();
        }
        if let Some(id) = monitor
            && let Some(away) = self.surface_on(kind, id)
        {
            let home = std::mem::replace(&mut self.surfaces[kind as usize], away);
            self.monitors.lent.push(Lent { kind, monitor: id, home });
        }
        let s = &mut self.surfaces[kind as usize];
        s.frame_pending = false;
        s.dirty = true;
        let (x, y) = self.corner(kind);
        eprintln!("{{\"shell\":\"screen\",\"layer\":\"{kind:?}\",\"x\":{x},\"y\":{y}}}");
    }

    /// Una capa como la de siempre, en otra pantalla.
    fn surface_on(&self, kind: Kind, id: u32) -> Option<Surface> {
        let monitor = self.monitors.list.iter().find(|m| m.id == id)?;
        let (qh, plan) = (&self.qh, &build_layer_plan(&self.shell.dock, self.dock_hides)[kind as usize]);
        let surface = self.compositor.create_surface(qh, ());
        let layer = self.monitors.layer_shell.get_layer_surface(&surface, Some(&monitor.output), plan.layer, plan.namespace.into(), qh, kind);
        layer.set_anchor(plan.anchor);
        layer.set_size(0, 0);
        layer.set_exclusive_zone(plan.exclusive_zone);
        surface.commit();
        // Tamaño provisional, para colocar lo que se abre sin esperar al compositor.
        let mut s = Surface::new(surface, layer, (monitor.area.w as u32, monitor.area.h as u32));
        if kind == Kind::Launcher {
            s.effect = self.monitors.effects.as_ref().map(|m| m.get_background_effect(&s.surface, qh, ()));
            s.alpha = self.monitors.fader.as_ref().map(|m| m.get_surface(&s.surface, qh, ()));
        }
        Some(s)
    }

    /// Deja la capa vacía, sin puntero ni teclado.
    fn empty(&mut self, kind: Kind) {
        if !self.surfaces[kind as usize].configured {
            return;
        }
        self.blank(kind);
        let s = &self.surfaces[kind as usize];
        s._layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        s.surface.commit();
    }

    /// La pantalla se fue (o dejó de ampliar el escritorio): lo que tenía vuelve a la principal.
    pub(super) fn come_home(&mut self, monitor: u32) {
        for kind in KINDS {
            if self.lent(kind) == Some(monitor) {
                // Su capa ya no existe para el compositor: no se le manda nada más.
                self.surfaces[kind as usize].configured = false;
                self.lend(kind, None);
            }
        }
    }

    /// El compositor retiró una capa: si estaba en otra pantalla, vuelve; si no, se acabó.
    pub(super) fn layer_closed(&mut self, layer: &ZwlrLayerSurfaceV1, kind: Kind) {
        let current = self.surfaces[kind as usize]._layer == *layer;
        match self.lent(kind) {
            Some(monitor) if current => self.come_home(monitor),
            // La de siempre, mientras espera o en uso.
            _ if current || self.monitors.waiting(layer).is_some() => self.closed = true,
            // Una que ya se había recogido.
            _ => {}
        }
    }

    /// La ventana que manda en la principal: la activa o, si la activa está en otra pantalla,
    /// la última que se usó aquí. Es la que decide si la barra y el dock se esconden.
    pub(super) fn front(&self) -> Option<&Toplevel> {
        let away = |t: &Toplevel| t.output.as_ref().is_some_and(|o| self.monitors.away(o));
        let active = self.toplevels.iter().find(|t| t.active && !t.minimized)?;
        if !away(active) {
            return Some(active);
        }
        self.recent
            .iter()
            .filter_map(|id| self.toplevels.iter().find(|t| t.id == *id))
            .find(|t| t.output.is_some() && !t.minimized && !away(t))
    }
}

impl Surface {
    pub(super) fn new(surface: WlSurface, layer: ZwlrLayerSurfaceV1, (width, height): (u32, u32)) -> Self {
        Self {
            surface,
            _layer: layer,
            width,
            height,
            configured: false,
            dirty: true,
            frame_pending: false,
            buffers: Vec::new(),
            shown: None,
            input: None,
            input_rects: Vec::new(),
            effect: None,
            glass: None,
            margin: 0,
            alpha: None,
            opacity: 1.0,
        }
    }

    fn destroy(self) {
        if let Some(effect) = self.effect {
            effect.destroy();
        }
        if let Some(alpha) = self.alpha {
            alpha.destroy();
        }
        self._layer.destroy();
        self.surface.destroy();
        for buffer in self.buffers {
            buffer.buffer.destroy();
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(app: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &GlobalListContents, _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == "wl_output" => app.monitors.connect(registry, name, version, qh),
            wl_registry::Event::GlobalRemove { name } => {
                app.come_home(name);
                if let Some(i) = app.monitors.list.iter().position(|m| m.id == name) {
                    let monitor = app.monitors.list.remove(i);
                    for top in &mut app.toplevels {
                        top.output.take_if(|o| *o == monitor.output);
                    }
                    if monitor.output.version() >= 3 {
                        monitor.output.release();
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for App {
    fn event(app: &mut Self, _: &WlOutput, event: wl_output::Event, id: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(monitor) = app.monitors.list.iter_mut().find(|m| m.id == *id) else { return };
        match event {
            wl_output::Event::Geometry { x, y, .. } => (monitor.area.x, monitor.area.y) = (x as f32, y as f32),
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. } if flags.contains(wl_output::Mode::Current) => {
                (monitor.area.w, monitor.area.h) = (width as f32, height as f32);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lee_el_punto_del_compositor() {
        assert_eq!(super::point("-1280\t42.5\n"), Some((-1280.0, 42.5)));
        assert_eq!(super::point("error\n"), None);
    }
}
