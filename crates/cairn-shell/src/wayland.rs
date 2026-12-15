//! Cliente Wayland de capa (`wlr-layer-shell`, solo Linux).
//!
//! Crea tres superficies desacopladas del compositor:
//! - `cairn-wallpaper`: capa `Background` a pantalla completa.
//! - `cairn-dock`: capa `Top`, franja inferior con zona exclusiva; su región de
//!   entrada se limita al contenedor para no bloquear las ventanas.
//! - `cairn-island`: capa `Top`, centrada arriba, con zona exclusiva superior.
//!
//! Dibuja en CPU (`paint`) sobre buffers `wl_shm` dobles y anima los resortes
//! del modelo solo mientras hay movimiento, guiado por callbacks de cuadro.

use std::os::fd::AsFd;
use std::time::Instant;

use memmap2::MmapMut;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_keyboard::{self, WlKeyboard},
    wl_pointer::{self, WlPointer},
    wl_region::WlRegion,
    wl_registry::WlRegistry,
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, ZwlrLayerSurfaceV1,
};

use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1 as Handle},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
};

use crate::desktop_render::{self, TextPainter};
use crate::dock::DockMode;
use crate::island::{ISLAND_OPEN_WIDTH, IslandAction};
use crate::paint::{Canvas, Rect};
use crate::scene::DesktopShell;

/// Franja del dock: contenedor, iconos magnificados, rebote y etiqueta.
const DOCK_SURFACE_H: u32 = 160;
const ISLAND_SURFACE_W: u32 = ISLAND_OPEN_WIDTH as u32 + 40;
const ISLAND_SURFACE_H: u32 = 236;
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// Descriptor de una superficie `wlr-layer-shell` derivada del estado del shell.
#[derive(Debug, Clone, Copy)]
pub struct LayerSurfacePlan {
    pub namespace: &'static str,
    pub layer: Layer,
    pub anchor: Anchor,
    pub exclusive_zone: i32,
}

pub fn build_layer_plan(dock_mode: DockMode) -> [LayerSurfacePlan; 4] {
    let (dock_anchor, dock_zone) = match dock_mode {
        DockMode::Floating => (Anchor::Bottom | Anchor::Left | Anchor::Right, 92),
        DockMode::FullBar => (Anchor::Bottom | Anchor::Left | Anchor::Right, 70),
        DockMode::Lateral => (Anchor::Left | Anchor::Top | Anchor::Bottom, 92),
    };
    [
        LayerSurfacePlan {
            namespace: "cairn-wallpaper",
            layer: Layer::Background,
            anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
            exclusive_zone: -1,
        },
        LayerSurfacePlan {
            namespace: "cairn-dock",
            layer: Layer::Top,
            anchor: dock_anchor,
            exclusive_zone: dock_zone,
        },
        LayerSurfacePlan {
            namespace: "cairn-island",
            layer: Layer::Top,
            anchor: Anchor::Top,
            exclusive_zone: 48,
        },
        LayerSurfacePlan {
            namespace: "cairn-context-menu",
            layer: Layer::Overlay,
            anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
            exclusive_zone: -1,
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Wallpaper = 0,
    Dock = 1,
    Island = 2,
    Menu = 3,
}

struct Buffer {
    buffer: WlBuffer,
    map: MmapMut,
    width: u32,
    height: u32,
    busy: bool,
}

struct Surface {
    surface: WlSurface,
    _layer: ZwlrLayerSurfaceV1,
    width: u32,
    height: u32,
    configured: bool,
    dirty: bool,
    frame_pending: bool,
    buffers: Vec<Buffer>,
    input: Option<Rect>,
    /// Objeto de efecto de fondo y última región de vidrio enviada.
    effect: Option<ExtBackgroundEffectSurfaceV1>,
    glass: Option<(Rect, f32)>,
}

enum MenuAction {
    Launch(String),
    Activate(Handle),
    Cancel,
}

struct ContextMenu {
    rect: Rect,
    items: Vec<(String, MenuAction)>,
    hover: Option<usize>,
}

impl ContextMenu {
    fn item_at(&self, x: f64, y: f64) -> Option<usize> {
        let r = self.rect;
        if x < (r.x + 6.0) as f64
            || x >= (r.x + r.w - 6.0) as f64
            || y < (r.y + 6.0) as f64
            || y >= (r.y + r.h - 6.0) as f64
        {
            return None;
        }
        let index = ((y - r.y as f64 - 6.0) / 34.0) as usize;
        (index < self.items.len()).then_some(index)
    }
}

#[derive(Default)]
struct Toplevel {
    handle: Option<Handle>,
    app_id: String,
    title: String,
    minimized: bool,
    active: bool,
}

struct App {
    compositor: WlCompositor,
    seat: Option<WlSeat>,
    toplevels: Vec<Toplevel>,
    shm: WlShm,
    surfaces: Vec<Surface>,
    shell: DesktopShell,
    menu: Option<ContextMenu>,
    text: Box<dyn TextPainter>,
    pointer_on: Option<Kind>,
    pointer: (f64, f64),
    /// Cursores con nombre del compositor (`cursor-shape-v1`), si los ofrece.
    cursor_shapes: Option<WpCursorShapeManagerV1>,
    cursor_device: Option<WpCursorShapeDeviceV1>,
    /// Serie del último `enter` y forma puesta desde entonces.
    enter_serial: u32,
    shape: Option<Shape>,
    last_tick: Instant,
    /// Último avance de los retardos y el temporizador de la isla.
    last_timers: Instant,
    /// Zonas pulsables de la isla abierta (coordenadas de su superficie).
    island_hits: Vec<desktop_render::IslandHit>,
    clock: (String, String),
    closed: bool,
    frames: u64,
}

/// Hora local mediante `localtime_r` de la libc del sistema.
fn local_clock() -> (String, String) {
    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
        gmtoff: i64,
        zone: *const u8,
    }
    unsafe extern "C" {
        fn time(t: *mut i64) -> i64;
        fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
    }
    unsafe {
        let now = time(std::ptr::null_mut());
        let mut tm: Tm = std::mem::zeroed();
        localtime_r(&now, &mut tm);
        desktop_render::clock_strings(
            tm.hour as u32,
            tm.min as u32,
            tm.wday as u32,
            tm.mday as u32,
            tm.mon as u32 + 1,
        )
    }
}

impl App {
    fn output(&self) -> (f32, f32) {
        let w = &self.surfaces[Kind::Wallpaper as usize];
        (w.width as f32, w.height as f32)
    }

    fn origin(&self, kind: Kind) -> (f32, f32) {
        let (ow, oh) = self.output();
        match kind {
            Kind::Wallpaper | Kind::Menu => (0.0, 0.0),
            Kind::Dock => (0.0, oh - DOCK_SURFACE_H as f32),
            Kind::Island => ((ow - ISLAND_SURFACE_W as f32) * 0.5, 0.0),
        }
    }

    /// Dibuja la superficie y devuelve su región de entrada y su vidrio
    /// (rectángulo y radio), ambos en coordenadas de la superficie.
    fn paint(&mut self, kind: Kind, canvas: &mut Canvas) -> (Option<Rect>, Option<(Rect, f32)>) {
        let (ow, oh) = self.output();
        let (ox, oy) = self.origin(kind);
        match kind {
            Kind::Wallpaper => {
                desktop_render::draw_wallpaper(canvas, &desktop_render::LAGO_ALPINO);
                (None, None)
            }
            Kind::Menu => {
                let Some(menu) = &self.menu else {
                    return (Some(Rect::new(0.0, 0.0, 0.0, 0.0)), None);
                };
                let r = menu.rect;
                canvas.fill_rounded(r, 12.0, self.shell.theme.surface.into());
                canvas.stroke_rounded(r, 12.0, 1.0, self.shell.theme.edge.into());
                for (i, (label, _)) in menu.items.iter().enumerate() {
                    let row = Rect::new(r.x + 6.0, r.y + 6.0 + i as f32 * 34.0, r.w - 12.0, 34.0);
                    if menu.hover == Some(i) {
                        canvas.fill_rounded(
                            row,
                            6.0,
                            crate::paint::Color::hex(0x7272dd).with_alpha(0.3),
                        );
                    }
                    self.text.draw(
                        canvas,
                        row.x + 10.0,
                        row.y + 23.0,
                        label,
                        desktop_render::TextStyle {
                            size_px: 14.0,
                            weight: 500.0,
                            display: false,
                            color: self.shell.theme.text.into(),
                        },
                    );
                }
                // El primer clic fuera descarta el menú sin pulsar otra superficie.
                (Some(Rect::new(0.0, 0.0, ow, oh)), None)
            }
            Kind::Dock => {
                let r = desktop_render::draw_dock(
                    canvas,
                    &self.shell.dock,
                    &self.shell.theme,
                    (ow, oh),
                    oy,
                    self.text.as_mut(),
                );
                // La región de entrada incluye el margen de los iconos magnificados.
                let grow = self.shell.dock.max_icon_px - self.shell.dock.base_icon_px;
                let radius = if self.shell.dock.mode == DockMode::FullBar {
                    0.0
                } else {
                    cairn_theme::surfaces::RADII.popover_px
                };
                (
                    Some(Rect::new(r.x, r.y - grow, r.w, r.h + grow)),
                    Some((r, radius)),
                )
            }
            Kind::Island => {
                let clock = (self.clock.0.clone(), self.clock.1.clone());
                let (rect, hits) = desktop_render::draw_island(
                    canvas,
                    &self.shell.island,
                    &self.shell.theme,
                    ow,
                    ox,
                    (&clock.0, &clock.1),
                    self.text.as_mut(),
                );
                self.island_hits = hits;
                (Some(rect), Some((rect, self.shell.island.radius.value)))
            }
        }
    }

    /// Dibuja y confirma las superficies pendientes que no esperan un cuadro.
    fn redraw(&mut self, qh: &QueueHandle<Self>) {
        if self.surfaces[Kind::Wallpaper as usize].width == 0 {
            return;
        }
        for kind in [Kind::Wallpaper, Kind::Dock, Kind::Island, Kind::Menu] {
            let index = kind as usize;
            let s = &self.surfaces[index];
            if !s.configured || !s.dirty || s.frame_pending || s.width == 0 || s.height == 0 {
                continue;
            }
            let (w, h) = (s.width, s.height);
            let mut canvas = Canvas::new(w as usize, h as usize);
            let (input, glass) = self.paint(kind, &mut canvas);
            let Some(slot) = self.acquire_buffer(index, w, h, qh) else {
                continue;
            };
            let s = &mut self.surfaces[index];
            if kind == Kind::Menu {
                s._layer.set_keyboard_interactivity(if self.menu.is_some() {
                    zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive
                } else {
                    zwlr_layer_surface_v1::KeyboardInteractivity::None
                });
            }
            canvas.write_argb8888(&mut s.buffers[slot].map);
            s.buffers[slot].busy = true;
            if let Some(rect) = input
                && s.input != Some(rect)
            {
                let region = self.compositor.create_region(qh, ());
                region.add(
                    rect.x as i32,
                    rect.y as i32,
                    rect.w.ceil() as i32,
                    rect.h.ceil() as i32,
                );
                s.surface.set_input_region(Some(&region));
                region.destroy();
                s.input = Some(rect);
            }
            if let (Some(effect), Some(glass)) = (&s.effect, glass)
                && s.glass != Some(glass)
            {
                let region = self.compositor.create_region(qh, ());
                for (x, y, w, h) in crate::paint::rounded_bands(glass.0, glass.1) {
                    region.add(x, y, w, h);
                }
                effect.set_blur_region(Some(&region));
                region.destroy();
                s.glass = Some(glass);
            }
            s.surface.attach(Some(&s.buffers[slot].buffer), 0, 0);
            s.surface.damage_buffer(0, 0, w as i32, h as i32);
            s.surface.frame(qh, kind);
            s.frame_pending = true;
            s.dirty = false;
            s.surface.commit();
        }
    }

    fn acquire_buffer(
        &mut self,
        index: usize,
        w: u32,
        h: u32,
        qh: &QueueHandle<Self>,
    ) -> Option<usize> {
        let s = &mut self.surfaces[index];
        s.buffers.retain(|b| {
            let keep = b.busy || (b.width == w && b.height == h);
            if !keep {
                b.buffer.destroy();
            }
            keep
        });
        if let Some(i) = s
            .buffers
            .iter()
            .position(|b| !b.busy && b.width == w && b.height == h)
        {
            return Some(i);
        }
        if s.buffers.len() >= 3 {
            return None;
        }
        let stride = w * 4;
        let size = (stride * h) as usize;
        let fd = rustix::fs::memfd_create("cairn-shell", rustix::fs::MemfdFlags::CLOEXEC).ok()?;
        rustix::fs::ftruncate(&fd, size as u64).ok()?;
        let file = std::fs::File::from(fd);
        let map = unsafe { MmapMut::map_mut(&file).ok()? };
        let pool = self.shm.create_pool(file.as_fd(), size as i32, qh, ());
        let slot = s.buffers.len();
        let buffer = pool.create_buffer(
            0,
            w as i32,
            h as i32,
            stride as i32,
            wl_shm::Format::Argb8888,
            qh,
            (index, slot),
        );
        pool.destroy();
        s.buffers.push(Buffer {
            buffer,
            map,
            width: w,
            height: h,
            busy: false,
        });
        Some(slot)
    }

    /// Pulsación en el dock: lanza la aplicación del icono.
    fn dock_click(&mut self) {
        let (ox, oy) = self.origin(Kind::Dock);
        let (x, y) = (self.pointer.0 as f32 + ox, self.pointer.1 as f32 + oy);
        let axis = self.shell.dock.axis(self.output(), x, y);
        let Some(index) = self.shell.dock.item_at(axis) else {
            return;
        };
        if self.shell.dock.set_pressed(Some(index)) {
            self.surfaces[Kind::Dock as usize].dirty = true;
        }
        let id = self.shell.dock.items[index].id.clone();
        self.activate_or_launch(&id, false);
    }

    fn activate_or_launch(&mut self, id: &str, new_instance: bool) {
        if !new_instance {
            let target = self
                .toplevels
                .iter()
                .filter(|t| crate::launch::dock_app_id(&t.app_id) == Some(id))
                .find(|t| t.minimized)
                .or_else(|| {
                    self.toplevels
                        .iter()
                        .find(|t| crate::launch::dock_app_id(&t.app_id) == Some(id))
                });
            if let (Some(target), Some(seat)) = (target, &self.seat) {
                if let Some(handle) = &target.handle {
                    handle.activate(seat);
                    eprintln!("{{\"shell\":\"activate\",\"app\":{id:?}}}");
                    return;
                }
            }
        }
        match crate::launch::launch(id) {
            Ok(pid) => {
                eprintln!("{{\"shell\":\"launch\",\"app\":{id:?},\"pid\":{pid}}}");
                // Rebote del icono mientras la aplicación abre su primera ventana.
                let reduced = self.shell.reduced_motion;
                self.shell.dock.bounce(id, reduced);
                self.surfaces[Kind::Dock as usize].dirty = true;
            }
            Err(error) => eprintln!("{{\"shell\":\"launch\",\"app\":{id:?},\"error\":{error:?}}}"),
        }
    }

    fn open_context_menu(&mut self) {
        let Some(kind) = self.pointer_on else {
            return;
        };
        let (ox, oy) = self.origin(kind);
        let (x, y) = (self.pointer.0 as f32 + ox, self.pointer.1 as f32 + oy);
        let (ow, oh) = self.output();
        let mut items = match kind {
            Kind::Wallpaper => vec![
                (
                    "Abrir Archivos".into(),
                    MenuAction::Launch("archivos".into()),
                ),
                (
                    "Abrir Terminal".into(),
                    MenuAction::Launch("terminal".into()),
                ),
            ],
            Kind::Dock => {
                let axis = self.shell.dock.axis((ow, oh), x, y);
                let Some(index) = self.shell.dock.item_at(axis) else {
                    return;
                };
                let id = self.shell.dock.items[index].id.clone();
                // Solo ofrecer acciones para aplicaciones instaladas.
                if !crate::launch::desktop_file(&id).is_some_and(|path| path.exists()) {
                    return;
                }
                let mut actions: Vec<_> = self
                    .toplevels
                    .iter()
                    .filter(|t| crate::launch::dock_app_id(&t.app_id) == Some(id.as_str()))
                    .filter_map(|t| {
                        t.handle.as_ref().map(|handle| {
                            let title: String = t.title.chars().take(25).collect();
                            let label = if title.is_empty() {
                                self.shell.dock.items[index].label.clone()
                            } else {
                                title
                            };
                            (
                                format!(
                                    "{} {label}",
                                    if t.minimized { "Restaurar" } else { "Activar" }
                                ),
                                MenuAction::Activate(handle.clone()),
                            )
                        })
                    })
                    .collect();
                actions.push((
                    if actions.is_empty() {
                        "Abrir aplicación"
                    } else {
                        "Nueva ventana"
                    }
                    .into(),
                    MenuAction::Launch(id),
                ));
                actions
            }
            _ => return,
        };
        if kind == Kind::Wallpaper && std::path::Path::new("/usr/share/cairnos/installer/manifest.json").exists() {
            items.push(("Instalar CairnOS".into(), MenuAction::Launch("instalar".into())));
        }
        items.push(("Cancelar".into(), MenuAction::Cancel));
        let height = items.len() as f32 * 34.0 + 12.0;
        self.menu = Some(ContextMenu {
            rect: Rect::new(
                x.min((ow - 240.0).max(0.0)),
                y.min((oh - height).max(0.0)),
                240.0,
                height,
            ),
            items,
            hover: None,
        });
        self.surfaces[Kind::Menu as usize].dirty = true;
        eprintln!("{{\"shell\":\"context-menu\",\"source\":\"{kind:?}\"}}");
    }

    fn menu_click(&mut self) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        let item = menu.item_at(self.pointer.0, self.pointer.1);
        self.surfaces[Kind::Menu as usize].dirty = true;
        eprintln!("{{\"shell\":\"context-menu-closed\"}}");
        if let Some((_, action)) = item.and_then(|index| menu.items.get(index)) {
            match action {
                MenuAction::Launch(id) => self.activate_or_launch(id, true),
                MenuAction::Activate(handle) => {
                    if let Some(seat) = &self.seat {
                        handle.activate(seat);
                    }
                }
                MenuAction::Cancel => {}
            }
        }
    }

    fn pointer_moved(&mut self) {
        let (ox, oy) = match self.pointer_on {
            Some(kind) => self.origin(kind),
            None => return,
        };
        let (x, y) = (self.pointer.0 as f32 + ox, self.pointer.1 as f32 + oy);
        let mut shape = Shape::Default;
        if self.pointer_on == Some(Kind::Dock) {
            let axis = self.shell.dock.axis(self.output(), x, y);
            self.shell
                .dock
                .set_pointer_axis(Some(axis), self.shell.reduced_motion);
            self.surfaces[Kind::Dock as usize].dirty = true;
            if self.shell.dock.item_at(axis).is_some() {
                shape = Shape::Pointer;
            }
        }
        if self.pointer_on == Some(Kind::Island) {
            shape = Shape::Pointer;
        }
        if self.pointer_on == Some(Kind::Menu) {
            if let Some(menu) = &mut self.menu {
                let hover = menu.item_at(self.pointer.0, self.pointer.1);
                if hover != menu.hover {
                    menu.hover = hover;
                    self.surfaces[Kind::Menu as usize].dirty = true;
                }
                if hover.is_some() {
                    shape = Shape::Pointer;
                }
            }
        }
        self.set_shape(shape);
    }

    /// Pide al compositor el cursor `shape` si cambió desde el último `enter`.
    fn set_shape(&mut self, shape: Shape) {
        if self.shape == Some(shape) {
            return;
        }
        if let Some(device) = &self.cursor_device {
            device.set_shape(self.enter_serial, shape);
            self.shape = Some(shape);
        }
    }

    /// Pulsación en la isla: la abre si está cerrada o aplica la acción de la zona.
    fn island_click(&mut self) {
        let reduced = self.shell.reduced_motion;
        if !self.shell.island.is_open() {
            self.open_island();
            return;
        }
        let (x, y) = (self.pointer.0 as f32, self.pointer.1 as f32);
        let Some((_, action)) = self
            .island_hits
            .iter()
            .find(|(r, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            .cloned()
        else {
            return;
        };
        match &action {
            IslandAction::OpenFile(index) => {
                if let Some(file) = self.shell.island.recent.get(*index) {
                    match crate::launch::open_path(&file.path) {
                        Ok(pid) => eprintln!("{{\"shell\":\"island-open-file\",\"pid\":{pid}}}"),
                        Err(error) => eprintln!("{{\"shell\":\"island-open-file\",\"error\":{error:?}}}"),
                    }
                }
                self.shell.island.escape_close(reduced);
            }
            other => self.shell.island.apply(other, reduced),
        }
        eprintln!("{{\"shell\":\"island-action\",\"action\":{:?}}}", format!("{action:?}"));
        self.surfaces[Kind::Island as usize].dirty = true;
    }

    fn open_island(&mut self) {
        let reduced = self.shell.reduced_motion;
        self.refresh_recent();
        self.shell.island.click_open(reduced);
        self.surfaces[Kind::Island as usize].dirty = true;
        eprintln!("{{\"shell\":\"island\",\"open\":true}}");
    }

    /// Clic fuera de la isla (fondo o dock): la cierra si estaba abierta.
    fn close_island(&mut self) {
        if self.shell.island.is_open() {
            let reduced = self.shell.reduced_motion;
            self.shell.island.escape_close(reduced);
            self.surfaces[Kind::Island as usize].dirty = true;
            eprintln!("{{\"shell\":\"island\",\"open\":false}}");
        }
    }

    fn refresh_recent(&mut self) {
        if let Some(home) = std::env::var_os("HOME") {
            self.shell.island.recent = crate::recent::load(std::path::Path::new(&home));
        }
    }

    /// Retardos de apertura y cierre, avisos y temporizador de la isla.
    fn advance_timers(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_timers).as_secs_f32();
        self.last_timers = now;
        let reduced = self.shell.reduced_motion;
        let was_open = self.shell.island.is_open();
        let (changed, finished) = self.shell.island.advance(dt, reduced);
        let open = self.shell.island.is_open();
        if open && !was_open {
            self.refresh_recent();
        }
        if open != was_open {
            eprintln!("{{\"shell\":\"island\",\"open\":{open}}}");
        }
        if let Some(total) = finished {
            eprintln!("{{\"shell\":\"island-timer-done\",\"secs\":{total}}}");
            self.shell.island.flash("Temporizador terminado", reduced);
        }
        if changed || finished.is_some() {
            self.surfaces[Kind::Island as usize].dirty = true;
        }
    }

    fn animate(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;
        let reduced = self.shell.reduced_motion;
        if self.shell.dock.tick(dt, reduced) {
            self.surfaces[Kind::Dock as usize].dirty = true;
        }
        if self.shell.island.tick(dt, reduced) {
            self.surfaces[Kind::Island as usize].dirty = true;
        }
    }
}

/// Clasifica un error de la conexión: `Ok(true)` si el compositor la cerró
/// (fin normal de la sesión), `Ok(false)` si es transitorio (socket lleno).
fn connection_closed(error: impl std::fmt::Display) -> Result<bool, String> {
    let error = error.to_string();
    if error.contains("temporarily unavailable") {
        Ok(false)
    } else if error.contains("Broken pipe") || error.contains("Connection reset") {
        eprintln!("{{\"shell\":\"compositor-closed\"}}");
        Ok(true)
    } else {
        Err(error)
    }
}

/// Ejecuta el shell hasta que el compositor cierre la conexión.
/// `frame_limit` termina tras N cuadros confirmados (pruebas).
pub fn run(
    reduced_motion: bool,
    frame_limit: Option<u64>,
    text: Box<dyn TextPainter>,
) -> Result<(), String> {
    let conn = Connection::connect_to_env()
        .map_err(|err| format!("no se pudo conectar al compositor Wayland: {err}"))?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals
        .bind(&qh, 4..=6, ())
        .map_err(|e| format!("wl_compositor: {e}"))?;
    let shm: WlShm = globals
        .bind(&qh, 1..=1, ())
        .map_err(|e| format!("wl_shm: {e}"))?;
    let layer_shell: ZwlrLayerShellV1 = globals
        .bind(&qh, 1..=4, ())
        .map_err(|e| format!("el compositor no ofrece wlr-layer-shell: {e}"))?;
    // El seat y el vidrio son opcionales: sin ellos el escritorio sigue funcionando.
    let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=7, ()).ok();
    let _manager = globals.bind::<Manager, _, _>(&qh, 1..=1, ()).ok();
    let effects = globals
        .bind::<ExtBackgroundEffectManagerV1, _, _>(&qh, 1..=1, ())
        .ok();
    let cursor_shapes = globals
        .bind::<WpCursorShapeManagerV1, _, _>(&qh, 1..=1, ())
        .ok();

    let preferences = crate::preferences::load();
    let reduced_motion = reduced_motion || preferences.as_ref().is_some_and(|p|p.reduced_motion);
    let mut shell = DesktopShell::new(1920.0, 1080.0, reduced_motion);
    if let Some(p) = &preferences { shell.theme = crate::preferences::theme(p); }
    let plan = build_layer_plan(shell.dock.mode);
    let sizes = [
        (0, 0),
        (0, DOCK_SURFACE_H),
        (ISLAND_SURFACE_W, ISLAND_SURFACE_H),
        (0, 0),
    ];
    let kinds = [Kind::Wallpaper, Kind::Dock, Kind::Island, Kind::Menu];
    let mut surfaces = Vec::new();
    for ((plan, size), kind) in plan.iter().zip(sizes).zip(kinds) {
        let surface = compositor.create_surface(&qh, ());
        let layer = layer_shell.get_layer_surface(
            &surface,
            None,
            plan.layer,
            plan.namespace.into(),
            &qh,
            kind,
        );
        layer.set_anchor(plan.anchor);
        layer.set_size(size.0, size.1);
        layer.set_exclusive_zone(plan.exclusive_zone);
        if kind == Kind::Island {
            layer.set_margin(0, 0, 0, 0);
        }
        surface.commit();
        surfaces.push(Surface {
            surface,
            _layer: layer,
            width: size.0,
            height: size.1,
            configured: false,
            dirty: true,
            frame_pending: false,
            buffers: Vec::new(),
            input: None,
            effect: None,
            glass: None,
        });
    }

    if let Some(manager) = &effects {
        for kind in [Kind::Dock, Kind::Island] {
            let s = &mut surfaces[kind as usize];
            s.effect = Some(manager.get_background_effect(&s.surface, &qh, ()));
        }
    }
    eprintln!(
        "{{\"shell\":\"glass\",\"available\":{}}}",
        effects.is_some()
    );

    let mut app = App {
        compositor,
        seat,
        toplevels: Vec::new(),
        shm,
        surfaces,
        shell,
        menu: None,
        text,
        pointer_on: None,
        pointer: (0.0, 0.0),
        cursor_shapes,
        cursor_device: None,
        enter_serial: 0,
        shape: None,
        last_tick: Instant::now(),
        last_timers: Instant::now(),
        island_hits: Vec::new(),
        clock: local_clock(),
        closed: false,
        frames: 0,
    };
    eprintln!("{{\"shell\":\"started\",\"surfaces\":4}}");

    let mut announced = false;
    while !app.closed {
        app.advance_timers();
        app.redraw(&qh);
        if !announced
            && app
                .surfaces
                .iter()
                .all(|s| s.configured && !s.buffers.is_empty())
        {
            let (w, h) = app.output();
            eprintln!("{{\"shell\":\"mapped\",\"output\":[{w},{h}]}}");
            announced = true;
        }
        if frame_limit.is_some_and(|limit| app.frames >= limit) {
            break;
        }
        if let Err(error) = queue.flush()
            && connection_closed(error)?
        {
            break;
        }
        // Despierta al menos cada segundo para actualizar el reloj de la isla.
        if let Some(guard) = queue.prepare_read() {
            let fd = guard.connection_fd();
            let mut fds = [rustix::event::PollFd::new(
                &fd,
                rustix::event::PollFlags::IN,
            )];
            // Con retardos o cuentas atrás en curso, despierta cada 20 ms.
            let timeout = if app.shell.island.wants_timers() {
                rustix::event::Timespec { tv_sec: 0, tv_nsec: 20_000_000 }
            } else {
                rustix::event::Timespec { tv_sec: 1, tv_nsec: 0 }
            };
            let ready = rustix::event::poll(&mut fds, Some(&timeout)).unwrap_or(0);
            if ready > 0
                && let Err(error) = guard.read()
                && connection_closed(error)?
            {
                break;
            }
        }
        if let Err(error) = queue.dispatch_pending(&mut app)
            && connection_closed(error)?
        {
            break;
        }
        // Las respuestas inmediatas (cursor) salen antes del próximo repintado.
        if let Err(error) = queue.flush()
            && connection_closed(error)?
        {
            break;
        }
        let clock = local_clock();
        if clock != app.clock {
            app.clock = clock;
            app.surfaces[Kind::Island as usize].dirty = true;
        }
    }
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, Kind> for App {
    fn event(
        app: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        kind: &Kind,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer.ack_configure(serial);
                let s = &mut app.surfaces[*kind as usize];
                if width > 0 {
                    s.width = width;
                }
                if height > 0 {
                    s.height = height;
                }
                s.configured = true;
                s.dirty = true;
                if *kind == Kind::Wallpaper {
                    // El modelo del shell sigue el tamaño real de la salida.
                    let (w, h) = (s.width as f32, s.height as f32);
                    if (app.shell.output_width, app.shell.output_height) != (w, h) {
                        let reduced = app.shell.reduced_motion;
                        app.shell = DesktopShell::new(w, h, reduced);
                        if let Some(p) = crate::preferences::load() { app.shell.theme = crate::preferences::theme(&p); }
                        for s in &mut app.surfaces {
                            s.dirty = true;
                        }
                    }
                }
            }
            zwlr_layer_surface_v1::Event::Closed => app.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, Kind> for App {
    fn event(
        app: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        kind: &Kind,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            app.surfaces[*kind as usize].frame_pending = false;
            app.frames += 1;
            app.animate();
        }
    }
}

impl Dispatch<WlBuffer, (usize, usize)> for App {
    fn event(
        app: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        data: &(usize, usize),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event
            && let Some(buffer) = app.surfaces[data.0].buffers.get_mut(data.1)
        {
            buffer.busy = false;
        }
    }
}

impl Dispatch<WlSeat, ()> for App {
    fn event(
        app: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
            if !caps.contains(wl_seat::Capability::Pointer) {
                return;
            }
            let pointer = seat.get_pointer(qh, ());
            if let Some(manager) = &app.cursor_shapes {
                app.cursor_device = Some(manager.get_pointer(&pointer, qh, ()));
            }
        }
    }
}

impl Dispatch<WlPointer, ()> for App {
    fn event(
        app: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                app.enter_serial = serial;
                app.shape = None;
                app.pointer_on = [Kind::Wallpaper, Kind::Dock, Kind::Island, Kind::Menu]
                    .into_iter()
                    .find(|k| app.surfaces[*k as usize].surface == surface);
                app.pointer = (surface_x, surface_y);
                if app.pointer_on == Some(Kind::Island) {
                    app.shell.island.pointer_enter();
                }
                app.pointer_moved();
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                app.pointer = (surface_x, surface_y);
                app.pointer_moved();
            }
            wl_pointer::Event::Leave { .. } => {
                if app.pointer_on == Some(Kind::Island) {
                    app.shell.island.pointer_leave();
                }
                if app.pointer_on == Some(Kind::Dock) {
                    let reduced = app.shell.reduced_motion;
                    app.shell.dock.set_pointer_axis(None, reduced);
                    app.shell.dock.set_pressed(None);
                    app.surfaces[Kind::Dock as usize].dirty = true;
                }
                app.pointer_on = None;
            }
            wl_pointer::Event::Button {
                state: WEnum::Value(wl_pointer::ButtonState::Released),
                ..
            } => {
                if app.shell.dock.set_pressed(None) {
                    app.surfaces[Kind::Dock as usize].dirty = true;
                }
            }
            wl_pointer::Event::Button {
                button: BTN_LEFT | BTN_RIGHT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Menu) => app.menu_click(),
            wl_pointer::Event::Button {
                button: BTN_RIGHT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => app.open_context_menu(),
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Dock) => {
                app.close_island();
                app.dock_click()
            }
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Wallpaper) => app.close_island(),
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Island) => app.island_click(),
            _ => {}
        }
    }
}

delegate_noop!(App: WlCompositor);
delegate_noop!(App: WpCursorShapeManagerV1);
delegate_noop!(App: WpCursorShapeDeviceV1);
delegate_noop!(App: WlSurface);
delegate_noop!(App: WlRegion);
delegate_noop!(App: WlShmPool);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: ZwlrLayerShellV1);
delegate_noop!(App: ignore ExtBackgroundEffectManagerV1);
delegate_noop!(App: ExtBackgroundEffectSurfaceV1);

impl Dispatch<WlKeyboard, ()> for App {
    fn event(
        app: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Key {
            key: 1,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = event
        {
            if app.menu.take().is_some() {
                app.surfaces[Kind::Menu as usize].dirty = true;
                eprintln!("{{\"shell\":\"context-menu-closed\",\"reason\":\"escape\"}}");
            }
        }
    }
}

impl App {
    fn update_running_apps(&mut self) {
        let mut changed = false;
        for item in &mut self.shell.dock.items {
            let windows: Vec<_> = self
                .toplevels
                .iter()
                .filter(|t| crate::launch::dock_app_id(&t.app_id) == Some(item.id.as_str()))
                .collect();
            let running = !windows.is_empty();
            let minimized = running && windows.iter().all(|t| t.minimized);
            changed |= item.running != running || item.minimized != minimized;
            if item.running != running || item.minimized != minimized {
                eprintln!(
                    "{{\"shell\":\"dock-state\",\"app\":{:?},\"running\":{running},\"minimized\":{minimized}}}",
                    item.id
                );
            }
            item.running = running;
            item.minimized = minimized;
        }
        if changed {
            self.surfaces[Kind::Dock as usize].dirty = true;
        }
    }
}
impl Dispatch<Manager, ()> for App {
    fn event(
        app: &mut Self,
        _: &Manager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Toplevel { toplevel } = event {
            app.toplevels.push(Toplevel {
                handle: Some(toplevel),
                ..Default::default()
            });
        }
    }
    wayland_client::event_created_child!(App, Manager, [0 => (Handle, ())]);
}
impl Dispatch<Handle, ()> for App {
    fn event(
        app: &mut Self,
        handle: &Handle,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(index) = app
            .toplevels
            .iter()
            .position(|t| t.handle.as_ref() == Some(handle))
        else {
            return;
        };
        let top = &mut app.toplevels[index];
        match event {
            handle::Event::Title { title } => top.title = title,
            handle::Event::AppId { app_id } => top.app_id = app_id,
            handle::Event::State { state } => {
                let flags: Vec<_> = state
                    .chunks_exact(4)
                    .map(|b| u32::from_ne_bytes(b.try_into().unwrap()))
                    .collect();
                top.minimized = flags.contains(&1);
                top.active = flags.contains(&2);
            }
            handle::Event::Done => app.update_running_apps(),
            handle::Event::Closed => {
                app.toplevels.remove(index);
                handle.destroy();
                app.update_running_apps();
            }
            _ => {}
        }
    }
}
