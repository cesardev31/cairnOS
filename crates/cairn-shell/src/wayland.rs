//! Cliente Wayland de capa (`wlr-layer-shell`, solo Linux).
//!
//! Crea tres superficies desacopladas del compositor:
//! - `cairn-wallpaper`: capa `Background` a pantalla completa.
//! - `cairn-dock`: capa `Top`, franja inferior con zona exclusiva; su región de
//!   entrada se limita al contenedor para no bloquear las ventanas.
//! - `cairn-topbar`: barra superior con tres islas y zona exclusiva.
//!
//! Dibuja en CPU (`paint`) sobre buffers `wl_shm` dobles y anima los resortes
//! del modelo solo mientras hay movimiento, guiado por callbacks de cuadro.

use crate::i18n::{tr, trf};
use std::os::fd::AsFd;
use std::collections::HashMap;
use std::time::Instant;

use memmap2::MmapMut;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_keyboard::{self, WlKeyboard},
    wl_output::WlOutput,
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
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self as ext_handle, ExtForeignToplevelHandleV1 as ExtHandle},
    ext_foreign_toplevel_list_v1::{self as ext_list, ExtForeignToplevelListV1 as ExtList},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as SourceManager,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1 as CaptureSource,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{
        self as capture_frame, ExtImageCopyCaptureFrameV1 as CaptureFrame,
    },
    ext_image_copy_capture_manager_v1::{
        self as capture_manager, ExtImageCopyCaptureManagerV1 as CaptureManager,
    },
    ext_image_copy_capture_session_v1::{
        self as capture_session, ExtImageCopyCaptureSessionV1 as CaptureSession,
    },
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self as ws_group, ExtWorkspaceGroupHandleV1 as WsGroup},
    ext_workspace_handle_v1::{self as ws_handle, ExtWorkspaceHandleV1 as WsHandle},
    ext_workspace_manager_v1::{self as ws_manager, ExtWorkspaceManagerV1 as WsManager},
};
use wayland_protocols::wp::alpha_modifier::v1::client::{
    wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1, wp_alpha_modifier_v1::WpAlphaModifierV1,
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

use crate::control_panel::{self, Panel};
use crate::desktop_render::{self, TextPainter};
use crate::dock::{DockMode, DockState};
use crate::ghost::Ghost;
use crate::island::IslandAction;
use crate::paint::{Canvas, Rect};
use crate::scene::DesktopShell;
use xkbcommon::xkb;

mod monitors;

/// Franja del dock: contenedor, iconos magnificados, rebote y etiqueta.
const DOCK_SURFACE_H: u32 = 200;
/// Ancho de la superficie del dock lateral: el dock y la etiqueta a su derecha.
const LATERAL_SURFACE_W: u32 = 300;

/// Anclaje y tamaño de la superficie del dock en cada estilo.
fn dock_surface(mode: DockMode) -> (Anchor, (u32, u32)) {
    match mode {
        DockMode::Floating | DockMode::FullBar => (Anchor::Bottom | Anchor::Left | Anchor::Right, (0, DOCK_SURFACE_H)),
        DockMode::Lateral => (Anchor::Left | Anchor::Top | Anchor::Bottom, (LATERAL_SURFACE_W, 0)),
    }
}

/// Franja del borde que las ventanas dejan libre al dock: ninguna si se esconde.
fn dock_zone(dock: &DockState, hides: bool) -> i32 {
    use crate::dock::{BAR_H, DOCK_MARGIN, DOCK_PADDING};
    if hides {
        return 0;
    }
    match dock.mode {
        DockMode::FullBar => BAR_H as i32,
        // Separación, dock y otro tanto de aire hasta las ventanas.
        _ => (dock.base_icon_px + DOCK_PADDING * 2.0 + DOCK_MARGIN + 16.0) as i32,
    }
}

/// ¿El tamaño configurado es el de la superficie del dock en `mode`?
///
/// Al cambiar de estilo llegan `configure` de los estilos intermedios: pintar
/// con uno de ellos dejaría el dock dibujado en otro borde.
fn dock_size_matches(mode: DockMode, size: (u32, u32)) -> bool {
    match mode {
        DockMode::Lateral => size.0 == LATERAL_SURFACE_W,
        _ => size.1 == DOCK_SURFACE_H && size.0 != LATERAL_SURFACE_W,
    }
}

/// La barra completa sustituye a las islas superiores.
fn topbar_zone(mode: DockMode) -> i32 {
    if mode == DockMode::FullBar { 0 } else { crate::topbar::EXCLUSIVE_ZONE }
}
/// Alto de la franja superior: cabe la isla dinámica abierta.
const TOPBAR_SURFACE_H: u32 = 236;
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

pub fn build_layer_plan(dock: &DockState, dock_hides: bool) -> [LayerSurfacePlan; 7] {
    let (dock_mode, dock_anchor) = (dock.mode, dock_surface(dock.mode).0);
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
            exclusive_zone: dock_zone(dock, dock_hides),
        },
        LayerSurfacePlan {
            namespace: "cairn-topbar",
            layer: Layer::Top,
            anchor: Anchor::Top | Anchor::Left | Anchor::Right,
            exclusive_zone: topbar_zone(dock_mode),
        },
        // El lanzador comparte la capa del dock y se crea antes que él (ver
        // `CREATION_ORDER`): el dock queda encima y sigue a mano, como en macOS.
        // El menú contextual, en Overlay, se ve sobre ambos.
        LayerSurfacePlan {
            namespace: "cairn-launcher",
            layer: Layer::Top,
            anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
            exclusive_zone: -1,
        },
        LayerSurfacePlan {
            namespace: "cairn-context-menu",
            layer: Layer::Overlay,
            anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
            exclusive_zone: -1,
        },
        // Vistas previas de ventanas: franja sobre el dock, mapeada después
        // de él en la misma capa para quedar encima.
        LayerSurfacePlan {
            namespace: "cairn-window-previews",
            layer: Layer::Top,
            anchor: Anchor::Bottom | Anchor::Left | Anchor::Right,
            exclusive_zone: -1,
        },
        // Icono que se arrastra: pequeña, por encima de todo y sin recibir el
        // puntero. Se mueve con sus márgenes por toda la pantalla.
        LayerSurfacePlan {
            namespace: "cairn-drag-icon",
            layer: Layer::Overlay,
            anchor: Anchor::Top | Anchor::Left,
            exclusive_zone: -1,
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Wallpaper = 0,
    Dock = 1,
    Island = 2,
    Launcher = 3,
    Menu = 4,
    Previews = 5,
    Ghost = 6,
}

const KINDS: [Kind; 7] = [
    Kind::Wallpaper,
    Kind::Dock,
    Kind::Island,
    Kind::Launcher,
    Kind::Menu,
    Kind::Previews,
    Kind::Ghost,
];

/// Orden de creación de las capas: en una misma capa, la creada después
/// queda encima. El lanzador se crea antes que el dock y la barra superior.
///
/// Las zonas exclusivas se reparten en el mismo orden: la barra superior va
/// antes que el dock para conservar todo el ancho (y sus islas centradas)
/// cuando el dock lateral reserva el borde izquierdo.
const CREATION_ORDER: [Kind; 7] = [
    Kind::Wallpaper,
    Kind::Launcher,
    Kind::Island,
    Kind::Dock,
    Kind::Menu,
    Kind::Previews,
    Kind::Ghost,
];

/// Alto de la franja del borde que vuelve a mostrar el dock y las islas.
const EDGE_PX: f32 = 4.0;

/// Multiplica la opacidad de todo el lienzo por `alpha`.
fn fade(canvas: &mut Canvas, alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    for px in canvas.data.iter_mut() {
        for c in px.iter_mut() {
            *c *= a;
        }
    }
}

const PREVIEWS_SURFACE_H: u32 = crate::previews::SURFACE_H;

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
    /// Búfer del último cuadro confirmado, para saber qué cambia el siguiente.
    shown: Option<usize>,
    input: Option<Rect>,
    /// Región de entrada compuesta (barra superior: islas sueltas).
    input_rects: Vec<Rect>,
    /// Objeto de efecto de fondo y última región de vidrio enviada.
    effect: Option<ExtBackgroundEffectSurfaceV1>,
    glass: Option<Vec<(Rect, f32)>>,
    /// Margen inferior pedido a la capa (solo las vistas previas lo cambian).
    margin: i32,
    /// Opacidad que aplica el compositor, si la ofrece, y la última enviada.
    alpha: Option<WpAlphaModifierSurfaceV1>,
    opacity: f32,
}

enum MenuAction {
    Launch(String),
    /// Abrir una app del catálogo (índice).
    LaunchEntry(usize),
    /// «Mover a…»: abre la lista de categorías para una app.
    Categories(String),
    Move(String, crate::app_categories::Category),
    Activate(Handle),
    Pin(String, String),
    Unpin(String),
    /// Acción en la Terminal: la ejecuta el compositor (`copy`, `paste`…).
    Terminal(&'static str),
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
    /// Identificador propio del shell (estable mientras exista la ventana).
    id: u64,
    handle: Option<Handle>,
    app_id: String,
    title: String,
    minimized: bool,
    active: bool,
    /// Maximizada o a pantalla completa: el escritorio se oculta.
    maximized: bool,
    /// A pantalla completa: además, los bordes son de la ventana.
    fullscreen: bool,
    /// Pantalla en la que se ve; ninguna si está minimizada o en otro escritorio.
    output: Option<WlOutput>,
    /// Último rectángulo del icono enviado con `set_rectangle`.
    icon: Option<(i32, i32, i32, i32)>,
}

struct App {
    compositor: WlCompositor,
    monitors: monitors::Monitors,
    seat: Option<WlSeat>,
    toplevels: Vec<Toplevel>,
    shm: WlShm,
    surfaces: Vec<Surface>,
    shell: DesktopShell,
    menu: Option<ContextMenu>,
    /// Elegida en el menú; se envía cuando el menú ya soltó el teclado.
    terminal_action: Option<&'static str>,
    terminal_menu_stamp: Option<std::time::SystemTime>,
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
    /// El último avance dejó algún muelle en movimiento.
    animating: bool,
    /// Último avance de los retardos y el temporizador de la isla.
    last_timers: Instant,
    /// Fecha de `desktop.conf` ya aplicada; si cambia, Ajustes guardó algo.
    prefs_stamp: Option<std::time::SystemTime>,
    language: &'static str,
    keyboard_stamp: Option<std::time::SystemTime>,
    /// Ocultación de dock, islas laterales e isla central (0 visible, 1 oculta).
    hide: [f32; 3],
    /// Avisos del servidor `org.freedesktop.Notifications`.
    media: crate::media::Monitor,
    media_choice: String,
    notices: Option<(std::sync::mpsc::Receiver<crate::notify_server::Event>, std::os::unix::net::UnixStream)>,
    /// Zonas pulsables de la isla abierta (coordenadas de su superficie).
    island_hits: Vec<desktop_render::IslandHit>,
    /// Zonas de los extremos de la barra completa, en coordenadas del dock.
    bar_hits: Vec<(Rect, desktop_render::BarHit)>,
    clock: (String, String),
    closed: bool,
    frames: u64,
    /// Apps instaladas (entradas de escritorio).
    catalog: Vec<crate::apps::AppEntry>,
    /// `app_id` sin entrada por los que ya se releyó el catálogo.
    unknown_apps: std::collections::HashSet<String>,
    launcher: crate::launcher::LauncherState,
    launcher_hits: Vec<(Rect, crate::launcher::LauncherHit)>,
    /// App pulsada en la caja: al soltar se abre, y si se mueve se arrastra.
    launcher_press: Option<(usize, (f32, f32))>,
    launcher_stamp: Option<std::time::SystemTime>,
    /// Última vez que el botón de encendido pidió el menú de energía.
    power_menu_stamp: Option<std::time::SystemTime>,
    /// Teclas de volumen, brillo, multimedia y Fn que anota el compositor.
    hotkeys: crate::hotkeys::Reader,
    /// Modo consola abierto, aunque no se vea, y por dónde se le llama.
    console: Option<(std::process::Child, std::process::ChildStdin)>,
    /// Versiones nuevas que vio el servicio del sistema (aviso en la barra).
    system_updates: Vec<(String, String, String)>,
    system_updates_read: Option<Instant>,
    /// Vista elegida para el botón Aplicaciones.
    launcher_view: crate::launcher::View,
    /// Icono en vuelo, y casilla de la caja a la que vuelve si se suelta fuera.
    ghost: Option<Ghost>,
    ghost_home: Option<Rect>,
    /// Multiplicador de la velocidad de las animaciones.
    pace: f32,
    dock_bounce: bool,
    dock_hides: bool,
    /// Icono pulsado en el dock y posición de la pulsación (coordenadas de la salida).
    dock_press: Option<(usize, (f32, f32))>,
    keyboard: Option<xkb::State>,
    qh: QueueHandle<App>,
    next_toplevel: u64,
    /// Lista estándar de ventanas y capturas para las vistas previas.
    ext_toplevels: Vec<ExtToplevel>,
    capture_sources: Option<SourceManager>,
    capture_manager: Option<CaptureManager>,
    captures: Vec<CaptureJob>,
    previews: Option<crate::previews::PreviewPanel>,
    preview_hits: Vec<(Rect, usize)>,
    /// Icono bajo el puntero y desde cuándo (para abrir las vistas previas).
    preview_hover: Option<(String, Instant)>,
    /// Cierre diferido: deja pasar del icono al panel.
    preview_hide_at: Option<Instant>,
    _workspace_manager: Option<WsManager>,
    workspace_group: Option<WsGroup>,
    workspaces: Vec<ShellWorkspace>,
    panel: crate::spaces_panel::PanelAnim,
    /// Vista de todas las ventanas del escritorio (tres dedos hacia arriba).
    overview: crate::window_overview::Overview,
    /// Selector de Alt + Tab abierto.
    switcher: Option<crate::switcher::Switcher>,
    /// Ventanas por uso, de la más reciente a la más antigua.
    recent: Vec<u64>,
    battery_alerts: crate::battery_alerts::BatteryAlerts,
    /// Ventanas que escondió la marca de la barra, para devolverlas.
    desktop_hidden: Vec<u64>,
    /// Recorte de pantalla en curso (Super + Mayús + S).
    snip: Option<crate::snip::Snip>,
    /// Lo último que desplazó fueron los dedos en el panel táctil, no una rueda.
    fingers: bool,
    /// Cuándo ensayar los dibujos que aún no se han hecho nunca.
    rehearse_at: Option<Instant>,
    panel_layout: Option<crate::spaces_panel::PanelLayout>,
    /// Ventanas del escritorio activo, en el orden de las filas del panel.
    panel_rows: Vec<WorkspaceWindow>,
    restore_queue: Option<crate::session_restore::Queue>,
    restore_load: crate::session_restore::Load,
    window_spaces: Vec<WorkspaceWindow>,
    workspace_previews: HashMap<String, Canvas>,
    /// Fondo reducido para las miniaturas de escritorio.
    mini_wallpaper: Option<Canvas>,
    topbar: crate::topbar::TopbarState,
    /// Centro de control, energía y privacidad.
    controls: Option<crate::controls::Monitor>,
    /// Bluetooth para la baldosa del panel rápido y la tecla de modo avión.
    bluetooth: crate::bluetooth::Client,
    bluetooth_state: crate::bluetooth::Panel,
    status: crate::controls::Status,
    quick: control_panel::Anim,
    quick_layout: Option<control_panel::Layout>,
    /// Historial del portapapeles: lo que copian las apps, para volver a pegarlo.
    clipboard: crate::clipboard::ClipboardPanel,
    clipboard_read: Option<Instant>,
    update_logged: Option<[f32; 4]>,
    /// Icono del que nace el panel, en coordenadas de la salida.
    quick_icon: Rect,
    quick_confirm: Option<crate::controls::Power>,
    /// Deslizador que se arrastra.
    quick_drag: Option<control_panel::Hit>,
    /// Hasta entonces manda el valor que puso el usuario, no el que llega.
    quick_hold: Option<Instant>,
    do_not_disturb: bool,
    /// Hay un juego a pantalla completa, y cuántos avisos esperan a que acabe.
    playing: Option<usize>,
    /// Geometría del último cuadro dibujado (entrada, vidrio y clics).
    indicators: crate::indicators::Monitor,
    topbar_layout: crate::topbar::TopbarLayout,
    island_hovering: bool,
    /// App y título que muestra la isla izquierda.
    topbar_window: (String, String),
    /// Memoria del último lienzo, para no pedirla en cada cuadro.
    scratch: Vec<[f32; 4]>,
    reclaim_heap: bool,
    /// Transparencia ya aplicada a las terminales abiertas.
    transparency: u8,
    /// Navegador predeterminado visto la última vez; al cambiar se fija en el dock.
    browser: Option<String>,
}

struct ShellWorkspace {
    handle: WsHandle,
    id: String,
    name: String,
    active: bool,
}

/// Ventana según `ext-foreign-toplevel-list-v1`.
struct ExtToplevel {
    handle: ExtHandle,
    identifier: String,
    app_id: String,
    title: String,
}

/// Captura en curso de una ventana para su miniatura.
struct CaptureJob {
    /// Identificador `ext` de la ventana.
    key: String,
    window: u64,
    target: CaptureTarget,
    source: CaptureSource,
    session: CaptureSession,
    frame: Option<CaptureFrame>,
    size: Option<(u32, u32)>,
    format: Option<wl_shm::Format>,
    buffer: Option<(WlBuffer, MmapMut, u32)>,
}

#[derive(Clone, PartialEq)]
enum CaptureTarget {
    Dock,
    Workspace(String),
    Overview,
    Switcher,
}

#[derive(Clone)]
struct WorkspaceWindow {
    space: String,
    key: u64,
    app_id: String,
    title: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    /// Identificador `ext` de la ventana: vacío si no se anuncia, `None` si el
    /// compositor es de una versión anterior y no lo envía.
    identifier: Option<String>,
}

impl WorkspaceWindow {
    /// Su sitio en el escritorio.
    fn rect(&self) -> Rect {
        Rect::new(self.x as f32, self.y as f32, self.width as f32, self.height as f32)
    }

    /// Una línea de la respuesta a `list`.
    fn parse(line: &str) -> Option<Self> {
        let mut f = line.split('\t');
        Some(Self {
            space: f.next()?.to_owned(),
            key: f.next()?.parse().ok()?,
            app_id: f.next()?.to_owned(),
            title: f.next()?.to_owned(),
            x: f.next()?.parse().ok()?,
            y: f.next()?.parse().ok()?,
            width: f.next()?.parse().ok()?,
            height: f.next()?.parse().ok()?,
            identifier: f.next().map(str::to_owned),
        })
    }

    /// Si es la ventana con ese identificador. La app y el título, que pueden
    /// repetirse, solo cuentan cuando falta el identificador.
    fn is(&self, identifier: Option<&str>, app_id: &str, title: &str) -> bool {
        match (self.identifier.as_deref(), identifier) {
            (Some(""), _) => false,
            (Some(own), Some(other)) => own == other,
            _ => self.app_id == app_id && self.title == title,
        }
    }

    fn preview_key(&self) -> String {
        format!("{}\0{}\0{}\0{}", self.space, self.key, self.app_id, self.title)
    }
}

/// Estilo del dock guardado en Ajustes. Cambia la disposición de las capas,
/// así que se aplica al iniciar la sesión.
fn dock_mode(id: &str) -> DockMode {
    match id {
        "barra" => DockMode::FullBar,
        "lateral" => DockMode::Lateral,
        _ => DockMode::Floating,
    }
}

/// Avisa cuando Ajustes guarda las preferencias o cambia el teclado activo, y
/// cuando el compositor anota una tecla (`cairn-keys`) o una copia nueva, para
/// atenderlo sin esperar al siguiente segundo.
fn watch_preferences() -> Option<std::os::fd::OwnedFd> {
    use rustix::fs::inotify::{CreateFlags, WatchFlags, add_watch, init};
    let watch = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).ok()?;
    let files = [crate::preferences::path(), crate::keyboards::active_path(), crate::hotkeys::path()];
    let dirs = files.into_iter().flatten().filter_map(|f| f.parent().map(|d| d.to_path_buf()));
    for dir in dirs.chain(crate::clipboard::spool_dir()) {
        let _ = std::fs::create_dir_all(&dir);
        if let Err(error) = add_watch(&watch, &dir, WatchFlags::MOVED_TO | WatchFlags::CLOSE_WRITE) {
            eprintln!("cairn-shell: {}: {error}", dir.display());
        }
    }
    Some(watch)
}

/// Existe mientras está activo «No molestar»: sobrevive a cerrar la sesión.
fn do_not_disturb_path() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".local/state/cairn/do-not-disturb"))
}

fn save_do_not_disturb(on: bool) {
    let Some(path) = do_not_disturb_path() else { return };
    let result = if on { std::fs::write(&path, "") } else { std::fs::remove_file(&path) };
    if let Err(e) = result {
        eprintln!("{{\"shell\":\"do-not-disturb\",\"error\":{:?}}}", e.to_string());
    }
}

/// Última vez que la Terminal pidió su menú.
fn terminal_menu_stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(crate::terminal::menu_path()?).ok()?.modified().ok()
}

/// Última vez que se pidió el buscador con el teclado.
fn launcher_stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(crate::launcher::request_path()?).ok()?.modified().ok()
}

/// Última vez que el compositor pidió el menú de energía (botón de encendido).
fn power_menu_stamp() -> Option<std::time::SystemTime> {
    let path = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-power-menu");
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Petición al canal privado del compositor.
pub(crate) fn compositor_request(request: &str) -> Option<String> {
    use std::io::{Read, Write};
    let path = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-workspaces.sock");
    let mut stream = std::os::unix::net::UnixStream::connect(path).ok()?;
    // Si el compositor no contesta, el escritorio sigue.
    let timeout = Some(std::time::Duration::from_millis(300));
    stream.set_read_timeout(timeout).ok()?;
    stream.set_write_timeout(timeout).ok()?;
    stream.write_all(format!("{request}\n").as_bytes()).ok()?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    Some(response)
}

/// Hora y fecha para la isla, con el formato elegido en Ajustes.
pub fn local_clock() -> (String, String) {
    let h24 = crate::preferences::cached().1.is_none_or(|p| p.clock_24h);
    crate::clock::strings(crate::clock::local_time(), h24)
}

impl App {
    fn output(&self) -> (f32, f32) {
        let w = &self.surfaces[Kind::Wallpaper as usize];
        (w.width as f32, w.height as f32)
    }

    fn origin(&self, kind: Kind) -> (f32, f32) {
        let (_ow, oh) = self.output();
        match kind {
            Kind::Wallpaper | Kind::Launcher | Kind::Menu | Kind::Ghost => (0.0, 0.0),
            // Empieza bajo la franja de las islas y llega al borde inferior.
            Kind::Dock if self.shell.dock.mode == DockMode::Lateral => {
                (0.0, oh - self.surfaces[Kind::Dock as usize].height as f32)
            }
            Kind::Dock => (0.0, oh - DOCK_SURFACE_H as f32),
            Kind::Island => (0.0, 0.0),
            Kind::Previews => {
                let margin = self.surfaces[Kind::Previews as usize].margin as f32;
                (0.0, oh - margin - PREVIEWS_SURFACE_H as f32)
            }
        }
    }

    /// Dibuja la superficie y devuelve su región de entrada y su vidrio
    /// (rectángulo y radio), ambos en coordenadas de la superficie.
    fn paint(&mut self, kind: Kind, canvas: &mut Canvas) -> (Option<Rect>, Option<(Rect, f32)>) {
        let (ow, oh) = self.room(kind);
        let (ox, oy) = self.origin(kind);
        match kind {
            Kind::Wallpaper => {
                crate::wallpaper::desktop(canvas);
                (None, None)
            }
            Kind::Previews => {
                let Some(panel) = &self.previews else {
                    self.preview_hits.clear();
                    return (Some(Rect::new(0.0, 0.0, 0.0, 0.0)), None);
                };
                let (rect, hits) = crate::previews::draw(canvas, panel, self.text.as_mut());
                self.preview_hits = hits;
                (Some(rect), Some((rect, 16.0)))
            }
            Kind::Launcher => {
                if let Some(switcher) = &mut self.switcher {
                    let accent = self.shell.theme.accent.into();
                    crate::switcher::draw(canvas, switcher, accent, self.text.as_mut());
                    // Teclado desde el compositor; el ratón también elige o cierra.
                    return (Some(Rect::new(0.0, 0.0, ow, oh)), None);
                }
                if let Some(snip) = &self.snip {
                    let accent = self.shell.theme.accent.into();
                    snip.draw(canvas, accent, self.text.as_mut());
                    return (Some(Rect::new(0.0, 0.0, ow, oh)), None);
                }
                if self.overview.visible() {
                    let accent = self.shell.theme.accent.into();
                    crate::window_overview::draw(canvas, &mut self.overview, accent, self.text.as_mut());
                    let input = if self.overview.open { Rect::new(0.0, 0.0, ow, oh) } else { Rect::new(0.0, 0.0, 0.0, 0.0) };
                    return (Some(input), None);
                }
                if self.quick.visible() {
                    let glass = self.draw_quick_panel(canvas, (ow, oh));
                    let input = if self.quick.open.is_some() { Rect::new(0.0, 0.0, ow, oh) } else { Rect::new(0.0, 0.0, 0.0, 0.0) };
                    return (Some(input), Some(glass));
                }
                if self.panel.visible() {
                    let glass = self.draw_spaces_panel(canvas, ow, oh);
                    // Mientras se cierra no captura clics.
                    let input = if self.panel.open { Rect::new(0.0, 0.0, ow, oh) } else { Rect::new(0.0, 0.0, 0.0, 0.0) };
                    return (Some(input), Some(glass));
                }
                let nothing = Rect::new(0.0, 0.0, 0.0, 0.0);
                if !self.launcher.visible() {
                    self.launcher_hits.clear();
                    return (Some(nothing), None);
                }
                let faded = self.surfaces[Kind::Launcher as usize].alpha.is_some();
                let place = self.launcher_place();
                let drawn = crate::launcher::draw(
                    canvas,
                    &mut self.launcher,
                    &self.catalog,
                    &self.shell.theme,
                    &place,
                    faded,
                    self.text.as_mut(),
                );
                self.launcher_hits = drawn.hits;
                let input = if self.launcher.open { Rect::new(0.0, 0.0, ow, oh) } else { nothing };
                // Sin fundido del compositor el vidrio no acompaña al cerrarse.
                let glass = (faded || self.launcher.open).then_some(drawn.glass);
                (Some(input), glass)
            }
            Kind::Ghost => {
                let nothing = Some(Rect::new(0.0, 0.0, 0.0, 0.0));
                let Some(ghost) = &self.ghost else { return (nothing, None) };
                let tip = self.shell.dock.drag.as_ref().filter(|_| ghost.held()).and_then(|drag| {
                    let pinned = self.shell.dock.items.iter().any(|i| i.id == drag.id && i.pinned);
                    match (drag.external, drag.remove, pinned) {
                        (false, true, true) => Some(tr("Quitar del Dock")),
                        (true, false, false) => Some(tr("Añadir al Dock")),
                        _ => None,
                    }
                });
                desktop_render::draw_ghost(
                    canvas,
                    &self.shell.theme,
                    (&ghost.id, &ghost.label),
                    (ghost.size(), ghost.alpha()),
                    tip,
                    self.text.as_mut(),
                );
                (nothing, None)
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
                    // Tras un tabulador, el atajo, a la derecha y atenuado.
                    let (label, shortcut) = label.split_once('\t').unwrap_or((label, ""));
                    let style = |size_px, color: crate::paint::Color| desktop_render::TextStyle {
                        size_px,
                        weight: 500.0,
                        display: false,
                        color: color.into(),
                    };
                    self.text.draw(canvas, row.x + 10.0, row.y + 23.0, label, style(14.0, self.shell.theme.text.into()));
                    if !shortcut.is_empty() {
                        let hint = style(12.0, self.shell.theme.muted.into());
                        let w = self.text.measure(shortcut, hint);
                        self.text.draw(canvas, row.x + row.w - 10.0 - w, row.y + 22.0, shortcut, hint);
                    }
                }
                // El primer clic fuera descarta el menú sin pulsar otra superficie.
                (Some(Rect::new(0.0, 0.0, ow, oh)), None)
            }
            Kind::Dock if self.hide[0] >= 0.999 => (Some(Rect::new(0.0, 0.0, 0.0, 0.0)), None),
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
                let dock = &self.shell.dock;
                let grow = if dock.magnify { dock.max_icon_px - dock.base_icon_px } else { 0.0 };
                let radius = if dock.mode == DockMode::FullBar {
                    self.bar_hits = desktop_render::draw_bar_ends(
                        canvas,
                        &self.shell.theme,
                        r,
                        &format!("{} {}", self.clock.1, self.clock.0),
                        self.shell.island.unread,
                        (self.workspaces.len(), self.workspaces.iter().position(|s| s.active).unwrap_or(0)),
                        &self.status.privacy.active(),
                        self.text.as_mut(),
                    );
                    0.0
                } else {
                    self.bar_hits.clear();
                    cairn_theme::surfaces::RADII.popover_px
                };
                let input = if dock.mode == DockMode::Lateral {
                    Rect::new(r.x, r.y, r.w + grow, r.h)
                } else {
                    Rect::new(r.x, r.y - grow, r.w, r.h + grow)
                };
                if self.hide[0] > 0.0 {
                    fade(canvas, 1.0 - self.hide[0]);
                    return (Some(input), None);
                }
                (
                    Some(input),
                    Some((r, radius)),
                )
            }
            Kind::Island => {
                let [_, bar_hide, island_hide] = self.hide;
                let full_bar = self.shell.dock.mode == DockMode::FullBar;
                // Con la barra completa no hay islas arriba; la central solo
                // sale con un aviso, abierta o mientras se recoge.
                let island = &self.shell.island;
                let resting = (island.height.value - crate::island::ISLAND_CLOSED_HEIGHT).abs() < 0.5;
                if full_bar && !island.is_open() && !island.flashing() && island.shown_player().is_none() && resting {
                    self.island_hits.clear();
                    return (Some(Rect::new(0.0, 0.0, 0.0, 0.0)), None);
                }
                if bar_hide < 0.999 && !full_bar {
                    if bar_hide > 0.0 {
                        let mut layer = Canvas::new(canvas.width, canvas.height);
                        self.draw_topbar(&mut layer, ow);
                        fade(&mut layer, 1.0 - bar_hide);
                        canvas.draw_canvas(&layer, 0, 0);
                    } else {
                        self.draw_topbar(canvas, ow);
                    }
                }
                if island_hide >= 0.999 {
                    self.island_hits.clear();
                    return (Some(Rect::new(0.0, 0.0, 0.0, 0.0)), None);
                }
                let clock = (self.clock.0.clone(), self.clock.1.clone());
                let mut layer = (island_hide > 0.0).then(|| Canvas::new(canvas.width, canvas.height));
                let (rect, hits) = desktop_render::draw_island(
                    layer.as_mut().unwrap_or(canvas),
                    &self.shell.island,
                    &self.shell.theme,
                    ow,
                    ox,
                    (&clock.0, &clock.1),
                    self.text.as_mut(),
                );
                self.island_hits = hits;
                if let Some(mut layer) = layer {
                    fade(&mut layer, 1.0 - island_hide);
                    canvas.draw_canvas(&layer, 0, 0);
                    return (Some(rect), None);
                }
                (Some(rect), Some((rect, self.shell.island.radius.value)))
            }
        }
    }

    /// Nombre de la app y título de la ventana activa.
    fn active_window(&self) -> (String, String) {
        match self.toplevels.iter().find(|t| t.active && !t.minimized) {
            Some(window) => {
                let id = self.dock_id(&window.app_id);
                (crate::apps::label_for(&id, &self.catalog), window.title.clone())
            }
            None => ("Cairn".to_owned(), String::new()),
        }
    }

    /// Islas laterales de la barra; la central es la isla dinámica.
    fn draw_topbar(&mut self, canvas: &mut Canvas, ow: f32) {
        let (app, title) = self.active_window();
        let space_count = self.workspaces.len().max(1);
        let active_space = self.workspaces.iter().position(|s| s.active).unwrap_or(0);
        let sensors = self.status.privacy.active();
        let model = crate::topbar::TopbarModel {
            app: &app,
            title: &title,
            space_count,
            active_space,
            panel_open: self.panel.open,
            sensors: &sensors,
            low_battery: self.status.battery.is_some_and(|b| b.percent <= 15 && !b.charging && !b.full),
            update_available: !self.system_updates.is_empty(),
            battery: self.status.battery.map(|b| {
                let prefs = crate::preferences::cached().1.unwrap_or_default();
                crate::topbar::BatteryLook::new(b.percent, b.charging, b.full, &prefs.battery_shape, &prefs.battery_percent)
            }),
        };
        let center_w = self.shell.island.rect(ow).w;
        let reduced = self.shell.reduced_motion;
        self.topbar.sync(&model, ow, center_w, self.text.as_mut(), reduced);
        if let Some(b) = self.status.battery {
            self.topbar.set_battery(b.percent, b.charging, reduced);
        }
        let accent = self.shell.theme.accent.into();
        let battery_w = if self.status.battery.is_some() { 64. } else { 0. }; // el más ancho de los estilos
        let room = ((ow - center_w) * 0.5 - 174. - battery_w).max(0.);
        let count = self.indicators.items.len().min((room / 32.) as usize);
        self.topbar_layout = crate::topbar::draw_with_indicators(canvas, &self.topbar, &model, ow, accent, self.text.as_mut(), count);
        // Para las pruebas: dónde quedó el aviso de actualización.
        let update = self.topbar_layout.update.map(|r| [r.x.round(), r.y.round(), r.w.round(), r.h.round()]);
        if update != self.update_logged {
            self.update_logged = update;
            let rect = update.map_or("null".to_string(), |r| format!("[{},{},{},{}]", r[0], r[1], r[2], r[3]));
            eprintln!("{{\"shell\":\"update-slot\",\"rect\":{rect}}}");
        }
        for (item, slot) in self.indicators.items.iter().zip(&self.topbar_layout.indicators) {
            item.draw(canvas, *slot, &self.catalog);
        }
        self.indicators.preview(canvas, &self.topbar_layout.indicators, self.text.as_mut(), &self.shell.theme, reduced);
    }

    /// Centro de control, energía o privacidad; devuelve su vidrio.
    fn draw_quick_panel(&mut self, canvas: &mut Canvas, output: (f32, f32)) -> (Rect, f32) {
        let view = control_panel::View {
            status: &self.status,
            dark: self.shell.theme.dark,
            do_not_disturb: self.do_not_disturb,
            confirm: self.quick_confirm,
            reopen: self.shell_restore_enabled(),
            bluetooth: Some(&self.bluetooth_state.report),
            clipboard: Some((&self.clipboard, crate::clock::now_ms())),
        };
        let above = self.shell.dock.mode == DockMode::FullBar;
        let layout = control_panel::layout(self.quick.shown, &view, output, self.quick_icon, above);
        let glass = control_panel::draw(canvas, &layout, &self.quick, self.shell.theme.accent.into(), self.text.as_mut());
        if layout.panel == Panel::Clipboard {
            self.clipboard.scroll = layout.clip_start;
        }
        self.quick_layout = Some(layout);
        glass
    }

    /// Panel de escritorios; devuelve su vidrio (rectángulo y radio).
    fn draw_spaces_panel(&mut self, canvas: &mut Canvas, width: f32, height: f32) -> (Rect, f32) {
        use crate::spaces_panel as sp;
        let active_id = self.active_space();
        self.panel_rows = self
            .window_spaces
            .iter()
            .filter(|w| Some(&w.space) == active_id.as_ref())
            .cloned()
            .collect();
        let mut layout = sp::layout(
            (width, height),
            self.topbar_layout.switcher,
            self.workspaces.len().max(1),
            self.panel_rows.len(),
        );
        if self.shell.dock.mode == DockMode::FullBar {
            layout.rect.y = height - crate::dock::BAR_H - layout.rect.h - 8.;
            layout.anchor = (40., height - crate::dock::BAR_H * 0.5);
        }
        let thumb = layout.thumbs[0];
        let size = (thumb.w as usize, thumb.h as usize);
        let wall = match self.mini_wallpaper.take() {
            Some(c) if (c.width, c.height) == size => c,
            _ => {
                let mut c = Canvas::new(size.0.max(1), size.1.max(1));
                crate::wallpaper::draw(&mut c, &crate::preferences::cached().1.unwrap_or_default().wallpaper);
                c
            }
        };
        let ids: Vec<String> = self.window_spaces.iter().map(|w| self.dock_id(&w.app_id)).collect();
        let row_ids: Vec<String> = self.panel_rows.iter().map(|w| self.dock_id(&w.app_id)).collect();
        let row_names: Vec<String> =
            row_ids.iter().map(|id| crate::apps::label_for(id, &self.catalog)).collect();
        let names: Vec<String> =
            self.workspaces.iter().map(|s| crate::spaces::display_name(&s.name)).collect();
        let active_name = self
            .workspaces
            .iter()
            .find(|s| s.active)
            .map_or_else(|| crate::spaces::display_name("Escritorio 1"), |s| crate::spaces::display_name(&s.name));
        let spaces = if self.workspaces.is_empty() {
            vec![sp::PanelSpace { name: &active_name, active: true, windows: Vec::new() }]
        } else {
            self.workspaces
                .iter()
                .zip(&names)
                .map(|(space, name)| sp::PanelSpace {
                    name,
                    active: space.active,
                    windows: self
                        .window_spaces
                        .iter()
                        .zip(&ids)
                        .filter(|(w, _)| w.space == space.id)
                        .map(|(w, id)| sp::ThumbWindow {
                            rect: Rect::new(w.x as f32, w.y as f32, w.width as f32, w.height as f32),
                            image: self.workspace_previews.get(&w.preview_key()),
                            app: id,
                        })
                        .collect(),
                })
                .collect()
        };
        let rows = self
            .panel_rows
            .iter()
            .zip(row_ids.iter().zip(&row_names))
            .map(|(w, (id, name))| sp::PanelRow { id, name, title: &w.title })
            .collect();
        let model = sp::PanelModel { output: (width, height), spaces, rows, active_name: &active_name };
        let accent = self.shell.theme.accent.into();
        let glass = sp::draw(canvas, &layout, &model, &self.panel, accent, &wall, self.text.as_mut());
        drop(model);
        self.mini_wallpaper = Some(wall);
        self.panel_layout = Some(layout);
        glass
    }

    /// Algo distinto del lanzador ocupa su capa.
    fn overlay_visible(&self) -> bool {
        self.panel.visible() || self.quick.visible() || self.overview.visible() || self.snip.is_some() || self.switcher.is_some()
    }

    fn launcher_layer_visible(&self) -> bool {
        self.overlay_visible() || self.launcher.visible()
    }

    /// Las capas cerradas no necesitan reservar una pantalla transparente.
    fn render_size(&self, kind: Kind) -> (u32, u32) {
        let hidden = match kind {
            Kind::Launcher => !self.launcher_layer_visible(),
            Kind::Ghost => self.ghost.is_none(),
            Kind::Menu => self.menu.is_none(),
            Kind::Previews => self.previews.is_none(),
            _ => false,
        };
        if hidden { (1, 1) } else {
            let s = &self.surfaces[kind as usize];
            (s.width, s.height)
        }
    }

    /// Dibuja y confirma las superficies pendientes que no esperan un cuadro.
    fn redraw(&mut self, qh: &QueueHandle<Self>) {
        if self.surfaces[Kind::Wallpaper as usize].width == 0 {
            return;
        }
        for kind in KINDS {
            let index = kind as usize;
            let s = &self.surfaces[index];
            if !s.configured || !s.dirty || s.frame_pending || s.width == 0 || s.height == 0 {
                continue;
            }
            let (w, h) = self.render_size(kind);
            if kind == Kind::Dock && !dock_size_matches(self.shell.dock.mode, (w, h)) {
                continue; // Falta el `configure` del estilo actual.
            }
            // Sin búfer libre no se pinta: se reintenta cuando el compositor lo suelte.
            let Some(slot) = self.acquire_buffer(index, w, h, qh) else {
                continue;
            };
            let mut canvas =
                Canvas::recycled(std::mem::take(&mut self.scratch), w as usize, h as usize);
            let (mut input, center_glass) = self.paint(kind, &mut canvas);
            let mut input_rects = Vec::new();
            let immersive = self.immersive();
            let auto = self.autohide_active() || self.hide.iter().any(|v| *v > 0.0);
            let glass = if kind == Kind::Island {
                let bar = &self.topbar_layout;
                let radius = crate::topbar::BAR_H * 0.5;
                let zero = Rect::new(0.0, 0.0, 0.0, 0.0);
                let island_input = input.unwrap_or(zero);
                // Solo las islas reciben el puntero: entre ellas pasa a las ventanas.
                // Ocultas, una franja en el borde superior las vuelve a mostrar.
                input_rects = vec![island_input];
                let mut shapes: Vec<(Rect, f32)> = center_glass.into_iter().collect();
                if self.hide[1] < 0.999 && self.shell.dock.mode != DockMode::FullBar {
                    input_rects.extend([bar.left, bar.right]);
                    if let Some(r)=self.indicators.preview.region { input_rects.push(r); }
                    if self.hide[1] == 0.0 {
                        shapes.extend([(bar.left, radius), (bar.right, radius)]);
                    }
                }
                if auto && !immersive {
                    input_rects.push(Rect::new(0.0, 0.0, w as f32, EDGE_PX));
                }
                input = None;
                Some(shapes)
            } else if kind == Kind::Dock && immersive {
                input_rects = vec![Rect::new(0.0, 0.0, 0.0, 0.0)];
                input = None;
                None
            } else if kind == Kind::Dock && auto {
                // Franja inferior: al llegar al borde, el dock vuelve a salir.
                input_rects = vec![if self.shell.dock.mode == DockMode::Lateral {
                    Rect::new(0.0, 0.0, EDGE_PX, h as f32)
                } else {
                    Rect::new(0.0, h as f32 - EDGE_PX, w as f32, EDGE_PX)
                }];
                if let Some(rect) = input.take()
                    && rect.w > 0.0
                {
                    input_rects.push(rect);
                }
                center_glass.map(|shape| vec![shape])
            } else {
                center_glass.map(|shape| vec![shape])
            };
            let launcher_alone = !self.overlay_visible() && self.launcher.visible();
            let s = &mut self.surfaces[index];
            if kind == Kind::Previews {
                // Junto al icono, fuera de lo que ocupan los iconos magnificados.
                if let Some(margin) = self.previews.as_ref().map(|p| p.margin)
                    && s.margin != margin
                {
                    s._layer.set_margin(0, 0, margin, 0);
                    s.margin = margin;
                }
            }
            if kind == Kind::Ghost
                && let Some(ghost) = &self.ghost
            {
                let ((x, y), (cx, cy)) = (ghost.center(), desktop_render::GHOST_CENTER);
                s._layer.set_margin((y - cy).round() as i32, 0, 0, (x - cx).round() as i32);
            }
            if kind == Kind::Launcher {
                // Los demás paneles de esta superficie hacen su propio fundido.
                let own = launcher_alone;
                let opacity = match &self.switcher {
                    Some(switcher) => switcher.appear.value.clamp(0.0, 1.0),
                    None if own => self.launcher.opacity(),
                    None => 1.0,
                };
                if let Some(alpha) = &s.alpha
                    && s.opacity != opacity
                {
                    alpha.set_multiplier((opacity as f64 * u32::MAX as f64) as u32);
                    s.opacity = opacity;
                }
                s._layer
                    .set_keyboard_interactivity(if self.launcher.open || self.panel.open || self.quick.open.is_some() || self.overview.open || self.snip.is_some() || self.switcher.is_some() {
                        zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive
                    } else {
                        zwlr_layer_surface_v1::KeyboardInteractivity::None
                    });
            }
            if kind == Kind::Menu {
                s._layer.set_keyboard_interactivity(if self.menu.is_some() {
                    zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive
                } else {
                    zwlr_layer_surface_v1::KeyboardInteractivity::None
                });
            }
            canvas.write_argb8888(&mut s.buffers[slot].map);
            self.scratch = canvas.data;
            // Solo se anuncia lo que cambió: el compositor no recompone el resto.
            let damage = match s.shown {
                Some(last) if last != slot && last < s.buffers.len() => {
                    let (old, new) = (&s.buffers[last], &s.buffers[slot]);
                    if (old.width, old.height) == (w, h) {
                        crate::paint::changed_rects(&old.map, &new.map, w as usize)
                    } else {
                        vec![[0, 0, w as i32, h as i32]]
                    }
                }
                _ => vec![[0, 0, w as i32, h as i32]],
            };
            s.shown = Some(slot);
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
                s.input_rects.clear();
            }
            if !input_rects.is_empty() && s.input_rects != input_rects {
                let region = self.compositor.create_region(qh, ());
                for r in input_rects.iter().filter(|r| r.w > 0.0 && r.h > 0.0) {
                    region.add(r.x.floor() as i32, r.y.floor() as i32, r.w.ceil() as i32 + 1, r.h.ceil() as i32 + 1);
                }
                s.surface.set_input_region(Some(&region));
                region.destroy();
                s.input_rects = input_rects;
                s.input = None;
            }
            if let (Some(effect), Some(glass)) = (&s.effect, &glass)
                && s.glass.as_ref() != Some(glass)
            {
                let region = self.compositor.create_region(qh, ());
                for (shape, radius) in glass {
                    for (x, y, w, h) in crate::paint::rounded_bands(*shape, *radius) {
                        region.add(x, y, w, h);
                    }
                }
                effect.set_blur_region(Some(&region));
                region.destroy();
                s.glass = Some(glass.clone());
            } else if let (Some(effect), None) = (&s.effect, &glass)
                && s.glass.is_some()
            {
                // Sin vidrio: región vacía.
                let region = self.compositor.create_region(qh, ());
                effect.set_blur_region(Some(&region));
                region.destroy();
                s.glass = None;
            }
            s.surface.attach(Some(&s.buffers[slot].buffer), 0, 0);
            for [x, y, w, h] in damage {
                s.surface.damage_buffer(x, y, w, h);
            }
            s.surface.frame(qh, kind);
            s.frame_pending = true;
            s.dirty = false;
            s.surface.commit();
        }
        // Un lienzo de pantalla completa no se guarda si nadie lo está animando.
        if !self.launcher_layer_visible() {
            let (w, h) = self.output();
            self.reclaim_heap |= self.scratch.capacity() >= (w * h) as usize;
            self.scratch = Vec::new();
        }
        if self.reclaim_heap && !self.animating && !self.launcher_layer_visible() && self.menu.is_none()
        {
            // Devolver a Linux las páginas que el asignador dejó libres al
            // cerrar un panel; no se descartan cachés ni búferes vivos.
            #[cfg(target_env = "gnu")]
            unsafe {
                unsafe extern "C" { fn malloc_trim(pad: usize) -> i32; }
                malloc_trim(0);
            }
            self.reclaim_heap = false;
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
        let kept = s.buffers.len();
        s.buffers.retain(|b| {
            let keep = b.busy || (b.width == w && b.height == h);
            if !keep {
                b.buffer.destroy();
            }
            keep
        });
        if s.buffers.len() != kept {
            // Cambian las posiciones: el siguiente cuadro se anuncia entero.
            s.shown = None;
        }
        if let Some(i) = s
            .buffers
            .iter()
            .position(|b| !b.busy && b.width == w && b.height == h)
        {
            return Some(i);
        }
        // Los de otro tamaño que aún retiene el compositor no cuentan: se
        // destruyen en cuanto los suelta.
        if s.buffers.iter().filter(|b| b.width == w && b.height == h).count() >= 3 {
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
            index,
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

    /// Posición del puntero en coordenadas de la salida.
    fn pointer_in_output(&self, kind: Kind) -> (f32, f32) {
        let (ox, oy) = self.origin(kind);
        (self.pointer.0 as f32 + ox, self.pointer.1 as f32 + oy)
    }

    /// Pulsación en el dock: marca el icono; al soltar se abre o se suelta el arrastre.
    fn dock_press_start(&mut self) {
        self.close_previews();
        let (px, py) = (self.pointer.0 as f32, self.pointer.1 as f32);
        if let Some((_, hit)) =
            self.bar_hits.iter().find(|(r, _)| px >= r.x && px < r.x + r.w && py >= r.y && py < r.y + r.h).copied()
        {
            eprintln!("{{\"shell\":\"bar\",\"hit\":\"{hit:?}\"}}");
            match hit {
                desktop_render::BarHit::Spaces => self.set_spaces_panel(!self.panel.open),
                desktop_render::BarHit::Control => self.toggle_quick(Panel::Control),
                desktop_render::BarHit::Power => self.toggle_quick(Panel::Power),
                desktop_render::BarHit::Privacy => self.toggle_quick(Panel::Privacy),
                desktop_render::BarHit::Clock => {
                    if self.shell.island.is_open() {
                        self.close_island();
                    } else {
                        self.open_island();
                    }
                }
            }
            return;
        }
        let (x, y) = self.pointer_in_output(Kind::Dock);
        let axis = self.shell.dock.axis(self.output(), x, y);
        let Some(index) = self.shell.dock.item_at(axis) else {
            return;
        };
        if self.shell.dock.set_pressed(Some(index)) {
            self.surfaces[Kind::Dock as usize].dirty = true;
        }
        self.dock_press = Some((index, (x, y)));
    }

    /// Movimiento con el botón pulsado: pasado el umbral empieza el arrastre.
    fn dock_press_motion(&mut self) -> bool {
        let Some((index, start)) = self.dock_press else {
            return false;
        };
        let (x, y) = self.pointer_in_output(Kind::Dock);
        let output = self.output();
        if self.shell.dock.drag.is_none() {
            let moved = ((x - start.0).powi(2) + (y - start.1).powi(2)).sqrt();
            let from = self.shell.dock.icon_rect(output, index);
            if moved < crate::dock::DRAG_THRESHOLD || !self.shell.dock.begin_drag(index, start) {
                return moved >= crate::dock::DRAG_THRESHOLD;
            }
            let drag = self.shell.dock.drag.as_ref().expect("arrastre recién empezado");
            eprintln!("{{\"shell\":\"dock-drag\",\"app\":{:?}}}", drag.id);
            let (base, reduced) = (self.shell.dock.base_icon_px, self.shell.reduced_motion);
            self.ghost = from.map(|from| Ghost::lift(&drag.id, &drag.label, from.into(), (x, y), base, reduced));
            self.ghost_home = None;
        }
        self.carry((x, y));
        true
    }

    /// El icono arrastrado sigue al puntero y el dock le abre sitio.
    fn carry(&mut self, pointer: (f32, f32)) {
        let output = self.output();
        if let Some(ghost) = &mut self.ghost {
            ghost.follow(pointer);
        }
        self.surfaces[Kind::Ghost as usize].dirty = true;
        if self.shell.dock.drag_to(output, pointer) {
            self.surfaces[Kind::Dock as usize].dirty = true;
        }
    }

    /// Suelta el icono: cae en el dock, vuelve a la caja o desaparece.
    fn drop_icon(&mut self) {
        let reduced = self.shell.reduced_motion;
        let external = self.shell.dock.drag.as_ref().is_some_and(|d| d.external);
        let outcome = self.shell.dock.end_drag();
        eprintln!("{{\"shell\":\"dock-drop\",\"outcome\":{:?}}}", format!("{outcome:?}"));
        let home = self.ghost_home.filter(|_| self.launcher.open);
        let returns = external && outcome == crate::dock::DropOutcome::Cancelled;
        if let Some(ghost) = &mut self.ghost {
            match (home, returns) {
                (Some(home), true) => ghost.land(home, reduced),
                (None, true) => ghost.vanish(reduced),
                _ if matches!(outcome, crate::dock::DropOutcome::Removed(_)) => ghost.vanish(reduced),
                // Al dock: el sitio exacto se sigue en cada cuadro.
                _ => {}
            }
        }
        if !returns {
            self.launcher.lifted = None;
        }
        if let crate::dock::DropOutcome::Removed(id) = &outcome {
            let label = crate::apps::label_for(id, &self.catalog);
            self.shell.island.flash(trf("{} quitado del Dock", &[&label]), reduced);
            self.surfaces[Kind::Island as usize].dirty = true;
        }
        self.settle_ghost();
        self.shell.dock.set_pointer_axis(None, reduced);
        if outcome == crate::dock::DropOutcome::Cancelled {
            self.update_running_apps();
        } else {
            self.dock_changed();
        }
        for kind in [Kind::Dock, Kind::Launcher, Kind::Ghost] {
            self.surfaces[kind as usize].dirty = true;
        }
    }

    /// Lleva el icono soltado a su casilla del dock, aunque esta se mueva, y lo
    /// cambia por el de verdad al llegar.
    fn settle_ghost(&mut self) {
        let (output, reduced) = (self.output(), self.shell.reduced_motion);
        let target = self.shell.dock.landing.as_ref().map(|id| {
            self.shell.dock.index_of(id).and_then(|i| self.shell.dock.icon_rect(output, i))
        });
        match (&mut self.ghost, target) {
            (Some(ghost), Some(Some(rect))) => ghost.land(rect.into(), reduced),
            (_, Some(_)) => self.shell.dock.landing = None,
            _ => {}
        }
        if self.ghost.as_ref().is_some_and(Ghost::finished) {
            self.ghost = None;
            self.ghost_home = None;
            self.shell.dock.landing = None;
            if self.launcher.lifted.take().is_some() {
                self.launcher.refresh();
            }
            for kind in [Kind::Dock, Kind::Launcher, Kind::Ghost] {
                self.surfaces[kind as usize].dirty = true;
            }
        }
    }

    fn dock_release(&mut self) {
        // Abrir o activar algo desde el dock deja la vista de ventanas: lo
        // elegido tiene que quedar al frente, no detrás de las miniaturas.
        if self.overview.open && self.shell.dock.drag.is_none() {
            self.set_overview(false);
        }
        let Some((index, _)) = self.dock_press.take() else {
            return;
        };
        if self.shell.dock.drag.is_some() {
            self.drop_icon();
            return;
        }
        // Clic sin arrastre: abrir, activar o restaurar.
        if let Some(item) = self.shell.dock.items.get(index) {
            let id = item.id.clone();
            self.activate_or_launch(&id, false);
        }
    }

    /// Tras fijar o quitar: guardar, recolocar y redibujar dock y lanzador.
    fn dock_changed(&mut self) {
        self.save_dock();
        self.update_running_apps();
        self.surfaces[Kind::Dock as usize].dirty = true;
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    /// Aplica las fijadas guardadas en `~/.config/cairn/dock.conf`.
    fn load_dock(&mut self) {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        // Solo se fijan apps instaladas: las del sistema que aún no existen
        // (fotos, notas…) aparecen solas cuando se instale su entrada.
        let ids = crate::dock::load_pinned(std::path::Path::new(&home))
            .unwrap_or_else(|| self.shell.dock.pinned_ids());
        // El sistema no trae navegador: su sitio es para el que eligió la persona.
        let browser = crate::preferences::load().map(|p| p.browser).unwrap_or_default();
        let mut ids: Vec<String> = ids
            .into_iter()
            .map(|id| if id == "navegador" && !crate::launch::installed(&id) && !browser.is_empty() { browser.clone() } else { id })
            .collect();
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(id.clone()));
        let pinned: Vec<_> = ids
            .iter()
            .filter(|id| crate::launch::installed(id) && (crate::launch::desktop_id(id).is_some() || self.catalog.iter().any(|a| a.id == **id)))
            .map(|id| (id.clone(), crate::apps::label_for(id, &self.catalog)))
            .collect();
        self.shell.dock.set_pinned(&pinned);
        self.update_running_apps();
    }

    // ── Vistas previas ──────────────────────────────────────────────────────

    /// Ventanas (del shell) de la app del dock `id`, en orden de creación.
    fn windows_of(&self, id: &str) -> Vec<&Toplevel> {
        self.toplevels
            .iter()
            .filter(|t| !t.app_id.is_empty() && self.dock_id(&t.app_id) == id)
            .collect()
    }

    /// El puntero pasa por el icono `id` (o por ninguno) del dock.
    fn hover_previews(&mut self, id: Option<String>) {
        if self.shell.dock.drag.is_some() || self.dock_press.is_some() {
            return;
        }
        match id {
            Some(id) if !self.windows_of(&id).is_empty() => {
                self.preview_hide_at = None;
                if self.previews.as_ref().is_some_and(|p| p.app == id) {
                    return;
                }
                if self.previews.is_some() {
                    // Con el panel abierto se pasa de una app a otra sin esperar.
                    self.open_previews(&id);
                } else if self
                    .preview_hover
                    .as_ref()
                    .is_none_or(|(app, _)| *app != id)
                {
                    self.preview_hover = Some((id, Instant::now()));
                }
            }
            _ => {
                self.preview_hover = None;
                self.schedule_hide_previews();
            }
        }
    }

    fn schedule_hide_previews(&mut self) {
        if self.previews.is_some() && self.preview_hide_at.is_none() {
            let delay = std::time::Duration::from_secs_f32(crate::previews::HIDE_DELAY_SECS);
            self.preview_hide_at = Some(Instant::now() + delay);
        }
    }

    fn open_previews(&mut self, id: &str) {
        let Some(index) = self.shell.dock.index_of(id) else {
            return;
        };
        let output = self.output();
        let Some(icon) = self.shell.dock.icon_rect(output, index) else {
            return;
        };
        let items: Vec<_> = self
            .windows_of(id)
            .into_iter()
            .map(|t| crate::previews::WindowPreview {
                window: t.id,
                title: t.title.clone(),
                minimized: t.minimized,
                image: None,
            })
            .collect();
        if items.is_empty() {
            return;
        }
        self.close_previews();
        let windows: Vec<u64> = items.iter().map(|i| i.window).collect();
        eprintln!(
            "{{\"shell\":\"previews\",\"app\":{id:?},\"windows\":{}}}",
            items.len()
        );
        let dock = &mut self.shell.dock;
        // La vista previa ya lleva el nombre: la etiqueta del icono sobra.
        dock.hide_tip = true;
        self.surfaces[Kind::Dock as usize].dirty = true;
        let (side_x, margin) = if dock.mode == DockMode::Lateral {
            // A la derecha del icono, donde estaría su etiqueta.
            dock.hide_tip = true;
            self.surfaces[Kind::Dock as usize].dirty = true;
            let margin = crate::previews::side_margin(output.1, icon.y + icon.h * 0.5);
            (Some(dock.side_reach()), margin)
        } else {
            (None, crate::previews::surface_margin(if dock.mode == DockMode::FullBar { crate::dock::BAR_H + 8. } else { dock.reach() - crate::dock::TIP_SPACE }))
        };
        self.previews = Some(crate::previews::PreviewPanel {
            side_x,
            margin,
            app: id.to_string(),
            label: self.shell.dock.items[index].label.clone(),
            anchor_x: icon.x + icon.w * 0.5,
            items,
            hover: None,
        });
        self.surfaces[Kind::Previews as usize].dirty = true;
        for window in windows {
            self.start_capture(window);
        }
    }

    fn close_previews(&mut self) {
        self.preview_hover = None;
        self.preview_hide_at = None;
        if self.previews.take().is_some() {
            self.surfaces[Kind::Previews as usize].dirty = true;
            if std::mem::take(&mut self.shell.dock.hide_tip) {
                self.surfaces[Kind::Dock as usize].dirty = true;
            }
        }
        for key in self
            .captures
            .iter()
            .map(|j| j.key.clone())
            .collect::<Vec<_>>()
        {
            self.finish_capture(&key);
        }
    }

    fn preview_click(&mut self) {
        let (px, py) = (self.pointer.0 as f32, self.pointer.1 as f32);
        let Some(index) = self
            .preview_hits
            .iter()
            .find(|(r, _)| px >= r.x && px < r.x + r.w && py >= r.y && py < r.y + r.h)
            .map(|(_, i)| *i)
        else {
            return;
        };
        let Some(window) = self
            .previews
            .as_ref()
            .and_then(|p| p.items.get(index))
            .map(|i| i.window)
        else {
            return;
        };
        if let (Some(top), Some(seat)) =
            (self.toplevels.iter().find(|t| t.id == window), &self.seat)
            && let Some(handle) = &top.handle
        {
            handle.activate(seat);
            eprintln!(
                "{{\"shell\":\"preview-activate\",\"app\":{:?}}}",
                top.app_id
            );
        }
        self.close_previews();
    }

    /// Ventana `ext` de la ventana `window` del shell: las dos listas anuncian
    /// las ventanas en el mismo orden, así que se empareja la n-ésima con el
    /// mismo `app_id` y título de cada lista.
    fn ext_key(&self, window: u64) -> Option<String> {
        let top = self.toplevels.iter().find(|t| t.id == window)?;
        let same = |app_id: &str, title: &str| app_id == top.app_id && title == top.title;
        let nth = self
            .toplevels
            .iter()
            .filter(|t| same(&t.app_id, &t.title))
            .position(|t| t.id == window)?;
        self.ext_toplevels
            .iter()
            .filter(|e| !e.identifier.is_empty() && same(&e.app_id, &e.title))
            .nth(nth)
            .map(|e| e.identifier.clone())
    }

    /// Ventana del dock que corresponde a una de la lista del compositor.
    fn toplevel_of(&self, window: &WorkspaceWindow) -> Option<&Toplevel> {
        self.toplevels.iter().find(|t| window.is(self.ext_key(t.id).as_deref(), &t.app_id, &t.title))
    }

    fn start_capture(&mut self, window: u64) {
        self.start_capture_for(window, CaptureTarget::Dock);
    }

    fn start_capture_for(&mut self, window: u64, target: CaptureTarget) {
        if self.captures.iter().any(|job| job.window == window) {
            return;
        }
        let (Some(sources), Some(manager)) = (&self.capture_sources, &self.capture_manager) else {
            return;
        };
        let Some(key) = self.ext_key(window) else {
            return;
        };
        let Some(ext) = self.ext_toplevels.iter().find(|e| e.identifier == key) else {
            return;
        };
        let source = sources.create_source(&ext.handle, &self.qh, ());
        let session = manager.create_session(
            &source,
            capture_manager::Options::empty(),
            &self.qh,
            key.clone(),
        );
        self.captures.push(CaptureJob {
            key,
            window,
            target,
            source,
            session,
            frame: None,
            size: None,
            format: None,
            buffer: None,
        });
    }

    fn start_workspace_captures(&mut self) {
        let requests: Vec<_> = self
            .window_spaces
            .iter()
            .filter(|window| !self.workspace_previews.contains_key(&window.preview_key()))
            .filter_map(|window| {
                Some((self.toplevel_of(window)?.id, window.preview_key()))
            })
            .collect();
        for (window, key) in requests {
            self.start_capture_for(window, CaptureTarget::Workspace(key));
        }
    }

    /// Tras `done`: búfer `wl_shm` del tamaño anunciado y captura.
    fn request_frame(&mut self, key: &str) {
        let Some(job) = self.captures.iter_mut().find(|j| j.key == key) else {
            return;
        };
        let (Some((w, h)), Some(format)) = (job.size, job.format) else {
            return;
        };
        if job.frame.is_some() || w == 0 || h == 0 {
            return;
        }
        let stride = w * 4;
        let size = (stride * h) as usize;
        let Some(fd) =
            rustix::fs::memfd_create("cairn-preview", rustix::fs::MemfdFlags::CLOEXEC).ok()
        else {
            return;
        };
        if rustix::fs::ftruncate(&fd, size as u64).is_err() {
            return;
        }
        let file = std::fs::File::from(fd);
        // SAFETY: el archivo es un memfd propio recién creado de `size` bytes.
        let Ok(map) = (unsafe { MmapMut::map_mut(&file) }) else {
            return;
        };
        let pool = self
            .shm
            .create_pool(file.as_fd(), size as i32, &self.qh, ());
        let buffer = pool.create_buffer(0, w as i32, h as i32, stride as i32, format, &self.qh, ());
        pool.destroy();
        let frame = job.session.create_frame(&self.qh, key.to_string());
        frame.attach_buffer(&buffer);
        frame.damage_buffer(0, 0, w as i32, h as i32);
        frame.capture();
        job.frame = Some(frame);
        job.buffer = Some((buffer, map, stride));
    }

    /// Captura lista: miniatura para el panel.
    fn capture_ready(&mut self, key: &str) {
        let Some(job) = self.captures.iter().find(|j| j.key == key) else {
            return;
        };
        let (Some((w, h)), Some((_, map, stride))) = (job.size, &job.buffer) else {
            return;
        };
        let opaque = job.format == Some(wl_shm::Format::Xrgb8888);
        let thumb = if job.target == CaptureTarget::Overview {
            // Al tamaño en que se mostrará (una ventana sola ocupa hasta el
            // `MAX_SCALE` de la pantalla): más pequeña se vería borrosa.
            let (ow, oh) = self.room(Kind::Launcher);
            let scale = crate::window_overview::MAX_SCALE;
            crate::previews::thumbnail_within(map, w as usize, h as usize, *stride as usize, opaque, ow * scale, oh * scale)
        } else {
            crate::previews::thumbnail(map, w as usize, h as usize, *stride as usize, opaque)
        };
        let window = job.window;
        let target = job.target.clone();
        if let Some(thumb) = thumb {
            match target {
                CaptureTarget::Dock => {
                    if let Some(item) = self.previews.as_mut()
                        .and_then(|panel| panel.items.iter_mut().find(|item| item.window == window))
                    {
                        item.image = Some(thumb.clone());
                        self.surfaces[Kind::Previews as usize].dirty = true;
                    }
                    eprintln!(
                        "{{\"shell\":\"preview-captured\",\"w\":{w},\"h\":{h},\"thumb\":[{},{}]}}",
                        thumb.width, thumb.height
                    );
                }
                CaptureTarget::Switcher => {
                    if self.switcher.as_mut().is_some_and(|s| s.set_image(window, thumb)) {
                        self.surfaces[Kind::Launcher as usize].dirty = true;
                    }
                }
                CaptureTarget::Overview => {
                    if self.overview.set_image(window, thumb) {
                        self.surfaces[Kind::Launcher as usize].dirty = true;
                    }
                }
                CaptureTarget::Workspace(key) => {
                    self.workspace_previews.insert(key, thumb);
                    if self.panel.visible() {
                        self.surfaces[Kind::Launcher as usize].dirty = true;
                    }
                }
            }
        }
        self.finish_capture(key);
    }

    fn finish_capture(&mut self, key: &str) {
        let Some(index) = self.captures.iter().position(|j| j.key == key) else {
            return;
        };
        let job = self.captures.remove(index);
        if let Some(frame) = job.frame {
            frame.destroy();
        }
        job.session.destroy();
        job.source.destroy();
        if let Some((buffer, _, _)) = job.buffer {
            buffer.destroy();
        }
    }

    fn save_dock(&self) {
        if let Some(home) = std::env::var_os("HOME") {
            let ids = self.shell.dock.pinned_ids();
            match crate::dock::save_pinned(std::path::Path::new(&home), &ids) {
                Ok(()) => eprintln!("{{\"shell\":\"dock-saved\",\"pinned\":{ids:?}}}"),
                Err(error) => {
                    eprintln!(
                        "{{\"shell\":\"dock-save\",\"error\":{:?}}}",
                        error.to_string()
                    )
                }
            }
        }
    }

    fn dock_id(&self, app_id: &str) -> String {
        let named = |t: &Toplevel| crate::games::by_title(app_id, &t.title, &self.catalog);
        if let Some(game) = self.toplevels.iter().filter(|t| t.app_id == app_id).find_map(named) {
            return game;
        }
        crate::apps::dock_id_for(app_id, &self.catalog)
    }

    /// Sitio del dock en la salida, para que la caja salga junto a él.
    fn launcher_place(&self) -> crate::launcher::Place {
        if self.lent(Kind::Launcher).is_some() {
            // En otra pantalla no hay dock: sale abajo, centrada.
            let (w, h) = self.room(Kind::Launcher);
            return crate::launcher::Place { dock: Rect::new(w * 0.5, h, 0.0, 0.0), mode: DockMode::Floating, button: (w * 0.5, h) };
        }
        let (output, dock) = (self.output(), &self.shell.dock);
        let button = dock
            .index_of(crate::dock::LAUNCHER_ID)
            .and_then(|i| dock.icon_rect(output, i))
            .map_or((output.0 * 0.5, output.1), |r| (r.x + r.w * 0.5, r.y + r.h * 0.5));
        crate::launcher::Place { dock: dock.container_rect(output.0, output.1).into(), mode: dock.mode, button }
    }

    fn toggle_launcher(&mut self) {
        if self.launcher.open { self.close_launcher() } else { self.open_launcher(self.launcher_view) }
    }

    fn close_launcher(&mut self) {
        self.launcher.close(self.shell.reduced_motion);
        self.launcher_press = None;
        eprintln!("{{\"shell\":\"launcher\",\"open\":false}}");
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    /// Vuelve a leer las apps y los juegos. Con la caja abierta, sus índices
    /// son los de la lista nueva.
    fn load_catalog(&mut self) {
        self.catalog = crate::games::catalog();
        crate::app_icons::register_catalog(&self.catalog);
        crate::app_icons::warm();
        if self.launcher.visible() {
            self.launcher.press(None);
            self.launcher_press = None;
            self.launcher.reload(&self.catalog);
            // Los sitios del dibujo de antes ya no valen.
            self.launcher_hits.retain(|(_, hit)| !matches!(hit, crate::launcher::LauncherHit::App(_)));
            self.surfaces[Kind::Launcher as usize].dirty = true;
        }
    }

    /// Poco después de entrar, dibuja una vez la caja de apps sin enseñarla: deja abiertos los
    /// iconos y preparadas las letras, que si no se cargan al abrirla y la animación arranca a
    /// tirones.
    fn rehearse(&mut self) {
        if self.rehearse_at.is_none_or(|at| Instant::now() < at) || self.launcher_layer_visible() {
            return;
        }
        self.rehearse_at = None;
        let at = Instant::now();
        let (ow, oh) = self.output();
        let place = self.launcher_place();
        let mut state = crate::launcher::LauncherState::default();
        state.icon = self.launcher.icon;
        state.open(self.launcher_view, &self.catalog, true);
        crate::launcher::draw(&mut Canvas::new(ow as usize, oh as usize), &mut state, &self.catalog, &self.shell.theme, &place, true, self.text.as_mut());
        crate::window_overview::rehearse(self.text.as_mut());
        eprintln!("{{\"shell\":\"rehearsed\",\"ms\":{:.1}}}", at.elapsed().as_secs_f64() * 1000.0);
    }

    /// Si lo que se desplaza va para la caja de apps: abierta, también cuando el puntero sigue
    /// en el dock, donde se queda al abrirla.
    fn over_launcher(&self) -> bool {
        self.launcher.open && !self.overlay_visible() && matches!(self.pointer_on, Some(Kind::Launcher | Kind::Dock))
    }

    fn open_launcher(&mut self, view: crate::launcher::View) {
        self.lend(Kind::Launcher, self.here());
        self.load_catalog();
        // Un juego recién instalado sale la próxima vez: buscarlo puede despertar un disco.
        crate::games::refresh(false);
        self.launcher.pictures.get_or_insert_with(|| std::rc::Rc::new(crate::games::shelf::Covers::default()));
        self.launcher.open(view, &self.catalog, self.shell.reduced_motion);
        self.close_island();
        self.close_previews();
        self.set_spaces_panel(false);
        self.set_quick(None);
        eprintln!("{{\"shell\":\"launcher\",\"open\":true,\"view\":\"{view:?}\",\"apps\":{}}}", self.catalog.len());
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    /// Super + Espacio: el compositor lo avisa tocando un archivo.
    fn launcher_request(&mut self) {
        let stamp = launcher_stamp();
        if stamp == self.launcher_stamp {
            return;
        }
        self.launcher_stamp = stamp;
        if self.launcher.open { self.close_launcher() } else { self.open_launcher(crate::launcher::View::Search) }
    }

    fn drain_bluetooth(&mut self) {
        let mut changed = false;
        while let Ok(update) = self.bluetooth.updates.try_recv() {
            let before = self.bluetooth_state.report.clone();
            self.bluetooth_state.receive(update);
            changed |= before != self.bluetooth_state.report;
        }
        if changed && self.quick.visible() {
            self.surfaces[Kind::Launcher as usize].dirty = true;
        }
    }

    /// Lo que vio el servicio de actualizaciones del sistema. Al aparecer una
    /// versión nueva sale el aviso en la barra y la isla lo cuenta una vez.
    fn system_updates(&mut self) {
        if self.system_updates_read.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(10)) {
            return;
        }
        self.system_updates_read = Some(Instant::now());
        let now = crate::settings::update::published_offer().unwrap_or_default();
        if now == self.system_updates {
            return;
        }
        let new = self.system_updates.is_empty() && !now.is_empty();
        eprintln!("{{\"shell\":\"system-updates\",\"newer\":{}}}", now.len());
        self.system_updates = now;
        if new {
            self.shell.island.flash(tr("Hay una versión nueva de CairnOS").to_string(), self.shell.reduced_motion);
        }
        self.surfaces[Kind::Island as usize].dirty = true;
    }

    /// Teclas especiales: el cambio se pide con los controles del panel rápido y
    /// se enseña en la isla.
    /// Botón central del mando, pulsado o mantenido: lo atiende la consola si ya está y, si no, se abre.
    fn call_console(&mut self, held: bool) {
        use std::io::Write;
        self.set_overview(false);
        self.close_switcher(false);
        self.close_launcher();
        if let Some((mut child, mut calls)) = self.console.take() {
            if matches!(child.try_wait(), Ok(None)) && calls.write_all(if held { b"held\n" } else { b"\n" }).is_ok() {
                self.console = Some((child, calls));
                return;
            }
            let _ = child.wait();
        }
        let started = crate::launch::localized("cairn-console").arg("--open").args(held.then_some("held")).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn();
        match started {
            Ok(mut child) => self.console = child.stdin.take().map(|calls| (child, calls)),
            Err(e) => eprintln!("cairn-shell: cairn-console: {e}"),
        }
    }

    fn hotkeys(&mut self) {
        use crate::controls::Command;
        use crate::hotkeys::{stepped, Hotkey};
        self.console.take_if(|(child, _)| !matches!(child.try_wait(), Ok(None)));
        for key in self.hotkeys.poll() {
            let reduced = self.shell.reduced_motion;
            let mut command = None;
            let text = match key {
                Hotkey::VolumeUp | Hotkey::VolumeDown => {
                    let Some(level) = &mut self.status.volume else { continue };
                    level.percent = stepped(level.percent, key == Hotkey::VolumeUp, 0);
                    level.muted = false;
                    command = Some(Command::Volume(level.percent));
                    trf("Volumen: {} %", &[&level.percent])
                }
                Hotkey::Mute => {
                    let Some(level) = &mut self.status.volume else { continue };
                    level.muted = !level.muted;
                    command = Some(Command::ToggleMute);
                    if level.muted { tr("Sonido silenciado").to_string() } else { trf("Volumen: {} %", &[&level.percent]) }
                }
                Hotkey::MicMute => {
                    let Some(level) = &mut self.status.microphone else { continue };
                    level.muted = !level.muted;
                    command = Some(Command::ToggleMicrophone);
                    tr(if level.muted { "Micrófono silenciado" } else { "Micrófono activado" }).to_string()
                }
                Hotkey::BrightnessUp | Hotkey::BrightnessDown => {
                    let Some(level) = &mut self.status.brightness else { continue };
                    *level = stepped(*level, key == Hotkey::BrightnessUp, 1);
                    command = Some(Command::Brightness(*level));
                    trf("Brillo: {} %", &[level])
                }
                Hotkey::PlayPause | Hotkey::Next | Hotkey::Previous => {
                    let Some(player) = &self.shell.island.player else { continue };
                    let action = match key {
                        Hotkey::PlayPause => crate::media::Command::PlayPause,
                        Hotkey::Next => crate::media::Command::Next,
                        _ => crate::media::Command::Previous,
                    };
                    let _ = self.media.commands.send((player.bus.clone(), action));
                    continue;
                }
                Hotkey::Airplane => {
                    let Some(wifi) = &mut self.status.wifi else { continue };
                    wifi.enabled = !wifi.enabled;
                    wifi.link = cairn_wifi::Link::Idle;
                    command = Some(Command::Wifi(wifi.enabled));
                    // El modo avión apaga también Bluetooth; al quitarlo se enciende el Wi-Fi.
                    if !wifi.enabled && self.bluetooth_state.report.powered
                        && let Some(order) = self.bluetooth_state.press(crate::bluetooth::Press::Toggle)
                    {
                        self.bluetooth.send(order);
                    }
                    tr(if wifi.enabled { "Modo avión desactivado" } else { "Modo avión activado" }).to_string()
                }
                Hotkey::Overview => {
                    self.set_overview(false);
                    self.set_spaces_panel(!self.panel.open);
                    continue;
                }
                Hotkey::Windows => {
                    self.set_overview(!self.overview.open);
                    continue;
                }
                Hotkey::WindowsClose => {
                    self.set_overview(false);
                    continue;
                }
                Hotkey::WindowNext | Hotkey::WindowPrevious => {
                    self.switcher_step(key == Hotkey::WindowPrevious);
                    continue;
                }
                Hotkey::WindowCommit => {
                    self.close_switcher(true);
                    continue;
                }
                Hotkey::WindowCancel => {
                    self.close_switcher(false);
                    continue;
                }
                Hotkey::Clipboard => {
                    self.toggle_clipboard();
                    continue;
                }
                Hotkey::Console | Hotkey::ConsoleOpen => {
                    self.call_console(key == Hotkey::ConsoleOpen);
                    continue;
                }
                Hotkey::GameStarted => {
                    self.playing = Some(0);
                    eprintln!("{{\"shell\":\"game-mode\",\"on\":true}}");
                    continue;
                }
                Hotkey::GameLeft => {
                    let waiting = self.playing.take().unwrap_or(0);
                    eprintln!("{{\"shell\":\"game-mode\",\"on\":false,\"waiting\":{waiting}}}");
                    match waiting {
                        0 => continue,
                        1 => tr("Llegó un aviso mientras jugabas").to_string(),
                        n => trf("Llegaron {} avisos mientras jugabas", &[&n]),
                    }
                }
                Hotkey::GameMeter => {
                    use crate::preferences::GAME_METERS;
                    let mut prefs = crate::preferences::load().unwrap_or_default();
                    let at = GAME_METERS.iter().position(|m| m.0 == prefs.game_meter).unwrap_or(0);
                    let next = GAME_METERS[(at + 1) % GAME_METERS.len()];
                    prefs.game_meter = next.0.to_string();
                    if let Err(e) = crate::preferences::save(&prefs) {
                        eprintln!("{{\"shell\":\"game-meter\",\"error\":{:?}}}", e.to_string());
                    }
                    // Jugando, el cambio ya se ve en el propio medidor.
                    if self.playing.is_some() {
                        continue;
                    }
                    trf("Medidor de juegos: {}", &[&tr(next.1)])
                }
                Hotkey::Screenshot => tr("Captura copiada y guardada en Imágenes").to_string(),
                Hotkey::Snip => {
                    self.open_snip();
                    continue;
                }
                Hotkey::TouchpadOn => tr("Panel táctil activado").to_string(),
                Hotkey::TouchpadOff => tr("Panel táctil desactivado").to_string(),
                Hotkey::Displays => {
                    use crate::displays::Arrangement;
                    let heads = crate::displays::read_published();
                    if heads.len() < 2 {
                        tr("Solo hay una pantalla").to_string()
                    } else {
                        let mut prefs = crate::preferences::load().unwrap_or_default();
                        let now = Arrangement::parse(&prefs.displays).unwrap_or_default();
                        // Sin pantalla del equipo, «solo la del equipo» y «solo la
                        // externa» no tienen sentido: se alterna entre extender y duplicar.
                        let next = if heads.iter().any(|h| h.internal()) {
                            now.next()
                        } else if now == Arrangement::Extend {
                            Arrangement::Mirror
                        } else {
                            Arrangement::Extend
                        };
                        prefs.displays = next.id().to_string();
                        if let Err(e) = crate::preferences::save(&prefs) {
                            eprintln!("{{\"shell\":\"displays\",\"error\":{:?}}}", e.to_string());
                        }
                        trf("Pantallas: {}", &[&tr(next.label())])
                    }
                }
            };
            eprintln!("{{\"shell\":\"hotkey\",\"key\":\"{}\",\"shown\":{:?}}}", key.name(), text);
            if let Some(command) = command {
                self.quick_hold = Some(Instant::now() + std::time::Duration::from_millis(600));
                self.control(command);
            }
            self.shell.island.flash(text, reduced);
            self.surfaces[Kind::Island as usize].dirty = true;
            self.surfaces[Kind::Launcher as usize].dirty = true;
        }
    }

    /// Botón de encendido con «Preguntar»: el compositor toca un archivo y se
    /// abre el menú de energía.
    fn power_menu_request(&mut self) {
        let stamp = power_menu_stamp();
        if stamp == self.power_menu_stamp {
            return;
        }
        self.power_menu_stamp = stamp;
        eprintln!("{{\"shell\":\"power-menu\",\"open\":true}}");
        self.set_quick(Some(Panel::Power));
    }

    fn launch_entry(&mut self, index: usize) {
        let Some(entry) = self.catalog.get(index).cloned() else {
            return;
        };
        if self.launcher.open {
            self.close_launcher();
        }
        self.activate_or_launch(&entry.id, false);
    }

    fn launcher_hit(&self) -> Option<(Rect, crate::launcher::LauncherHit)> {
        let (x, y) = (self.pointer.0 as f32, self.pointer.1 as f32);
        self.launcher_hits.iter().find(|(r, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h).cloned()
    }

    fn launcher_click(&mut self) {
        use crate::launcher::LauncherHit;
        if !self.launcher.open {
            return;
        }
        match self.launcher_hit() {
            // Se abre al soltar: antes puede convertirse en un arrastre.
            Some((_, LauncherHit::App(index))) => {
                self.launcher_press = Some((index, (self.pointer.0 as f32, self.pointer.1 as f32)));
                self.launcher.press(Some(index));
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            Some((_, LauncherHit::Page(page))) => {
                self.launcher.show_page(page);
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            Some((_, LauncherHit::Category(category))) => {
                self.launcher.show_category(category, &self.catalog);
                let id = category.map_or("todas", |c| c.id());
                eprintln!("{{\"shell\":\"launcher-category\",\"category\":{id:?},\"apps\":{}}}", self.launcher.results.len());
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            Some((_, LauncherHit::Library)) => self.activate_or_launch("juegos", false),
            Some((_, LauncherHit::Answer)) => {
                if let Some(answer) = self.launcher.answer.clone() {
                    self.copy_answer(&answer);
                }
            }
            Some((_, LauncherHit::Inside)) => {}
            // Un clic fuera de las apps cierra el lanzador.
            None => self.close_launcher(),
        }
    }

    /// Movimiento con una app de la caja pulsada: pasado el umbral, se lleva.
    fn launcher_press_motion(&mut self) -> bool {
        let Some((index, start)) = self.launcher_press else {
            return false;
        };
        let (x, y) = (self.pointer.0 as f32, self.pointer.1 as f32);
        // El dock está en la principal: el arrastre va en las coordenadas del escritorio.
        let (left, top) = self.corner(Kind::Launcher);
        if self.shell.dock.drag.is_none() {
            if ((x - start.0).powi(2) + (y - start.1).powi(2)).sqrt() < crate::dock::DRAG_THRESHOLD {
                return true;
            }
            let tile = self.launcher_hits.iter().find(|(_, hit)| *hit == crate::launcher::LauncherHit::App(index)).map(|h| h.0);
            let (Some(entry), Some(tile)) = (self.catalog.get(index), tile) else {
                return true;
            };
            let mut home = crate::launcher::icon_in(&self.launcher, tile);
            (home.x, home.y) = (home.x + left, home.y + top);
            let (base, reduced) = (self.shell.dock.base_icon_px, self.shell.reduced_motion);
            self.shell.dock.landing = None;
            self.shell.dock.begin_external_drag(&entry.id, &entry.name, (x + left, y + top));
            self.ghost = Some(Ghost::lift(&entry.id, &entry.name, home, (x + left, y + top), base, reduced));
            self.ghost_home = Some(home);
            self.launcher.press(None);
            self.launcher.lifted = Some(index);
            eprintln!("{{\"shell\":\"launcher-drag\",\"app\":{:?}}}", entry.id);
            self.surfaces[Kind::Launcher as usize].dirty = true;
        }
        self.carry((x + left, y + top));
        true
    }

    fn launcher_release(&mut self) {
        let Some((index, _)) = self.launcher_press.take() else {
            return;
        };
        self.launcher.press(None);
        self.surfaces[Kind::Launcher as usize].dirty = true;
        if self.shell.dock.drag.is_some() {
            self.drop_icon();
        } else if self.launcher_hit().is_some_and(|(_, hit)| hit == crate::launcher::LauncherHit::App(index)) {
            self.launch_entry(index);
        }
    }

    fn launcher_key(&mut self, key: crate::launcher::LauncherKey) {
        use crate::launcher::LauncherCommand;
        let before = self.launcher.query.clone();
        let command = self.launcher.key(key, &self.catalog);
        if self.launcher.query != before {
            eprintln!(
                "{{\"shell\":\"launcher-query\",\"query\":{:?},\"results\":{}}}",
                self.launcher.query,
                self.launcher.results.len()
            );
        }
        match command {
            LauncherCommand::None => {}
            LauncherCommand::Redraw => self.surfaces[Kind::Launcher as usize].dirty = true,
            LauncherCommand::Launch(index) => self.launch_entry(index),
            LauncherCommand::Copy(answer) => self.copy_answer(&answer),
            LauncherCommand::Close => self.toggle_launcher(),
        }
    }

    /// El resultado de una cuenta del buscador va al portapapeles, sin el
    /// signo de igual, y el buscador se cierra.
    fn copy_answer(&mut self, answer: &str) {
        let copied = crate::clipboard::request_set(answer);
        eprintln!("{{\"shell\":\"launcher-answer\",\"answer\":{answer:?},\"copied\":{copied}}}");
        self.close_launcher();
    }

    fn activate_or_launch(&mut self, id: &str, new_instance: bool) {
        if id == crate::dock::LAUNCHER_ID {
            self.toggle_launcher();
            return;
        }
        // Abrir o traer una app desde el dock cierra el lanzador.
        if self.launcher.open {
            self.toggle_launcher();
        }
        if !new_instance {
            let target = self
                .toplevels
                .iter()
                .filter(|t| self.dock_id(&t.app_id) == id)
                .find(|t| t.minimized)
                .or_else(|| {
                    self.toplevels
                        .iter()
                        .find(|t| self.dock_id(&t.app_id) == id)
                });
            if let (Some(target), Some(seat)) = (target, &self.seat) {
                if let Some(handle) = &target.handle {
                    handle.activate(seat);
                    eprintln!("{{\"shell\":\"activate\",\"app\":{id:?}}}");
                    return;
                }
            }
        }
        match crate::launch::launch_any(id, &self.catalog) {
            Ok(pid) => {
                eprintln!("{{\"shell\":\"launch\",\"app\":{id:?},\"pid\":{pid}}}");
                if let Some(places) = crate::games::Places::user() {
                    crate::games::note_played(&places, id);
                }
                // Rebote del icono mientras la aplicación abre su primera ventana.
                let reduced = self.shell.reduced_motion || !self.dock_bounce;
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
        if kind == Kind::Island
            && let Some(crate::topbar::TopbarHit::Indicator(i)) = self.topbar_layout.hit(x, y)
        {
            self.indicators.context_menu(i, x, y);
            return;
        }
        let (ow, oh) = self.output();
        let mut items = match kind {
            Kind::Wallpaper => vec![
                (
                    tr("Abrir Archivos").into(),
                    MenuAction::Launch("archivos".into()),
                ),
                (
                    tr("Abrir Terminal").into(),
                    MenuAction::Launch("terminal".into()),
                ),
            ],
            Kind::Dock => {
                let axis = self.shell.dock.axis((ow, oh), x, y);
                let Some(index) = self.shell.dock.item_at(axis) else {
                    return;
                };
                let id = self.shell.dock.items[index].id.clone();
                if id == crate::dock::LAUNCHER_ID {
                    return;
                }
                let mut actions: Vec<_> = self
                    .toplevels
                    .iter()
                    .filter(|t| self.dock_id(&t.app_id) == id)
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
                        tr("Abrir aplicación")
                    } else {
                        tr("Nueva ventana")
                    }
                    .into(),
                    MenuAction::Launch(id.clone()),
                ));
                let item = &self.shell.dock.items[index];
                actions.push(if item.pinned {
                    (tr("Quitar del Dock").into(), MenuAction::Unpin(id))
                } else {
                    (
                        tr("Mantener en el Dock").into(),
                        MenuAction::Pin(id, item.label.clone()),
                    )
                });
                actions
            }
            Kind::Launcher => {
                let Some((_, crate::launcher::LauncherHit::App(index))) = self.launcher_hit() else {
                    return;
                };
                let Some(entry) = self.catalog.get(index) else {
                    return;
                };
                let pinned = self.shell.dock.pinned_ids().contains(&entry.id);
                let mut actions = vec![
                    (tr("Abrir").into(), MenuAction::LaunchEntry(index)),
                    if pinned {
                        (
                            tr("Quitar del Dock").into(),
                            MenuAction::Unpin(entry.id.clone()),
                        )
                    } else {
                        (
                            tr("Añadir al Dock").into(),
                            MenuAction::Pin(entry.id.clone(), entry.name.clone()),
                        )
                    },
                ];
                actions.push((tr("Mover a…").into(), MenuAction::Categories(entry.id.clone())));
                actions
            }
            _ => return,
        };
        if kind == Kind::Wallpaper
            && std::path::Path::new("/usr/share/cairnos/installer/manifest.json").exists()
        {
            items.push((
                tr("Instalar CairnOS").into(),
                MenuAction::Launch("instalar".into()),
            ));
        }
        items.push((tr("Cancelar").into(), MenuAction::Cancel));
        self.lend(Kind::Menu, self.lent(kind));
        self.show_menu(&format!("{kind:?}"), (x, y), items);
    }

    fn show_menu(&mut self, source: &str, (x, y): (f32, f32), items: Vec<(String, MenuAction)>) {
        let (ow, oh) = self.room(Kind::Menu);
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
        eprintln!("{{\"shell\":\"context-menu\",\"source\":\"{source}\"}}");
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
                MenuAction::LaunchEntry(index) => self.launch_entry(*index),
                MenuAction::Categories(id) => {
                    use crate::app_categories::Category;
                    let now = self.catalog.iter().find(|a| a.id == *id).map(|a| a.category);
                    let mut items: Vec<_> = Category::ALL
                        .into_iter()
                        .filter(|c| Some(*c) != now)
                        .map(|c| (tr(c.name()).to_string(), MenuAction::Move(id.clone(), c)))
                        .collect();
                    items.push((tr("Cancelar").into(), MenuAction::Cancel));
                    self.show_menu("Categories", (menu.rect.x, menu.rect.y), items);
                }
                MenuAction::Move(id, category) => {
                    crate::games::move_to(id, *category);
                    self.load_catalog();
                    eprintln!("{{\"shell\":\"app-moved\",\"app\":{id:?},\"category\":{:?}}}", category.id());
                }
                MenuAction::Activate(handle) => {
                    if let Some(seat) = &self.seat {
                        handle.activate(seat);
                    }
                }
                MenuAction::Pin(id, label) => {
                    self.shell.dock.pin(id, label);
                    eprintln!("{{\"shell\":\"dock-pin\",\"app\":{id:?}}}");
                    self.dock_changed();
                }
                MenuAction::Unpin(id) => {
                    self.shell.dock.unpin(id);
                    eprintln!("{{\"shell\":\"dock-unpin\",\"app\":{id:?}}}");
                    self.dock_changed();
                }
                MenuAction::Terminal(action) => self.terminal_action = Some(action),
                MenuAction::Cancel => {}
            }
        }
    }

    fn pointer_moved(&mut self) {
        if self.pointer_on == Some(Kind::Launcher)
            && let Some(switcher) = &mut self.switcher
        {
            if let Some(i) = switcher.hit(self.pointer.0 as f32, self.pointer.1 as f32)
                && i != switcher.selected
            {
                switcher.selected = i;
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            return;
        }
        let (ox, oy) = match self.pointer_on {
            Some(kind) => self.origin(kind),
            None => return,
        };
        let (x, y) = (self.pointer.0 as f32 + ox, self.pointer.1 as f32 + oy);
        let mut shape = Shape::Default;
        if self.pointer_on == Some(Kind::Dock) && self.dock_press_motion() {
            let shape = if self.shell.dock.drag.is_some() {
                Shape::Grabbing
            } else {
                Shape::Pointer
            };
            self.set_shape(shape);
            return;
        }
        if self.pointer_on == Some(Kind::Launcher) && self.launcher_press_motion() {
            self.set_shape(if self.shell.dock.drag.is_some() { Shape::Grabbing } else { Shape::Pointer });
            return;
        }
        if self.pointer_on == Some(Kind::Launcher) && self.launcher.open {
            use crate::launcher::LauncherHit;
            match self.launcher_hit() {
                Some((_, LauncherHit::App(index))) => {
                    shape = Shape::Pointer;
                    if self.launcher.hover(index) {
                        self.surfaces[Kind::Launcher as usize].dirty = true;
                    }
                }
                Some((_, LauncherHit::Page(_) | LauncherHit::Answer | LauncherHit::Category(_) | LauncherHit::Library)) => shape = Shape::Pointer,
                _ => {}
            }
        }
        if self.pointer_on == Some(Kind::Dock) {
            let axis = self.shell.dock.axis(self.output(), x, y);
            self.shell
                .dock
                .set_pointer_axis(Some(axis), self.shell.reduced_motion);
            self.surfaces[Kind::Dock as usize].dirty = true;
            let item = self.shell.dock.item_at(axis);
            if item.is_some() {
                shape = Shape::Pointer;
            }
            let id = item.map(|i| self.shell.dock.items[i].id.clone());
            self.hover_previews(id);
        }
        if self.pointer_on == Some(Kind::Previews) {
            let (px, py) = (self.pointer.0 as f32, self.pointer.1 as f32);
            let hover = self
                .preview_hits
                .iter()
                .find(|(r, _)| px >= r.x && px < r.x + r.w && py >= r.y && py < r.y + r.h)
                .map(|(_, i)| *i);
            if let Some(panel) = &mut self.previews
                && panel.hover != hover
            {
                panel.hover = hover;
                self.surfaces[Kind::Previews as usize].dirty = true;
            }
            if hover.is_some() {
                shape = Shape::Pointer;
            }
        }
        if self.pointer_on == Some(Kind::Launcher) && let Some(snip) = &mut self.snip {
            let before = snip.highlighted();
            snip.pointer = (x, y);
            // Repintar cuesta una pantalla entera: solo si cambia lo señalado.
            if snip.highlighted() != before {
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            self.set_shape(Shape::Crosshair);
            return;
        }
        if self.pointer_on == Some(Kind::Launcher) && self.overview.open {
            use crate::window_overview::Hit;
            let hit = self.overview.hit(self.room(Kind::Launcher), x, y);
            let hover = (hit != Hit::Empty).then_some(hit);
            if self.overview.hover != hover {
                self.overview.hover = hover;
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            self.set_shape(if hover.is_some() { Shape::Pointer } else { Shape::Default });
            return;
        }
        if self.pointer_on == Some(Kind::Launcher)
            && self.quick.open.is_some()
            && let Some(layout) = &self.quick_layout
        {
            use control_panel::Hit;
            if let Some(slider) = self.quick_drag {
                let value = layout.slider_value(slider, x);
                self.slide(slider, value);
                self.set_shape(Shape::Pointer);
                return;
            }
            let hit = layout.hit(x, y);
            if self.quick.set_hover(hit, self.shell.reduced_motion) {
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            if !matches!(hit, Hit::Inside | Hit::Outside) {
                shape = Shape::Pointer;
            }
        }
        if self.pointer_on == Some(Kind::Launcher)
            && self.panel.open
            && let Some(layout) = &self.panel_layout
        {
            use crate::spaces_panel::PanelHit;
            let n = self.workspaces.len();
            let hit = layout.hit(x, y, n > 1, n > 1);
            if self.panel.set_hover(hit, self.shell.reduced_motion) {
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            if !matches!(hit, PanelHit::Inside | PanelHit::Outside) {
                shape = Shape::Pointer;
            }
        }
        if self.pointer_on == Some(Kind::Island) {
            use crate::topbar::TopbarHit;
            let reduced = self.shell.reduced_motion;
            let hit = self.topbar_layout.hit(x, y);
            let slot = match hit {
                Some(TopbarHit::Clipboard) => Some(crate::topbar::CLIPBOARD_SLOT),
                Some(TopbarHit::Control) => Some(crate::topbar::CONTROL_SLOT),
                Some(TopbarHit::Power) => Some(crate::topbar::POWER_SLOT),
                Some(TopbarHit::Update) => Some(crate::topbar::UPDATE_SLOT),
                Some(TopbarHit::Battery) => Some(crate::topbar::BATTERY_SLOT),
                Some(TopbarHit::Indicator(i)) => Some(crate::topbar::PRIVACY_SLOT + 1 + i),
                Some(TopbarHit::Privacy) => Some(crate::topbar::PRIVACY_SLOT),
                _ => None,
            };
            if !self.indicators.preview.contains(x,y) {
                self.indicators.preview.hover(match hit { Some(TopbarHit::Indicator(i)) => Some(i), _ => None }, reduced);
            }
            let before = self.topbar.hover_state();
            self.topbar.set_tray_hover(slot, &self.topbar_layout, reduced);
            self.topbar
                .set_switcher_hover(hit == Some(TopbarHit::Spaces), self.panel.open, reduced);
            self.topbar.set_logo_hover(hit == Some(TopbarHit::Logo), reduced);
            let dynamic = self.shell.island.rect(self.output().0);
            let in_dynamic = x >= dynamic.x
                && x < dynamic.x + dynamic.w
                && y >= dynamic.y
                && y < dynamic.y + dynamic.h;
            if in_dynamic != self.island_hovering || self.topbar.hover_state() != before {
                self.surfaces[Kind::Island as usize].dirty = true;
            }
            if in_dynamic != self.island_hovering {
                self.island_hovering = in_dynamic;
                if in_dynamic {
                    self.shell.island.pointer_enter();
                } else {
                    self.shell.island.pointer_leave();
                }
            }
            if hit == Some(TopbarHit::Spaces) || slot.is_some() || in_dynamic || self.indicators.preview.contains(x,y) {
                shape = Shape::Pointer;
            }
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

    /// Pulsación en la barra: selector, bandeja o la isla dinámica.
    /// Primero restaura la app; después su acción elige el mensaje o conversación.
    fn open_notice(&mut self, id: u32) {
        let app = self.shell.island.notices.iter()
            .find(|notice| notice.id == id).and_then(|notice| notice.icon.clone());
        if let Some(app) = app {
            self.activate_or_launch(&app, false);
        }
        crate::notify_server::invoke(id);
    }

    fn island_click(&mut self) {
        use crate::topbar::TopbarHit;
        let (x, y) = (self.pointer.0 as f32, self.pointer.1 as f32);
        if self.indicators.control_at(x,y) { return; }
        match self.topbar_layout.hit(x, y) {
            Some(TopbarHit::Spaces) => {
                self.topbar.press(self.shell.reduced_motion);
                self.set_spaces_panel(!self.panel.open);
                return;
            }
            Some(TopbarHit::Clipboard) => return self.toggle_clipboard(),
            Some(TopbarHit::Update) => {
                // Ajustes → Actualizaciones ya enseña lo que vio el sistema.
                crate::settings::request_section("actualizaciones");
                self.activate_or_launch("ajustes", false);
                eprintln!("{{\"shell\":\"update-indicator\",\"opened\":true}}");
                return;
            }
            Some(TopbarHit::Control) => return self.toggle_quick(Panel::Control),
            // Su propio panel: nivel, estado, modo de energía y opciones.
            Some(TopbarHit::Battery) => return self.toggle_quick(Panel::Battery),
            Some(TopbarHit::Power) => return self.toggle_quick(Panel::Power),
            Some(TopbarHit::Indicator(i)) => {
                self.indicators.activate(i, x, y);
                // Algunos indicadores aceptan Activate pero no restauran su ventana.
                if let Some(id) = self.indicators.application(i, &self.catalog)
                    && !self.windows_of(&id).is_empty()
                {
                    self.activate_or_launch(&id, false);
                }
                return;
            },
            Some(TopbarHit::Privacy) => return self.toggle_quick(Panel::Privacy),
            Some(TopbarHit::Logo) => return self.toggle_desktop(),
            Some(TopbarHit::Left) => return,
            None => {}
        }
        if self.panel.open {
            self.set_spaces_panel(false);
            return;
        }
        let reduced = self.shell.reduced_motion;
        if !self.shell.island.is_open() {
            // Pulsar la tarjeta de una notificación la abre en su aplicación.
            if let Some(id) = self.shell.island.banner().map(|n| n.id) {
                self.open_notice(id);
                self.shell.island.dismiss(id, reduced);
                eprintln!("{{\"shell\":\"notification-invoked\",\"id\":{id}}}");
                self.surfaces[Kind::Island as usize].dirty = true;
                return;
            }
            self.open_island();
            return;
        }
        let Some((_, action)) = self
            .island_hits
            .iter()
            .find(|(r, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            .cloned()
        else {
            return;
        };
        match &action {
            IslandAction::Media(command) => {
                if let Some(p) = &self.shell.island.player { let _ = self.media.commands.send((p.bus.clone(), *command)); }
            }
            IslandAction::MediaSelect => {
                let island = &mut self.shell.island;
                if !island.players.is_empty() {
                    let i = island.players.iter().position(|p| island.player.as_ref().is_some_and(|c| c.bus == p.bus)).unwrap_or(0);
                    island.player = Some(island.players[(i + 1) % island.players.len()].clone());
                    self.media_choice = island.player.as_ref().unwrap().bus.clone();
                }
            }
            IslandAction::OpenFile(index) => {
                if let Some(file) = self.shell.island.recent.get(*index) {
                    match crate::launch::open_path(&file.path) {
                        Ok(pid) => eprintln!("{{\"shell\":\"island-open-file\",\"pid\":{pid}}}"),
                        Err(error) => {
                            eprintln!("{{\"shell\":\"island-open-file\",\"error\":{error:?}}}")
                        }
                    }
                }
                self.shell.island.escape_close(reduced);
            }
            IslandAction::ClearNotices => {
                for notice in &self.shell.island.notices {
                    crate::notify_server::closed(notice.id, 2);
                }
                self.shell.island.apply(&action, reduced);
            }
            IslandAction::DismissNotice(id) => {
                crate::notify_server::closed(*id, 2);
                self.shell.island.apply(&action, reduced);
            }
            IslandAction::OpenNotice(id) => {
                self.open_notice(*id);
                self.shell.island.apply(&action, reduced);
                self.shell.island.escape_close(reduced);
            }
            other => self.shell.island.apply(other, reduced),
        }
        eprintln!(
            "{{\"shell\":\"island-action\",\"action\":{:?}}}",
            format!("{action:?}")
        );
        self.surfaces[Kind::Island as usize].dirty = true;
    }

    /// Menú del clic derecho de la Terminal, donde está el puntero.
    fn terminal_menu(&mut self) {
        if let Some(action) = self.terminal_action
            && self.menu.is_none()
        {
            let menu = &self.surfaces[Kind::Menu as usize];
            if !menu.dirty && !menu.frame_pending {
                self.terminal_action = None;
                let done = compositor_request(&format!("terminal\t{action}")).is_some_and(|r| r == "ok\n");
                eprintln!("{{\"shell\":\"terminal-action\",\"action\":{action:?},\"done\":{done}}}");
            }
        }
        let stamp = terminal_menu_stamp();
        if stamp == self.terminal_menu_stamp {
            return;
        }
        self.terminal_menu_stamp = stamp;
        let Some(at) = monitors::ask("pointer") else { return };
        let at = self.lend_at(Kind::Menu, at);
        self.show_menu("Terminal", at, vec![
            (format!("{}\tCtrl+C", tr("Copiar")), MenuAction::Terminal("copy")),
            (format!("{}\tCtrl+V", tr("Pegar")), MenuAction::Terminal("paste")),
            (format!("{}\tCtrl+{}+F", tr("Buscar"), tr("Mayús")), MenuAction::Terminal("search")),
            (format!("{}\tCtrl+{}+N", tr("Nueva ventana"), tr("Mayús")), MenuAction::Terminal("new")),
        ]);
    }

    fn refresh_window_spaces(&mut self) {
        if let Some(response) = compositor_request("list") {
            self.window_spaces = response
                .lines()
                .filter_map(WorkspaceWindow::parse)
                .collect();
        }
    }

    fn control(&self, command: crate::controls::Command) {
        if let Some(controls) = &self.controls {
            controls.send(command);
        }
    }

    /// Super + V o el icono de la barra: abre el historial con la búsqueda vacía.
    fn toggle_clipboard(&mut self) {
        if self.quick.open != Some(Panel::Clipboard) {
            self.copied();
            self.clipboard.query.clear();
            self.clipboard.selected = 0;
            self.clipboard.scroll = 0;
        }
        self.toggle_quick(Panel::Clipboard);
    }

    /// Recoge lo que copiaron las apps desde la última vez.
    fn copied(&mut self) {
        let texts = crate::clipboard::take_copied();
        if texts.is_empty() {
            return;
        }
        let now = crate::clock::now_ms();
        for text in texts {
            eprintln!("{{\"shell\":\"clipboard-copied\",\"chars\":{}}}", text.chars().count());
            self.clipboard.push(text, now);
        }
        if self.quick.open == Some(Panel::Clipboard) {
            self.surfaces[Kind::Launcher as usize].dirty = true;
        }
    }

    fn poll_clipboard(&mut self) {
        if self.clipboard_read.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(400)) {
            return;
        }
        self.clipboard_read = Some(Instant::now());
        self.copied();
    }

    /// Vuelve a poner una entrada en el portapapeles y cierra el panel.
    fn clipboard_copy(&mut self, id: u64) {
        let Some(text) = self.clipboard.get(id).map(|e| e.text.clone()) else { return };
        let ok = crate::clipboard::request_set(&text);
        eprintln!("{{\"shell\":\"clipboard-set\",\"chars\":{},\"ok\":{ok}}}", text.chars().count());
        self.clipboard.push(text, crate::clock::now_ms());
        self.set_quick(None);
        let reduced = self.shell.reduced_motion;
        self.shell.island.flash(tr("Copiado al portapapeles").to_string(), reduced);
        self.surfaces[Kind::Island as usize].dirty = true;
    }

    /// Teclas con el historial abierto: se escribe para buscar, flechas para
    /// elegir e Intro para copiar.
    fn clipboard_key(&mut self, key: crate::launcher::LauncherKey) {
        use crate::launcher::LauncherKey;
        match key {
            LauncherKey::Escape => return self.set_quick(None),
            LauncherKey::Enter => {
                if let Some(id) = self.clipboard.selected_id() {
                    self.clipboard_copy(id);
                }
                return;
            }
            LauncherKey::Up | LauncherKey::Left => self.clipboard.select(-1),
            LauncherKey::Down | LauncherKey::Right => self.clipboard.select(1),
            LauncherKey::PageUp => self.clipboard.select(-5),
            LauncherKey::PageDown => self.clipboard.select(5),
            LauncherKey::Backspace => {
                self.clipboard.query.pop();
                self.clipboard.selected = 0;
                self.clipboard.scroll = 0;
            }
            LauncherKey::Text(text) => {
                let text: String = text.chars().filter(|c| !c.is_control()).collect();
                if text.is_empty() {
                    return;
                }
                self.clipboard.query.push_str(&text);
                self.clipboard.selected = 0;
                self.clipboard.scroll = 0;
            }
            LauncherKey::Tab | LauncherKey::BackTab => {}
        }
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    fn toggle_quick(&mut self, panel: Panel) {
        let same = self.quick.open == Some(panel);
        self.set_quick((!same).then_some(panel));
    }

    /// Abre uno de los paneles de la isla derecha o cierra el que haya.
    fn set_quick(&mut self, panel: Option<Panel>) {
        if panel == self.quick.open {
            return;
        }
        let reduced = self.shell.reduced_motion;
        if let Some(panel) = panel {
            self.close_island();
            self.set_spaces_panel(false);
            if self.launcher.open {
                self.toggle_launcher();
            }
            self.lend(Kind::Launcher, self.here());
            self.topbar.press(reduced);
            self.quick_icon = if self.shell.dock.mode == DockMode::FullBar {
                let wanted = match panel {
                    Panel::Control => desktop_render::BarHit::Control,
                    Panel::Power => desktop_render::BarHit::Power,
                    Panel::Privacy => desktop_render::BarHit::Privacy,
                    // Sale en el centro, no de un icono.
                    Panel::Confirm => desktop_render::BarHit::Power,
                    // La barra completa no tiene su icono: nace junto a la bandeja.
                    Panel::Clipboard | Panel::Battery => desktop_render::BarHit::Control,
                };
                let (ox, oy) = self.origin(Kind::Dock);
                self.bar_hits.iter().find(|(_, h)| *h == wanted).map_or(self.quick_icon, |(r, _)| Rect::new(r.x + ox, r.y + oy, r.w, r.h))
            } else {
                let slot = match panel {
                    Panel::Control => crate::topbar::CONTROL_SLOT,
                    Panel::Power | Panel::Confirm => crate::topbar::POWER_SLOT,
                    Panel::Privacy => crate::topbar::PRIVACY_SLOT,
                    Panel::Clipboard => crate::topbar::CLIPBOARD_SLOT,
                    Panel::Battery => usize::MAX,
                };
                let battery = (panel == Panel::Battery).then_some(self.topbar_layout.battery).flatten();
                battery.or_else(|| self.topbar_layout.slots.get(slot).copied()).unwrap_or(self.quick_icon)
            };
            // En otra pantalla, a la misma distancia de la esquina.
            let (room, output) = (self.room(Kind::Launcher), self.output());
            self.quick_icon.x += room.0 - output.0;
            if self.shell.dock.mode == DockMode::FullBar {
                self.quick_icon.y += room.1 - output.1;
            }
        }
        self.quick.set(panel, reduced);
        // Al cerrar la pregunta se conserva: aún se ve mientras se recoge.
        if panel.is_some_and(|p| p != Panel::Confirm) {
            self.quick_confirm = None;
        }
        self.quick_drag = None;
        self.control(crate::controls::Command::Watch(panel.is_some()));
        eprintln!("{{\"shell\":\"quick-panel\",\"panel\":\"{panel:?}\"}}");
        self.surfaces[Kind::Launcher as usize].dirty = true;
        self.surfaces[Kind::Island as usize].dirty = true;
    }

    /// Mueve un deslizador: se ve ya y el cambio se pide al sistema.
    fn slide(&mut self, slider: control_panel::Hit, value: Option<u8>) {
        use crate::controls::Command;
        let Some(value) = value else { return };
        let changed = match (slider, &mut self.status.volume, &mut self.status.brightness) {
            (control_panel::Hit::Volume, Some(level), _) if level.percent != value => {
                level.percent = value;
                level.muted &= value == 0;
                Some(Command::Volume(value))
            }
            (control_panel::Hit::Brightness, _, Some(level)) if *level != value.max(1) => {
                *level = value.max(1);
                Some(Command::Brightness(value.max(1)))
            }
            _ => None,
        };
        if let Some(command) = changed {
            self.quick_hold = Some(Instant::now() + std::time::Duration::from_millis(600));
            self.control(command);
            self.surfaces[Kind::Launcher as usize].dirty = true;
        }
    }

    fn quick_click(&mut self) {
        use crate::controls::Command;
        use control_panel::Hit;
        let (x, y) = (self.pointer.0 as f32, self.pointer.1 as f32);
        let Some(layout) = &self.quick_layout else {
            return self.set_quick(None);
        };
        let hit = layout.hit(x, y);
        let value = layout.slider_value(hit, x);
        if hit != Hit::Inside {
            eprintln!("{{\"shell\":\"quick-click\",\"hit\":\"{hit:?}\"}}");
        }
        match hit {
            Hit::ClipCopy(id) => self.clipboard_copy(id),
            Hit::ClipPin(id) => {
                self.clipboard.toggle_pin(id);
                crate::clipboard::save_pinned(&self.clipboard);
            }
            Hit::ClipRemove(id) => {
                let pinned = self.clipboard.get(id).is_some_and(|e| e.pinned);
                self.clipboard.remove(id);
                self.clipboard.select(0);
                if pinned {
                    crate::clipboard::save_pinned(&self.clipboard);
                }
            }
            Hit::ClipClear => {
                self.clipboard.clear_unpinned();
                self.clipboard.selected = 0;
                self.clipboard.scroll = 0;
            }
            Hit::Cancel => self.set_quick(None),
            Hit::Confirm(_) => self.accept_power(),
            Hit::Reopen => self.toggle_reopen(),
            Hit::Outside if self.quick.open == Some(Panel::Confirm) => self.set_quick(None),
            Hit::Outside => {
                // Un clic en otro icono de la barra pasa directamente a su panel.
                use crate::topbar::TopbarHit;
                let full_bar = self.shell.dock.mode == DockMode::FullBar;
                let next = if full_bar {
                    let (ox, oy) = self.origin(Kind::Dock);
                    let inside = |r: &Rect| x >= r.x + ox && x < r.x + ox + r.w && y >= r.y + oy && y < r.y + oy + r.h;
                    self.bar_hits.iter().find(|(r, _)| inside(r)).and_then(|(_, h)| match h {
                        desktop_render::BarHit::Control => Some(Panel::Control),
                        desktop_render::BarHit::Power => Some(Panel::Power),
                        desktop_render::BarHit::Privacy => Some(Panel::Privacy),
                        _ => None,
                    })
                } else {
                    match self.topbar_layout.hit(x, y) {
                        Some(TopbarHit::Clipboard) => Some(Panel::Clipboard),
                        Some(TopbarHit::Control) => Some(Panel::Control),
                        Some(TopbarHit::Power) => Some(Panel::Power),
                        Some(TopbarHit::Privacy) => Some(Panel::Privacy),
                        Some(TopbarHit::Battery) => Some(Panel::Battery),
                        _ => None,
                    }
                };
                self.set_quick(next.filter(|p| self.quick.open != Some(*p)));
            }
            Hit::Inside => {}
            Hit::Volume | Hit::Brightness => {
                self.quick_drag = Some(hit);
                self.slide(hit, value);
            }
            Hit::Mute => {
                if let Some(level) = &mut self.status.volume {
                    level.muted = !level.muted;
                }
                self.control(Command::ToggleMute);
            }
            Hit::Microphone => {
                if let Some(level) = &mut self.status.microphone {
                    level.muted = !level.muted;
                }
                self.control(Command::ToggleMicrophone);
            }
            Hit::Output(id) => self.control(Command::Output(id)),
            Hit::Profile(profile) => {
                self.status.profile = Some(profile);
                self.control(Command::Profile(profile));
            }
            Hit::StopSharing => self.control(Command::StopSharing),
            Hit::Bluetooth => {
                if let Some(order) = self.bluetooth_state.press(crate::bluetooth::Press::Toggle) {
                    self.bluetooth.send(order);
                }
            }
            Hit::Wifi => {
                if let Some(wifi) = &mut self.status.wifi {
                    wifi.enabled = !wifi.enabled;
                    wifi.link = cairn_wifi::Link::Idle;
                    let on = wifi.enabled;
                    self.control(Command::Wifi(on));
                }
            }
            Hit::OpenNetwork => {
                self.set_quick(None);
                crate::settings::request_section("red");
                self.activate_or_launch("ajustes", false);
            }
            Hit::OpenEnergy => {
                self.set_quick(None);
                crate::settings::request_section("energia");
                self.activate_or_launch("ajustes", false);
            }
            Hit::OpenMonitor => {
                self.set_quick(None);
                self.activate_or_launch("monitor", false);
            }
            Hit::DoNotDisturb => {
                self.do_not_disturb = !self.do_not_disturb;
                save_do_not_disturb(self.do_not_disturb);
            }
            Hit::Dark => {
                use crate::preferences::{Mode, cached, save};
                let mut p = cached().1.unwrap_or_default();
                p.mode = if self.shell.theme.dark { Mode::Light } else { Mode::Dark };
                if let Err(e) = save(&p) {
                    eprintln!("{{\"shell\":\"preferences\",\"error\":{:?}}}", e.to_string());
                }
            }
            Hit::Power(action) => {
                if action.closes_apps() {
                    self.quick_confirm = Some(action);
                    self.set_quick(Some(Panel::Confirm));
                } else {
                    self.control(Command::Power(action));
                    self.set_quick(None);
                }
            }
        }
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    /// Marca o desmarca que las ventanas vuelvan al entrar; es la misma opción de Ajustes.
    fn toggle_reopen(&mut self) {
        let mut p = crate::preferences::cached().1.unwrap_or_default();
        p.restore_session = !p.restore_session;
        if let Err(e) = crate::preferences::save(&p) {
            eprintln!("{{\"shell\":\"preferences\",\"error\":{:?}}}", e.to_string());
        }
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    /// Responde que sí a la pregunta de cerrar sesión, reiniciar o apagar.
    fn accept_power(&mut self) {
        if let Some(action) = self.quick_confirm.filter(|_| self.quick.open == Some(Panel::Confirm)) {
            self.control(crate::controls::Command::Power(action));
            self.set_quick(None);
        }
    }

    /// Aplica lo que cuenta el hilo de controles.
    fn drain_controls(&mut self) {
        let Some(controls) = &mut self.controls else { return };
        let mut buf = [0u8; 64];
        while matches!(std::io::Read::read(&mut controls.wake, &mut buf), Ok(n) if n > 0) {}
        let Some(mut status) = controls.updates.try_iter().last() else { return };
        if self.quick_drag.is_some() || self.quick_hold.is_some_and(|until| Instant::now() < until) {
            status.volume = self.status.volume;
            status.brightness = self.status.brightness;
        }
        let bar = |s: &crate::controls::Status| (s.privacy.active(), s.battery.map(|b| b.percent <= 15 && !b.charging));
        if bar(&status) != bar(&self.status) {
            self.surfaces[Kind::Island as usize].dirty = true;
            self.surfaces[Kind::Dock as usize].dirty = true;
        }
        if let Some(b) = status.battery {
            if let Some((tone, text)) = self.battery_alerts.update(b) {
                if crate::preferences::cached().1.unwrap_or_default().battery_alerts {
                    self.shell.island.power(tone, text, b.percent, self.shell.reduced_motion);
                    self.surfaces[Kind::Island as usize].dirty = true;
                }
            }
        }
        if status != self.status && self.quick.visible() {
            self.surfaces[Kind::Launcher as usize].dirty = true;
        }
        self.status = status;
        if self.quick.open == Some(Panel::Privacy) && self.status.privacy.active().is_empty() {
            self.set_quick(None);
        }
    }

    fn active_space(&self) -> Option<String> {
        self.workspaces.iter().find(|s| s.active).map(|s| s.id.clone())
    }

    /// Devuelve la ventana si estaba minimizada y le da el foco.
    fn activate_window(&self, window: u64) -> Option<&Toplevel> {
        let top = self.toplevels.iter().find(|t| t.id == window)?;
        let (seat, handle) = (self.seat.as_ref()?, top.handle.as_ref()?);
        if top.minimized {
            handle.unset_minimized();
        }
        handle.activate(seat);
        Some(top)
    }

    /// Ventanas del escritorio activo: la activa primero y luego por uso reciente.
    fn space_windows(&mut self) -> Vec<u64> {
        self.refresh_window_spaces();
        let active = self.active_space();
        let here = |t: &Toplevel| {
            let key = self.ext_key(t.id);
            active.is_none()
                || self.window_spaces.is_empty()
                || self.window_spaces.iter().any(|w| Some(&w.space) == active.as_ref() && w.is(key.as_deref(), &t.app_id, &t.title))
        };
        let mut tops: Vec<&Toplevel> = self.toplevels.iter().filter(|t| here(t)).collect();
        let rank = |t: &Toplevel| self.recent.iter().position(|w| *w == t.id).unwrap_or(usize::MAX);
        tops.sort_by_key(|t| (!t.active, rank(t)));
        tops.iter().map(|t| t.id).collect()
    }

    /// Marca de CairnOS: minimiza las ventanas del escritorio o devuelve las que escondió.
    fn toggle_desktop(&mut self) {
        use crate::topbar::DesktopToggle;
        let ids = self.space_windows();
        let windows: Vec<(u64, bool)> = ids.iter().filter_map(|id| self.toplevels.iter().find(|t| t.id == *id)).map(|t| (t.id, t.minimized)).collect();
        let plan = crate::topbar::desktop_toggle(&windows, &self.desktop_hidden);
        let handle = |id: u64| self.toplevels.iter().find(|t| t.id == id).and_then(|t| t.handle.clone());
        match plan {
            DesktopToggle::Hide(ids) => {
                for id in &ids {
                    if let Some(h) = handle(*id) {
                        h.set_minimized();
                    }
                }
                eprintln!("{{\"shell\":\"show-desktop\",\"hidden\":{}}}", ids.len());
                self.desktop_hidden = ids;
            }
            DesktopToggle::Restore(ids) => {
                self.desktop_hidden.clear();
                // De la menos reciente a la más reciente: esta queda encima y con el foco.
                for id in ids.iter().rev() {
                    if let Some(h) = handle(*id) {
                        h.unset_minimized();
                        if let Some(seat) = &self.seat {
                            h.activate(seat);
                        }
                    }
                }
                eprintln!("{{\"shell\":\"show-desktop\",\"restored\":{}}}", ids.len());
            }
            DesktopToggle::Nothing => {}
        }
    }

    /// Alt + Tab: abre el selector o avanza en él.
    fn switcher_step(&mut self, reverse: bool) {
        if let Some(switcher) = &mut self.switcher {
            switcher.step(reverse);
            self.surfaces[Kind::Launcher as usize].dirty = true;
            return;
        }
        self.set_overview(false);
        self.close_previews();
        self.lend(Kind::Launcher, self.here());
        let ids = self.space_windows();
        let tops: Vec<&Toplevel> = ids.iter().filter_map(|id| self.toplevels.iter().find(|t| t.id == *id)).collect();
        let items: Vec<crate::switcher::Item> = tops
            .iter()
            .map(|t| {
                let app = self.dock_id(&t.app_id);
                crate::switcher::Item {
                    window: t.id,
                    label: crate::apps::label_for(&app, &self.catalog),
                    app,
                    title: t.title.clone(),
                    minimized: t.minimized,
                    image: None,
                }
            })
            .collect();
        if items.is_empty() {
            return;
        }
        let windows: Vec<u64> = items.iter().map(|i| i.window).collect();
        self.switcher = Some(crate::switcher::Switcher::new(items, reverse));
        for window in windows {
            self.start_capture_for(window, CaptureTarget::Switcher);
        }
        eprintln!("{{\"shell\":\"switcher\",\"open\":true}}");
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    /// Cierra el selector; con `commit` activa la ventana elegida.
    fn close_switcher(&mut self, commit: bool) {
        let Some(switcher) = self.switcher.take() else { return };
        self.surfaces[Kind::Launcher as usize].dirty = true;
        if !commit {
            return;
        }
        let Some(window) = switcher.chosen() else { return };
        if let Some(top) = self.activate_window(window) {
            eprintln!("{{\"shell\":\"switcher\",\"activated\":{:?}}}", top.app_id);
        }
    }

    /// Recorte: carga la pantalla congelada y las ventanas visibles del escritorio activo.
    fn open_snip(&mut self) {
        let Some(path) = crate::hotkeys::snip_path() else { return };
        self.set_overview(false);
        self.set_spaces_panel(false);
        self.set_quick(None);
        self.close_previews();
        if self.launcher.open {
            self.toggle_launcher();
        }
        self.lend(Kind::Launcher, self.snipped());
        self.refresh_window_spaces();
        let active = self.active_space();
        // La lista va de la ventana de abajo a la de arriba: se invierte.
        let windows = self
            .window_spaces
            .iter()
            .filter(|w| active.is_none() || Some(&w.space) == active.as_ref())
            // Sin las minimizadas ni las pestañas que no se ven.
            .filter(|w| w.identifier.as_deref() != Some("") && !self.toplevel_of(w).is_some_and(|t| t.minimized))
            .filter_map(|w| self.on_screen_of(Kind::Launcher, w.rect()))
            .rev()
            .collect();
        match crate::snip::Snip::load(&path, windows) {
            Ok(mut snip) => {
                let (left, top) = self.corner(Kind::Launcher);
                snip.pointer = monitors::ask("pointer").map_or(snip.pointer, |(x, y)| (x - left, y - top));
                self.snip = Some(snip);
                eprintln!("{{\"shell\":\"snip\",\"open\":true}}");
            }
            Err(error) => eprintln!("{{\"shell\":\"snip\",\"error\":{error:?}}}"),
        }
        let _ = std::fs::remove_file(&path);
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    /// Guarda lo elegido en Imágenes y lo pone en el portapapeles; `None` cancela.
    fn finish_snip(&mut self, choice: Option<crate::snip::Choice>) {
        let Some(snip) = self.snip.take() else { return };
        self.surfaces[Kind::Launcher as usize].dirty = true;
        self.set_shape(Shape::Default);
        let Some(choice) = choice else {
            eprintln!("{{\"shell\":\"snip\",\"cancelled\":true}}");
            return;
        };
        let scale = snip.width as f32 / self.room(Kind::Launcher).0.max(1.0);
        let saved = snip.crop_png(choice, scale).and_then(|(png, size)| {
            let path = crate::user_dirs::screenshot_path().ok_or("sin carpeta de imágenes")?;
            crate::clipboard::write_atomic(&path, &png).map_err(|e| e.to_string())?;
            crate::clipboard::request_image(&png);
            Ok((path, size))
        });
        let text = match saved {
            Ok((path, size)) => {
                eprintln!("{{\"shell\":\"snip\",\"saved\":{:?},\"size\":[{},{}]}}", path.display().to_string(), size.0, size.1);
                tr("Captura copiada y guardada en Imágenes").to_string()
            }
            Err(error) => {
                eprintln!("{{\"shell\":\"snip\",\"error\":{error:?}}}");
                tr("No se pudo guardar la captura").to_string()
            }
        };
        self.shell.island.flash(text, self.shell.reduced_motion);
        self.surfaces[Kind::Island as usize].dirty = true;
    }

    /// Abre o cierra la vista de ventanas del escritorio activo.
    fn set_overview(&mut self, open: bool) {
        if open == self.overview.open {
            return;
        }
        let reduced = self.shell.reduced_motion;
        if !open {
            self.overview.hide(reduced);
            self.surfaces[Kind::Launcher as usize].dirty = true;
            eprintln!("{{\"shell\":\"window-overview\",\"open\":false}}");
            return;
        }
        self.close_island();
        self.close_previews();
        self.set_quick(None);
        self.set_spaces_panel(false);
        if self.launcher.open {
            self.toggle_launcher();
        }
        self.lend(Kind::Launcher, self.here());
        self.refresh_window_spaces();
        let active = self.active_space();
        let item = |top: &Toplevel, source: Rect| {
            let app = self.dock_id(&top.app_id);
            crate::window_overview::Item {
                window: top.id,
                label: crate::apps::label_for(&app, &self.catalog),
                app,
                title: top.title.clone(),
                minimized: top.minimized,
                source,
                image: None,
            }
        };
        let mut used = Vec::new();
        let mut items = Vec::new();
        for window in self.window_spaces.iter().filter(|w| active.is_none() || Some(&w.space) == active.as_ref()) {
            let Some(top) = self.toplevel_of(window).filter(|t| !used.contains(&t.id)) else { continue };
            used.push(top.id);
            // Cada pantalla enseña las suyas.
            let Some(source) = self.on_screen_of(Kind::Launcher, window.rect()) else { continue };
            items.push(item(top, source));
        }
        // Sin lista del compositor: las ventanas que conoce el escritorio.
        if self.window_spaces.is_empty() {
            let (ow, oh) = self.room(Kind::Launcher);
            for top in &self.toplevels {
                items.push(item(top, Rect::new(ow * 0.2, oh * 0.15, ow * 0.6, oh * 0.6)));
            }
        }
        let windows: Vec<u64> = items.iter().map(|i| i.window).collect();
        eprintln!("{{\"shell\":\"window-overview\",\"open\":true,\"windows\":{}}}", windows.len());
        self.overview.show(items, reduced);
        for window in windows {
            self.start_capture_for(window, CaptureTarget::Overview);
        }
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    fn overview_click(&mut self) {
        use crate::window_overview::Hit;
        let (x, y) = (self.pointer.0 as f32, self.pointer.1 as f32);
        match self.overview.hit(self.room(Kind::Launcher), x, y) {
            Hit::Window(i) => self.overview_activate(i),
            Hit::Close(i) => {
                let Some(window) = self.overview.items.get(i).map(|i| i.window) else { return };
                if let Some(handle) = self.toplevels.iter().find(|t| t.id == window).and_then(|t| t.handle.as_ref()) {
                    handle.close();
                }
                self.overview.remove(window);
                self.surfaces[Kind::Launcher as usize].dirty = true;
            }
            Hit::Empty => self.set_overview(false),
        }
    }

    fn overview_activate(&mut self, index: usize) {
        let Some(window) = self.overview.items.get(index).map(|i| i.window) else {
            self.set_overview(false);
            return;
        };
        self.activate_window(window);
        self.set_overview(false);
    }

    /// Abre o cierra el panel de escritorios.
    fn set_spaces_panel(&mut self, open: bool) {
        if open == self.panel.open {
            return;
        }
        if open {
            self.close_island();
            self.set_quick(None);
            if self.launcher.open {
                self.toggle_launcher();
            }
            self.lend(Kind::Launcher, self.here());
            self.refresh_window_spaces();
            self.start_workspace_captures();
        }
        self.panel.set_open(open, self.shell.reduced_motion);
        let reduced = self.shell.reduced_motion;
        self.topbar.set_switcher_hover(false, open, reduced);
        self.topbar.set_logo_hover(false, reduced);
        eprintln!("{{\"shell\":\"spaces-panel\",\"open\":{open}}}");
        self.surfaces[Kind::Launcher as usize].dirty = true;
        self.surfaces[Kind::Island as usize].dirty = true;
    }

    fn spaces_click(&mut self) {
        use crate::spaces_panel::{PanelHit, RowAction};
        let Some(layout) = &self.panel_layout else {
            self.set_spaces_panel(false);
            return;
        };
        let n = self.workspaces.len();
        let (x, y) = (self.pointer.0 as f32, self.pointer.1 as f32);
        let hit = layout.hit(x, y, n > 1, n > 1);
        match hit {
            PanelHit::Outside => self.set_spaces_panel(false),
            PanelHit::Inside => {}
            PanelHit::New => {
                if let Some(group) = &self.workspace_group {
                    group.create_workspace(format!("Escritorio {}", n + 1));
                    self.commit_workspaces();
                }
            }
            PanelHit::Activate(i) => {
                if let Some(space) = self.workspaces.get(i) {
                    space.handle.activate();
                    self.commit_workspaces();
                }
                self.set_spaces_panel(false);
            }
            PanelHit::Remove(i) => {
                if let Some(space) = self.workspaces.get(i) {
                    space.handle.remove();
                    self.commit_workspaces();
                }
                self.refresh_window_spaces();
            }
            PanelHit::Row(i, action) => {
                let Some(window) = self.panel_rows.get(i).cloned() else {
                    return;
                };
                let handle = self.toplevel_of(&window).and_then(|t| t.handle.clone());
                match action {
                    RowAction::Move => {
                        let at = self.workspaces.iter().position(|s| s.active).unwrap_or(0);
                        if let Some(target) = self.workspaces.get((at + 1) % n.max(1)) {
                            let command = format!("move\t{}\t{}\n", target.id, window.key);
                            self.send_workspace_command(command.as_bytes());
                        }
                        self.refresh_window_spaces();
                    }
                    RowAction::Maximize => {
                        if let Some(h) = handle {
                            h.set_maximized();
                        }
                    }
                    RowAction::Minimize => {
                        if let Some(h) = handle {
                            h.set_minimized();
                        }
                    }
                    RowAction::Close => {
                        if let Some(h) = handle {
                            h.close();
                        }
                    }
                    RowAction::Focus => {
                        if let (Some(h), Some(seat)) = (handle, self.seat.as_ref()) {
                            h.activate(seat);
                        }
                        self.set_spaces_panel(false);
                    }
                }
            }
        }
        self.surfaces[Kind::Launcher as usize].dirty = true;
    }

    /// Aplica las peticiones `ext-workspace` pendientes.
    fn commit_workspaces(&self) {
        if let Some(manager) = &self._workspace_manager {
            manager.commit();
        }
    }

    fn send_workspace_command(&self, command: &[u8]) {
        use std::io::Write;
        if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            let path = std::path::PathBuf::from(runtime).join("cairn-workspaces.sock");
            if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(path) {
                let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(300)));
                let _ = stream.write_all(command);
            }
        }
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
    /// Recibe los avisos del servidor de notificaciones.
    fn drain_notices(&mut self) {
        let Some((rx, wake)) = &mut self.notices else { return };
        let mut buf = [0u8; 64];
        while matches!(std::io::Read::read(wake, &mut buf), Ok(n) if n > 0) {}
        let events: Vec<_> = rx.try_iter().collect();
        let reduced = self.shell.reduced_motion;
        for event in events {
            match event {
                crate::notify_server::Event::Notify { id, app, entry, title, body } => {
                    let icon = crate::apps::notification_app(&self.catalog, &entry, &app);
                    eprintln!("{{\"shell\":\"notification\",\"id\":{id},\"app\":{app:?},\"entry\":{entry:?},\"icon\":{icon:?},\"title\":{title:?}}}");
                    let notice = crate::island::Notice { id, app, title, body, icon };
                    let quiet = self.playing.as_mut().filter(|_| crate::preferences::cached().1.unwrap_or_default().game_quiet);
                    if let Some(waiting) = quiet {
                        *waiting += 1;
                        self.shell.island.keep(notice);
                    } else if self.do_not_disturb {
                        self.shell.island.keep(notice);
                    } else {
                        self.shell.island.notify(notice, reduced);
                    }
                }
                crate::notify_server::Event::Close { id } => {
                    self.shell.island.dismiss(id, reduced);
                    crate::notify_server::closed(id, 3);
                }
            }
            self.surfaces[Kind::Island as usize].dirty = true;
        }
    }

    /// Objetivos de ocultación: con la ventana activa maximizada, el dock y
    /// las islas se esconden y vuelven al acercar el puntero al borde. La isla
    /// central sale sola si llega una notificación. A pantalla completa (un juego, un
    /// vídeo) acercarse al borde no los saca: vuelven con la caja de apps o las vistas.
    fn hide_targets(&self) -> [f32; 3] {
        let maximized = self.front().is_some_and(|t| t.maximized);
        let overlay = self.overlay_open();
        let hide = maximized && !overlay;
        if self.immersive() {
            let island_busy = self.shell.island.is_open() || self.shell.island.flashing();
            return [1.0, 1.0, !island_busy as u8 as f32];
        }
        let on_dock = matches!(self.pointer_on, Some(Kind::Dock | Kind::Previews))
            || self.dock_press.is_some()
            || self.ghost.is_some();
        let on_top = self.pointer_on == Some(Kind::Island);
        let island_busy = self.shell.island.is_open() || self.shell.island.flashing();
        [
            ((hide || (self.dock_hides && !overlay)) && !on_dock) as u8 as f32,
            (hide && !on_top) as u8 as f32,
            (hide && !on_top && !island_busy) as u8 as f32,
        ]
    }

    /// Algo del escritorio abierto por encima de las ventanas.
    fn overlay_open(&self) -> bool {
        self.launcher.open || self.panel.open || self.quick.open.is_some() || self.menu.is_some() || self.previews.is_some() || self.overview.open
    }

    /// La ventana activa está a pantalla completa y no hay nada abierto encima.
    fn immersive(&self) -> bool {
        self.front().is_some_and(|t| t.fullscreen) && !self.overlay_open()
    }

    fn autohide_active(&self) -> bool {
        self.hide_targets()[0] > 0.0 || self.hide_targets()[1] > 0.0
            || self.front().is_some_and(|t| t.maximized)
    }

    fn hide_animating(&self) -> bool {
        self.hide.iter().zip(self.hide_targets()).any(|(v, t)| (v - t).abs() > 0.001)
    }

    fn advance_hide(&mut self, dt: f32) {
        let step = if self.shell.reduced_motion { 1.0 } else { dt * self.pace / 0.18 };
        for (i, target) in self.hide_targets().into_iter().enumerate() {
            let v = self.hide[i];
            if (v - target).abs() <= 0.001 {
                continue;
            }
            self.hide[i] = if target > v { (v + step).min(target) } else { (v - step).max(target) };
            let kind = if i == 0 { Kind::Dock } else { Kind::Island };
            self.surfaces[kind as usize].dirty = true;
        }
    }

    /// Aplica en caliente lo que guarda Ajustes: tema, transparencia, fondo,
    /// movimiento y formato de hora. En modo automático, también el cambio
    /// de claro a oscuro cuando llega la hora.
    fn reload_preferences(&mut self) {
        let (stamp, prefs) = crate::preferences::cached();
        let auto_flip = prefs.as_ref().is_some_and(|p| {
            p.mode == crate::preferences::Mode::Auto && p.dark() != self.shell.theme.dark
        });
        if stamp == self.prefs_stamp && !auto_flip {
            return;
        }
        self.mini_wallpaper = None;
        crate::wallpaper::reset();
        self.prefs_stamp = stamp;
        let Some(p) = prefs else {
            return;
        };
        if crate::i18n::language().id != self.language {
            self.language = crate::i18n::language().id;
            self.relabel();
        }
        self.shell.reduced_motion = p.reduced_motion;
        self.apply_preferences(&p);
        self.clock = local_clock();
        if p.transparency != self.transparency {
            self.transparency = p.transparency;
            let terminals = crate::terminal::update_open(p.transparency);
            eprintln!("{{\"shell\":\"terminals-transparency\",\"updated\":{terminals}}}");
        }
        let mode = dock_mode(&p.dock);
        if mode != self.shell.dock.mode {
            self.apply_dock_mode(mode);
        } else {
            let zone = dock_zone(&self.shell.dock, self.dock_hides);
            self.surfaces[Kind::Dock as usize]._layer.set_exclusive_zone(zone);
        }
        eprintln!(
            "{{\"shell\":\"preferences\",\"mode\":\"{}\",\"dark\":{},\"accent\":\"{}\",\"wallpaper\":\"{}\",\"transparency\":{},\"reduced_motion\":{},\"clock_24h\":{}}}",
            p.mode.id(), p.dark(), p.accent, p.wallpaper, p.transparency, p.reduced_motion, p.clock_24h
        );
        for s in &mut self.surfaces {
            s.dirty = true;
        }
    }

    /// Lo elegido en Ajustes que vive en el modelo: se aplica al empezar, al
    /// guardar y cuando cambia el tamaño de la pantalla.
    fn apply_preferences(&mut self, p: &crate::preferences::Desktop) {
        let reduced = self.shell.reduced_motion;
        self.shell.theme = crate::preferences::theme(p);
        self.shell.dock.animate = !reduced;
        self.shell.dock.set_icons(DockState::base_up_to(self.shell.output_width, 10, p.dock_size as f32), p.dock_magnify);
        self.shell.island.configure(p.island_hover, p.island_date, p.island_media, p.notice_secs, crate::island::IslandTab::parse_list(&p.island_tabs), reduced);
        self.launcher_view = crate::launcher::View::from_id(&p.launcher);
        if self.launcher.icon != p.launcher_icons as f32 {
            self.launcher.icon = p.launcher_icons as f32;
            self.launcher.refresh();
        }
        (self.pace, self.dock_bounce, self.dock_hides) = (p.pace(), p.dock_bounce, p.dock_hide);
        if self.browser.as_ref().is_some_and(|old| *old != p.browser) && !p.browser.is_empty() {
            self.pin_browser(&p.browser);
        }
        self.browser = Some(p.browser.clone());
    }

    /// El navegador recién elegido va al dock, junto a Archivos, como el del sistema.
    fn pin_browser(&mut self, id: &str) {
        self.load_catalog();
        let mut ids = self.shell.dock.pinned_ids();
        if ids.iter().any(|i| i == id) || !self.catalog.iter().any(|a| a.id == id) {
            return;
        }
        let at = ids.iter().position(|i| i == "archivos").map_or(0, |i| i + 1);
        ids.insert(at, id.to_string());
        let pinned: Vec<_> = ids.iter().map(|i| (i.clone(), crate::apps::label_for(i, &self.catalog))).collect();
        self.shell.dock.set_pinned(&pinned);
        self.dock_changed();
        eprintln!("{{\"shell\":\"browser-pinned\",\"id\":\"{id}\"}}");
    }

    /// Vuelve a poner los nombres guardados en el idioma nuevo.
    fn relabel(&mut self) {
        self.load_catalog();
        for item in &mut self.shell.dock.items {
            item.label = if item.id == crate::dock::LAUNCHER_ID {
                tr("Aplicaciones").into()
            } else {
                crate::apps::label_for(&item.id, &self.catalog)
            };
        }
        eprintln!("{{\"shell\":\"language\",\"language\":{:?}}}", self.language);
    }

    /// Enseña en la isla el teclado que activó Super + Mayús + Espacio.
    fn reload_keyboard(&mut self) {
        let stamp = crate::keyboards::active_path().and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
        if stamp == self.keyboard_stamp {
            return;
        }
        self.keyboard_stamp = stamp;
        let active = crate::keyboards::active_path()
            .and_then(|p| std::fs::read_to_string(p).ok()?.parse::<usize>().ok())
            .unwrap_or(0);
        let chosen = crate::preferences::cached().1.unwrap_or_default().keyboard;
        // Con un solo teclado no hay nada que anunciar.
        if let Some(id) = chosen.split(',').nth(active).filter(|_| chosen.contains(',')) {
            let name = crate::keyboards::name(id);
            let reduced = self.shell.reduced_motion;
            eprintln!("{{\"shell\":\"keyboard\",\"layout\":{id:?}}}");
            self.shell.island.flash(trf("Teclado: {}", &[&name]), reduced);
            self.surfaces[Kind::Island as usize].dirty = true;
        }
    }

    /// Cambia el estilo del panel y el dock sin reiniciar la sesión: reancla
    /// la superficie del dock y libera o recupera la franja de las islas.
    fn apply_dock_mode(&mut self, mode: DockMode) {
        let wanted = crate::preferences::cached().1.unwrap_or_default().dock_size as f32;
        self.shell.dock.set_mode(mode, DockState::base_up_to(self.shell.output_width, 10, wanted));
        self.close_previews();
        self.dock_press = None;
        self.ghost = None;
        self.bar_hits.clear();
        // Al cambiar de borde, la imagen anterior se vería en el sitio nuevo
        // hasta el siguiente cuadro: se sustituye por un píxel transparente.
        self.blank(Kind::Dock);
        let (anchor, size) = dock_surface(mode);
        let zone = dock_zone(&self.shell.dock, self.dock_hides);
        let dock = &mut self.surfaces[Kind::Dock as usize];
        dock._layer.set_anchor(anchor);
        dock._layer.set_size(size.0, size.1);
        dock._layer.set_exclusive_zone(zone);
        dock.surface.commit();
        let top = &mut self.surfaces[Kind::Island as usize];
        top._layer.set_exclusive_zone(topbar_zone(mode));
        top.surface.commit();
        for s in &mut self.surfaces {
            s.dirty = true;
        }
        eprintln!("{{\"shell\":\"dock-mode\",\"mode\":\"{mode:?}\"}}");
    }

    /// Prepara la superficie sin contenido, sin vidrio y sin puntero; falta el
    /// `commit`. El siguiente cuadro vuelve a anunciar todas sus regiones.
    fn blank(&mut self, kind: Kind) {
        let index = kind as usize;
        let qh = self.qh.clone();
        let slot = self.acquire_buffer(index, 1, 1, &qh);
        let region = self.compositor.create_region(&qh, ());
        let s = &mut self.surfaces[index];
        if let Some(slot) = slot {
            s.buffers[slot].busy = true;
            s.surface.attach(Some(&s.buffers[slot].buffer), 0, 0);
            s.surface.damage_buffer(0, 0, 1, 1);
        }
        s.surface.set_input_region(Some(&region));
        if let Some(effect) = &s.effect {
            effect.set_blur_region(Some(&region));
        }
        region.destroy();
        s.shown = None;
        s.input = None;
        s.input_rects.clear();
        s.glass = None;
    }

    fn shell_restore_enabled(&self)->bool { crate::preferences::cached().1.is_some_and(|p|p.restore_session) }
    fn restore_apps(&mut self) {
        if self.restore_queue.is_none() { return; }
        if !self.shell_restore_enabled(){self.restore_queue=None;return;}
        let observed:Vec<_>=self.toplevels.iter().map(|t|self.dock_id(&t.app_id)).collect();
        let now=Instant::now();let load=self.restore_load.percent(now);
        if let Some(queue)=&mut self.restore_queue {
            let launch=queue.tick(now,&observed,load);
            if queue.done(){self.restore_queue=None;}
            if let Some(crate::session_restore::Launch{app,directory,..})=launch {
                let opened=match &directory {
                    Some(directory)=>crate::launch::launch_terminal(directory),
                    None=>crate::launch::launch_any(&app,&self.catalog),
                };
                if let Err(error)=opened{eprintln!("cairn-shell: restaurar {app}: {error}");}
            }
        }
    }

    fn advance_timers(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_timers).as_secs_f32();
        self.last_timers = now;
        let reduced = self.shell.reduced_motion;
        self.advance_hide(dt);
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
            self.shell.island.flash(tr("Temporizador terminado"), reduced);
        }
        if changed || finished.is_some() {
            self.surfaces[Kind::Island as usize].dirty = true;
        }
        let delay = std::time::Duration::from_secs_f32(crate::previews::SHOW_DELAY_SECS);
        if let Some((app, since)) = self.preview_hover.clone()
            && now.duration_since(since) >= delay
        {
            self.preview_hover = None;
            if self.pointer_on == Some(Kind::Dock) && self.dock_press.is_none() {
                self.open_previews(&app);
            }
        }
        if self.preview_hide_at.is_some_and(|at| now >= at) {
            self.close_previews();
        }
    }

    fn animate(&mut self) {
        let now = Instant::now();
        // Tras el reposo la animación empieza desde su primer cuadro; en marcha,
        // recupera el tiempo de un cuadro lento.
        let limit = if self.animating { 0.1 } else { 1.0 / 60.0 };
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(limit) * self.pace;
        self.last_tick = now;
        let reduced = self.shell.reduced_motion;
        let mut animating = false;
        if self.shell.dock.tick(dt, reduced) {
            self.surfaces[Kind::Dock as usize].dirty = true;
            animating = true;
        }
        if self.shell.island.tick(dt, reduced) {
            self.surfaces[Kind::Island as usize].dirty = true;
            animating = true;
        }
        if self.panel.tick(dt, reduced) {
            self.surfaces[Kind::Launcher as usize].dirty = true;
            animating = true;
        }
        if self.overview.visible() && self.overview.tick(dt, reduced) {
            self.surfaces[Kind::Launcher as usize].dirty = true;
            animating = true;
        }
        if let Some(switcher) = &mut self.switcher
            && switcher.tick(dt, reduced)
        {
            self.surfaces[Kind::Launcher as usize].dirty = true;
            animating = true;
        }
        if self.quick.tick(dt, reduced) {
            self.surfaces[Kind::Launcher as usize].dirty = true;
            animating = true;
        }
        if self.topbar.tick(dt, reduced) | self.indicators.preview.tick(dt, reduced) {
            self.surfaces[Kind::Island as usize].dirty = true;
            animating = true;
        }
        if self.launcher.tick(dt, reduced) {
            self.surfaces[Kind::Launcher as usize].dirty = true;
            animating = true;
        }
        if let Some(ghost) = &mut self.ghost {
            if ghost.tick(dt, reduced) || !ghost.held() {
                self.surfaces[Kind::Ghost as usize].dirty = true;
                animating = true;
            }
            self.settle_ghost();
        }
        self.animating = animating;
    }
}

/// Clasifica un error de la conexión: `Ok(true)` si el compositor la cerró
/// (fin normal de la sesión), `Ok(false)` si es transitorio (socket lleno).
/// Para las ventanas propias (Ajustes, asistente, inicio de sesión):
/// «Resource temporarily unavailable» (EAGAIN) solo indica que el socket no
/// admite más datos ahora mismo; se reintenta en la siguiente vuelta en vez de
/// cerrar la app. Al maximizar llegan muchos eventos a la vez y pasaba.
pub fn retry_later<T, E: std::fmt::Display>(result: Result<T, E>) -> Result<(), String> {
    match result {
        Ok(_) => Ok(()),
        Err(e) if e.to_string().contains("temporarily unavailable") => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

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
    let _manager = globals.bind::<Manager, _, _>(&qh, 1..=2, ()).ok();
    let effects = globals
        .bind::<ExtBackgroundEffectManagerV1, _, _>(&qh, 1..=1, ())
        .ok();
    // Vistas previas: lista estándar de ventanas y captura de su contenido.
    let _ext_list = globals.bind::<ExtList, _, _>(&qh, 1..=1, ()).ok();
    let workspace_manager = globals.bind::<WsManager, _, _>(&qh, 1..=1, ()).ok();
    let capture_sources = globals.bind::<SourceManager, _, _>(&qh, 1..=1, ()).ok();
    let capture_manager = globals.bind::<CaptureManager, _, _>(&qh, 1..=1, ()).ok();
    let cursor_shapes = globals
        .bind::<WpCursorShapeManagerV1, _, _>(&qh, 1..=1, ())
        .ok();

    let preferences = crate::preferences::load();
    let reduced_motion = reduced_motion || preferences.as_ref().is_some_and(|p| p.reduced_motion);
    let mut shell = DesktopShell::new(1920.0, 1080.0, reduced_motion);
    if let Some(p) = &preferences {
        shell.theme = crate::preferences::theme(p);
        let base = shell.dock.base_icon_px;
        shell.dock.set_mode(dock_mode(&p.dock), base);
    }
    let dock_hides = preferences.as_ref().is_some_and(|p| p.dock_hide);
    let plan = build_layer_plan(&shell.dock, dock_hides);
    let sizes = [
        (0, 0),
        dock_surface(shell.dock.mode).1,
        (0, TOPBAR_SURFACE_H),
        (0, 0),
        (0, 0),
        (0, PREVIEWS_SURFACE_H),
        (desktop_render::GHOST_W, desktop_render::GHOST_H),
    ];
    let mut slots: Vec<Option<Surface>> = KINDS.iter().map(|_| None).collect();
    for kind in CREATION_ORDER {
        let (plan, size) = (&plan[kind as usize], sizes[kind as usize]);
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
        slots[kind as usize] = Some(Surface::new(surface, layer, size));
    }
    let mut surfaces: Vec<Surface> = slots.into_iter().map(|s| s.expect("todas las capas creadas")).collect();

    if let Some(manager) = &effects {
        for kind in [Kind::Dock, Kind::Island, Kind::Launcher, Kind::Previews] {
            let s = &mut surfaces[kind as usize];
            s.effect = Some(manager.get_background_effect(&s.surface, &qh, ()));
        }
    }
    // El fundido de la caja lo hace el compositor, si sabe: así el vidrio
    // aparece a la vez que el contenido.
    let fader = globals.bind::<WpAlphaModifierV1, _, _>(&qh, 1..=1, ()).ok();
    if let Some(fader) = &fader {
        let s = &mut surfaces[Kind::Launcher as usize];
        s.alpha = Some(fader.get_surface(&s.surface, &qh, ()));
    }
    eprintln!(
        "{{\"shell\":\"glass\",\"available\":{}}}",
        effects.is_some()
    );
    let mut monitors = monitors::Monitors::new(layer_shell, effects, fader);
    let outputs = globals.contents().with_list(|list| list.iter().filter(|g| g.interface == "wl_output").map(|g| (g.name, g.version)).collect::<Vec<_>>());
    for (id, version) in outputs {
        monitors.connect(globals.registry(), id, version, &qh);
    }

    let mut app = App {
        compositor,
        monitors,
        seat,
        toplevels: Vec::new(),
        shm,
        surfaces,
        shell,
        menu: None,
        terminal_action: None,
        terminal_menu_stamp: terminal_menu_stamp(),
        text,
        pointer_on: None,
        pointer: (0.0, 0.0),
        cursor_shapes,
        cursor_device: None,
        enter_serial: 0,
        shape: None,
        last_tick: Instant::now(),
        animating: false,
        last_timers: Instant::now(),
        prefs_stamp: crate::preferences::stamp(),
        language: crate::i18n::language().id,
        keyboard_stamp: crate::keyboards::active_path().and_then(|p| std::fs::metadata(p).ok()?.modified().ok()),
        hide: [0.0; 3],
        notices: None,
        media: crate::media::spawn(),
        media_choice: String::new(),
        island_hits: Vec::new(),
        bar_hits: Vec::new(),
        clock: local_clock(),
        closed: false,
        frames: 0,
        catalog: crate::games::catalog(),
        unknown_apps: Default::default(),
        launcher: Default::default(),
        launcher_hits: Vec::new(),
        launcher_press: None,
        launcher_stamp: launcher_stamp(),
        power_menu_stamp: power_menu_stamp(),
        hotkeys: crate::hotkeys::Reader::new(),
        console: None,
        system_updates: Vec::new(),
        system_updates_read: None,
        launcher_view: Default::default(),
        ghost: None,
        ghost_home: None,
        pace: 1.0,
        dock_bounce: true,
        dock_hides,
        dock_press: None,
        keyboard: None,
        qh: qh.clone(),
        next_toplevel: 0,
        ext_toplevels: Vec::new(),
        capture_sources,
        capture_manager,
        captures: Vec::new(),
        previews: None,
        preview_hits: Vec::new(),
        preview_hover: None,
        preview_hide_at: None,
        _workspace_manager: workspace_manager,
        workspace_group: None,
        workspaces: Vec::new(),
        panel: Default::default(),
        overview: Default::default(),
        switcher: None,
        recent: Vec::new(),
        battery_alerts: Default::default(),
        desktop_hidden: Vec::new(),
        snip: None,
        fingers: false,
        rehearse_at: Some(Instant::now() + std::time::Duration::from_secs(4)),
        panel_layout: None,
        panel_rows: Vec::new(),
        restore_queue: None,
        restore_load: Default::default(),
        window_spaces: Vec::new(),
        workspace_previews: HashMap::new(),
        mini_wallpaper: None,
        topbar: crate::topbar::TopbarState::new(),
        indicators: crate::indicators::Monitor::spawn(),
        topbar_layout: crate::topbar::layout(1920.0, 220.0, 1, 0.0),
        controls: crate::controls::spawn().map_err(|e| eprintln!("cairn-shell: controles: {e}")).ok(),
        bluetooth: crate::bluetooth::Client::spawn(),
        bluetooth_state: crate::bluetooth::Panel::default(),
        status: Default::default(),
        quick: Default::default(),
        quick_layout: None,
        clipboard: crate::clipboard::load(),
        clipboard_read: None,
        update_logged: None,
        quick_icon: Rect::new(0.0, 0.0, 0.0, 0.0),
        quick_confirm: None,
        quick_drag: None,
        quick_hold: None,
        do_not_disturb: do_not_disturb_path().is_some_and(|p| p.exists()),
        playing: None,
        island_hovering: false,
        topbar_window: Default::default(),
        scratch: Vec::new(),
        reclaim_heap: false,
        transparency: preferences.as_ref().map_or(cairn_theme::DEFAULT_TRANSPARENCY_PCT, |p| p.transparency),
        browser: None,
    };
    app.apply_preferences(&preferences.unwrap_or_default());
    let watch = watch_preferences();
    crate::app_icons::register_catalog(&app.catalog);
    let own: Vec<&str> = app
        .catalog
        .iter()
        .filter(|a| crate::app_icons::image(&a.id, 48).is_some())
        .map(|a| a.id.as_str())
        .collect();
    eprintln!("{{\"shell\":\"app-icons\",\"own\":{own:?}}}");
    app.load_dock();
    eprintln!("{{\"shell\":\"started\",\"surfaces\":7}}");
    // Primer inicio tras instalar: la Tienda descarga las apps elegidas y muestra el avance.
    if crate::pending_apps::exists() {
        match crate::launch::launch("tienda") {
            Ok(_) => eprintln!("{{\"shell\":\"pending-apps\",\"store\":true}}"),
            Err(e) => eprintln!("{{\"shell\":\"pending-apps\",\"error\":{e:?}}}"),
        }
    }

    {
        let (tx, rx) = std::sync::mpsc::channel();
        if let Ok((wake, read)) = std::os::unix::net::UnixStream::pair()
            && read.set_nonblocking(true).is_ok()
        {
            crate::notify_server::spawn(tx, wake);
            app.notices = Some((rx, read));
        }
    }
    // «Mostrar en la carpeta» de las demás apps.
    crate::explorer::bus::spawn();

    if app.shell_restore_enabled() {
        use std::os::unix::fs::MetadataExt;
        let socket = std::env::var_os("WAYLAND_DISPLAY").map(std::path::PathBuf::from);
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
        if let (Some(socket),Some(runtime))=(socket,runtime) {
            let socket=if socket.is_absolute(){socket}else{runtime.join(socket)};
            let peer=std::os::unix::net::UnixStream::connect(&socket).ok()
                .and_then(|stream|rustix::net::sockopt::socket_peercred(&stream).ok()).map(|cred|cred.pid.as_raw_nonzero().get());
            let identity=peer.and_then(|pid|{
                let stat=std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
                let started=stat.rsplit_once(") ")?.1.split_whitespace().nth(19)?;
                let boot=std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
                let meta=std::fs::metadata(&socket).ok()?;
                Some(format!("{}:{pid}:{started}:{}:{}",boot.trim(),meta.dev(),meta.ino()))
            }).unwrap_or_default();
            let marker=runtime.join("cairn-session-restored");
            if !identity.is_empty() && std::fs::read_to_string(&marker).unwrap_or_default()!=identity {
                let windows=crate::session_restore::path().map_or_else(Vec::new,|path|crate::session_restore::load(&path));
                let apps=crate::session_restore::Launch::list(windows.iter().map(|w|(w,app.dock_id(&w.app))).filter(|(_,id)| app.catalog.iter().any(|a|a.id==*id)));
                let _=std::fs::write(marker,identity);
                app.restore_queue=Some(crate::session_restore::Queue::new(apps,Instant::now()));
            }
        }
    }
    let mut announced = false;
    while !app.closed {
        app.advance_timers();
        app.restore_apps();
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
            let mut fds = vec![rustix::event::PollFd::new(
                &fd,
                rustix::event::PollFlags::IN,
            )];
            if let Some(wake) = &app.indicators.wake {
                fds.push(rustix::event::PollFd::new(wake, rustix::event::PollFlags::IN));
            }
            if let Some((_, wake)) = &app.notices {
                fds.push(rustix::event::PollFd::new(wake, rustix::event::PollFlags::IN));
            }
            if let Some(controls) = &app.controls {
                fds.push(rustix::event::PollFd::new(&controls.wake, rustix::event::PollFlags::IN));
            }
            if let Some(watch) = &watch {
                fds.push(rustix::event::PollFd::new(watch, rustix::event::PollFlags::IN));
            }
            // Con retardos, cuentas atrás o animaciones en curso, despierta cada 20 ms.
            let timeout = if app.shell.island.wants_timers()
                || app.hide_animating()
                || app.preview_hover.is_some()
                || app.preview_hide_at.is_some()
            {
                rustix::event::Timespec {
                    tv_sec: 0,
                    tv_nsec: 20_000_000,
                }
            } else if app.restore_queue.is_some() {
                rustix::event::Timespec { tv_sec: 0, tv_nsec: 250_000_000 }
            } else {
                rustix::event::Timespec { tv_sec: 1, tv_nsec: 0 }
            };
            let timeout = match crate::wallpaper::delay() {
                Some(d) if d.as_secs() == 0 && (timeout.tv_sec > 0 || i64::from(d.subsec_nanos()) < timeout.tv_nsec) =>
                    rustix::event::Timespec { tv_sec: 0, tv_nsec: i64::from(d.subsec_nanos()).max(5_000_000) },
                _ => timeout,
            };
            let ready = rustix::event::poll(&mut fds, Some(&timeout)).unwrap_or(0);
            let wayland_ready = !fds[0].revents().is_empty();
            drop(fds);
            if ready > 0
                && wayland_ready
                && let Err(error) = guard.read()
                && connection_closed(error)?
            {
                break;
            }
        }
        if let Some(watch) = &watch {
            // Solo interesa despertar: lo que cambió se mira después.
            let mut buffer = [std::mem::MaybeUninit::uninit(); 1024];
            let mut reader = rustix::fs::inotify::Reader::new(watch, &mut buffer);
            while reader.next().is_ok() {}
        }
        let mut media = None;
        while let Ok(players) = app.media.updates.try_recv() { media = Some(players); }
        if let Some(players) = media {
            let current = app.shell.island.player.as_ref().map_or("", |p| p.bus.as_str());
            let selected = players.iter().find(|p| p.bus == app.media_choice).cloned()
                .or_else(|| crate::media::selected(&players, current));
            if selected != app.shell.island.player || players != app.shell.island.players {
                let old = app.shell.island.player.as_ref().map(|p| (&p.bus, &p.title, p.playing));
                let new = selected.as_ref().map(|p| (&p.bus, &p.title, p.playing));
                if old != new {
                    eprintln!("{{\"shell\":\"media\",\"player\":{:?},\"title\":{:?},\"playing\":{}}}", selected.as_ref().map(|p| p.bus.as_str()).unwrap_or(""), selected.as_ref().map(|p| p.title.as_str()).unwrap_or(""), selected.as_ref().is_some_and(|p| p.playing));
                }
                app.shell.island.players = players;
                app.shell.island.player = selected;
                app.surfaces[Kind::Island as usize].dirty = true;
            }
        }
        if crate::wallpaper::delay().is_some_and(|d| d.is_zero()) {
            app.surfaces[Kind::Wallpaper as usize].dirty = true;
        }
        if app.indicators.poll() { app.surfaces[Kind::Island as usize].dirty = true; }
        app.drain_notices();
        app.drain_controls();
        app.reload_preferences();
        app.reload_keyboard();
        app.terminal_menu();
        app.launcher_request();
        app.power_menu_request();
        app.hotkeys();
        app.system_updates();
        app.poll_clipboard();
        app.drain_bluetooth();
        app.rehearse();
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
        let wide = app.clock.0.contains(' ');
        if app.shell.island.wide_clock != wide {
            app.shell.island.wide_clock = wide;
            let reduced = app.shell.reduced_motion;
            app.shell.island.sync_targets(reduced);
            app.surfaces[Kind::Island as usize].dirty = true;
        }
    }
    Ok(())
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
                let current = app.surfaces[*kind as usize]._layer == *layer;
                let s = match app.monitors.waiting(layer) {
                    Some(waiting) if !current => waiting,
                    _ if current => &mut app.surfaces[*kind as usize],
                    _ => return,
                };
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
                        let mode = app.shell.dock.mode;
                        app.shell = DesktopShell::new(w, h, reduced);
                        let base = app.shell.dock.base_icon_px;
                        app.shell.dock.set_mode(mode, base);
                        app.apply_preferences(&crate::preferences::load().unwrap_or_default());
                        // Lo que ya estaba al entrar aparece colocado, sin desfile.
                        app.shell.dock.animate = false;
                        app.load_dock();
                        app.shell.dock.animate = !reduced;
                        for s in &mut app.surfaces {
                            s.dirty = true;
                        }
                    }
                }
            }
            zwlr_layer_surface_v1::Event::Closed => app.layer_closed(layer, *kind),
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

impl Dispatch<WlBuffer, usize> for App {
    fn event(
        app: &mut Self,
        released: &WlBuffer,
        event: wl_buffer::Event,
        surface: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event
            // Por identidad: las posiciones cambian al descartar búferes.
            && let Some(buffer) = app.surfaces[*surface].buffers.iter_mut().find(|b| b.buffer == *released)
        {
            buffer.busy = false;
            let (w, h) = app.render_size(KINDS[*surface]);
            let s = &mut app.surfaces[*surface];
            let count = s.buffers.len();
            s.buffers.retain(|b| {
                let keep = b.busy || (b.width == w && b.height == h);
                if !keep { b.buffer.destroy(); }
                keep
            });
            if count != s.buffers.len() { s.shown = None; }
        } else if let Some(buffer) = app.monitors.waiting_buffer(released) {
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
                app.pointer_on = KINDS
                    .into_iter()
                    .find(|k| app.surfaces[*k as usize].surface == surface);
                app.pointer = (surface_x, surface_y);
                if app.pointer_on == Some(Kind::Previews) {
                    app.preview_hide_at = None;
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
                if app.pointer_on == Some(Kind::Island) && app.island_hovering {
                    app.shell.island.pointer_leave();
                    app.island_hovering = false;
                }
                if app.pointer_on == Some(Kind::Island) {
                    let reduced = app.shell.reduced_motion;
                    let open = app.panel.open;
                    app.indicators.preview.hover(None, reduced);
                    app.topbar.set_tray_hover(None, &app.topbar_layout, reduced);
                    app.topbar.set_switcher_hover(false, open, reduced);
                    app.topbar.set_logo_hover(false, reduced);
                    app.surfaces[Kind::Island as usize].dirty = true;
                }
                if app.pointer_on == Some(Kind::Dock) && app.shell.dock.drag.is_none() {
                    let reduced = app.shell.reduced_motion;
                    app.shell.dock.set_pointer_axis(None, reduced);
                    app.shell.dock.set_pressed(None);
                    app.dock_press = None;
                    app.surfaces[Kind::Dock as usize].dirty = true;
                }
                if matches!(app.pointer_on, Some(Kind::Dock | Kind::Previews)) {
                    app.preview_hover = None;
                    app.schedule_hide_previews();
                }
                // Durante un arrastre el compositor mantiene el foco del puntero
                // en el dock (agarre implícito), así que no se pierde aquí.
                app.pointer_on = None;
            }
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Released),
                ..
            } if app.snip.as_ref().is_some_and(|s| s.press.is_some()) => {
                let choice = app.snip.as_mut().map(|s| s.release());
                app.finish_snip(choice);
            }
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Released),
                ..
            } => {
                if app.shell.dock.set_pressed(None) {
                    app.surfaces[Kind::Dock as usize].dirty = true;
                }
                let carried = app.shell.dock.drag.is_some();
                app.dock_release();
                app.launcher_release();
                if carried {
                    // La mano se abre al soltar, sin esperar a otro movimiento.
                    app.set_shape(Shape::Default);
                }
                if app.quick_drag.take().is_some() {
                    app.pointer_moved();
                }
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } if app.pointer_on == Some(Kind::Launcher) && app.quick.open == Some(Panel::Clipboard) => {
                // La rueda recorre el historial.
                if value.abs() >= 1.0 {
                    app.clipboard.select(if value > 0.0 { 1 } else { -1 });
                    app.surfaces[Kind::Launcher as usize].dirty = true;
                }
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } if app.pointer_on == Some(Kind::Launcher) && app.quick.open.is_some() => {
                // La rueda sobre un deslizador lo mueve de 5 en 5.
                let level = match app.quick.hover {
                    control_panel::Hit::Brightness => app.status.brightness,
                    control_panel::Hit::Volume => app.status.volume.map(|v| v.percent),
                    _ => None,
                };
                if let Some(level) = level {
                    let next = if value > 0.0 { level.saturating_sub(5) } else { (level + 5).min(100) };
                    app.slide(app.quick.hover, Some(next));
                }
            }
            wl_pointer::Event::AxisSource { axis_source: WEnum::Value(source) } => {
                app.fingers = source == wl_pointer::AxisSource::Finger;
            }
            // Dos dedos en la caja de apps: la página los sigue, de lado o hacia abajo.
            wl_pointer::Event::Axis { axis: WEnum::Value(axis), value, .. }
                if app.fingers && app.over_launcher() && {
                    // De lado la hoja va pegada a los dedos: hacia la izquierda, la siguiente.
                    let by = value as f32;
                    let (dx, dy) = if axis == wl_pointer::Axis::HorizontalScroll { (-by, 0.0) } else { (0.0, by) };
                    app.launcher.swipe(dx, dy)
                } =>
            {
                app.surfaces[Kind::Launcher as usize].dirty = true;
            }
            wl_pointer::Event::AxisStop { .. } if app.launcher.swipe_end() => {
                eprintln!("{{\"shell\":\"launcher-page\",\"page\":{}}}", app.launcher.page);
                app.surfaces[Kind::Launcher as usize].dirty = true;
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(_),
                value,
                ..
            } if (app.pointer_on == Some(Kind::Launcher) || app.over_launcher()) && value.abs() >= 1.0 => {
                let key = if value > 0.0 {
                    crate::launcher::LauncherKey::PageDown
                } else {
                    crate::launcher::LauncherKey::PageUp
                };
                app.launcher_key(key);
                eprintln!("{{\"shell\":\"launcher-page\",\"page\":{}}}", app.launcher.page);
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
                app.dock_press_start()
            }
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Launcher) && app.snip.is_some() => {
                if let Some(snip) = &mut app.snip {
                    snip.press = Some(snip.pointer);
                }
            }
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Launcher) && app.switcher.is_some() => {
                let (x, y) = (app.pointer.0 as f32, app.pointer.1 as f32);
                let hit = app.switcher.as_ref().and_then(|s| s.hit(x, y));
                if let (Some(i), Some(s)) = (hit, &mut app.switcher) {
                    s.selected = i;
                }
                app.close_switcher(hit.is_some());
            }
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Launcher) && app.overview.open => app.overview_click(),
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Launcher) && app.quick.open.is_some() => app.quick_click(),
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Launcher) && app.panel.open => app.spaces_click(),
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Launcher) => app.launcher_click(),
            wl_pointer::Event::Button {
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if app.pointer_on == Some(Kind::Previews) => app.preview_click(),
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
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: WlRegion);
delegate_noop!(App: WlShmPool);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: ZwlrLayerShellV1);
delegate_noop!(App: WpAlphaModifierV1);
delegate_noop!(App: WpAlphaModifierSurfaceV1);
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
        use crate::launcher::LauncherKey;
        match event {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                // SAFETY: el compositor entrega un descriptor de solo lectura con
                // el mapa de teclado de `size` bytes.
                if let Ok(Some(map)) = unsafe {
                    xkb::Keymap::new_from_fd(
                        &context,
                        fd,
                        size as usize,
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                } {
                    app.keyboard = Some(xkb::State::new(&map));
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(state) = &mut app.keyboard {
                    state.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
                // Selector de ventanas: al soltar Alt (o Super) se va a la elegida.
                // El selector tiene el teclado, así que no depende del compositor.
                if app.switcher.is_some()
                    && let Some(state) = &app.keyboard
                {
                    let held = |name| state.mod_name_is_active(name, xkb::STATE_MODS_DEPRESSED);
                    if !held(xkb::MOD_NAME_ALT) && !held(xkb::MOD_NAME_LOGO) {
                        app.close_switcher(true);
                    }
                }
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                if app.switcher.is_some() {
                    // Esc cancela; Intro elige; las flechas recorren.
                    match key {
                        1 => app.close_switcher(false),
                        28 | 96 => app.close_switcher(true),
                        105 | 103 => app.switcher_step(true),
                        106 | 108 => app.switcher_step(false),
                        _ => {}
                    }
                    return;
                }
                if matches!(key, 28 | 96) && app.quick.open == Some(Panel::Confirm) {
                    app.accept_power();
                    return;
                }
                if key == 57 && app.quick.open == Some(Panel::Confirm) {
                    app.toggle_reopen();
                    return;
                }
                if key == 1 && app.quick.open.is_some() {
                    app.set_quick(None);
                    return;
                }
                if app.quick.open == Some(Panel::Clipboard) {
                    let key = match key {
                        14 => LauncherKey::Backspace,
                        28 | 96 => LauncherKey::Enter,
                        103 => LauncherKey::Up,
                        108 => LauncherKey::Down,
                        104 => LauncherKey::PageUp,
                        109 => LauncherKey::PageDown,
                        _ => LauncherKey::Text(
                            app.keyboard.as_ref().map(|s| s.key_get_utf8(xkb::Keycode::new(key + 8))).unwrap_or_default(),
                        ),
                    };
                    app.clipboard_key(key);
                    return;
                }
                if key == 1 && app.panel.open {
                    app.set_spaces_panel(false);
                    return;
                }
                if app.snip.is_some() {
                    // Esc cancela; Intro toma la pantalla completa.
                    if key == 1 {
                        app.finish_snip(None);
                    } else if key == 28 || key == 96 {
                        app.finish_snip(Some(crate::snip::Choice::Screen));
                    }
                    return;
                }
                if app.overview.open {
                    // Esc cierra; Intro abre la ventana bajo el puntero o la primera.
                    if key == 1 {
                        app.set_overview(false);
                    } else if key == 28 {
                        app.overview_activate(match app.overview.hover {
                            Some(crate::window_overview::Hit::Window(i) | crate::window_overview::Hit::Close(i)) => i,
                            _ => 0,
                        });
                    }
                    return;
                }
                if key == 1 && app.menu.take().is_some() {
                    app.surfaces[Kind::Menu as usize].dirty = true;
                    eprintln!("{{\"shell\":\"context-menu-closed\",\"reason\":\"escape\"}}");
                    return;
                }
                if !app.launcher.open {
                    return;
                }
                let key = match key {
                    1 => LauncherKey::Escape,
                    14 => LauncherKey::Backspace,
                    28 | 96 => LauncherKey::Enter,
                    103 => LauncherKey::Up,
                    108 => LauncherKey::Down,
                    105 => LauncherKey::Left,
                    106 => LauncherKey::Right,
                    104 => LauncherKey::PageUp,
                    109 => LauncherKey::PageDown,
                    15 if app.keyboard.as_ref().is_some_and(|s| s.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE)) => {
                        LauncherKey::BackTab
                    }
                    15 => LauncherKey::Tab,
                    _ => {
                        let text = app
                            .keyboard
                            .as_ref()
                            .map(|s| s.key_get_utf8(xkb::Keycode::new(key + 8)))
                            .unwrap_or_default();
                        LauncherKey::Text(text)
                    }
                };
                app.launcher_key(key);
            }
            _ => {}
        }
    }
}

impl App {
    /// Refleja en el dock las apps con ventanas; las que no están fijadas
    /// aparecen en su propia sección, tras el separador.
    fn update_running_apps(&mut self) {
        // La isla izquierda muestra la app y el título activos.
        let window = self.active_window();
        if window != self.topbar_window {
            self.topbar_window = window;
            self.surfaces[Kind::Island as usize].dirty = true;
        }
        // Una app recién instalada abre su ventana antes de que se mire el catálogo.
        let known: Vec<String> = self.toplevels.iter().map(|t| t.app_id.clone()).filter(|a| !a.is_empty()).collect();
        for app_id in known {
            let id = self.dock_id(&app_id);
            if crate::launch::desktop_id(&id).is_none()
                && !self.catalog.iter().any(|a| a.id == id)
                && self.unknown_apps.insert(app_id)
            {
                self.load_catalog();
            }
        }
        let mut running: Vec<(String, String, bool)> = Vec::new();
        for top in &self.toplevels {
            // Los diálogos del sistema hablan en nombre de otra app.
            if top.app_id.is_empty() || top.app_id == crate::DIALOG_APP_ID {
                continue;
            }
            let id = self.dock_id(&top.app_id);
            match running.iter_mut().find(|(r, _, _)| *r == id) {
                Some(entry) => entry.2 &= top.minimized,
                None => {
                    // Sin entrada de escritorio: el `app_id` suele ser el nombre del icono.
                    if !self.catalog.iter().any(|a| a.id == id) {
                        crate::app_icons::register(&id, &top.app_id);
                    }
                    let label = crate::apps::label_for(&id, &self.catalog);
                    running.push((id, label, top.minimized));
                }
            }
        }
        let before = self.shell.dock.items.len();
        let changed = self.shell.dock.sync_running(&running);
        for id in &changed {
            let state = running.iter().find(|(r, _, _)| r == id);
            eprintln!(
                "{{\"shell\":\"dock-state\",\"app\":{id:?},\"running\":{},\"minimized\":{},\"pinned\":{}}}",
                state.is_some(),
                state.is_some_and(|s| s.2),
                self.shell.dock.pinned_ids().contains(id)
            );
        }
        if !changed.is_empty() || before != self.shell.dock.items.len() {
            self.surfaces[Kind::Dock as usize].dirty = true;
        }
        self.publish_icon_rects();
        if let Some(app) = self.previews.as_ref().map(|p| p.app.clone())
            && self.windows_of(&app).is_empty()
        {
            self.close_previews();
        }
    }

    /// Indica al compositor dónde está el icono de cada ventana (relativo a la
    /// superficie del dock) para animar el minimizado hacia él.
    fn publish_icon_rects(&mut self) {
        let output = self.output();
        let (ox, oy) = self.origin(Kind::Dock);
        let surface = self.surfaces[Kind::Dock as usize].surface.clone();
        for index in 0..self.toplevels.len() {
            let id = self.dock_id(&self.toplevels[index].app_id);
            let rect = self
                .shell
                .dock
                .index_of(&id)
                .and_then(|i| self.shell.dock.icon_rect(output, i))
                .map(|r| {
                    (
                        (r.x - ox).round() as i32,
                        (r.y - oy).round() as i32,
                        r.w.round() as i32,
                        r.h.round() as i32,
                    )
                });
            let top = &mut self.toplevels[index];
            if top.icon == rect || top.app_id.is_empty() {
                continue;
            }
            if let Some(handle) = &top.handle {
                let (x, y, w, h) = rect.unwrap_or((0, 0, 0, 0));
                handle.set_rectangle(&surface, x, y, w, h);
                top.icon = rect;
            }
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
            // Una ventana nueva (del dock, del buscador o de otra app) cierra la vista.
            app.set_overview(false);
            app.next_toplevel += 1;
            app.toplevels.push(Toplevel {
                id: app.next_toplevel,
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
                let active = flags.contains(&2);
                if active && !top.active {
                    let id = top.id;
                    app.recent.retain(|w| *w != id);
                    app.recent.insert(0, id);
                }
                top.active = active;
                // 0: maximizada; 3: pantalla completa (wlr-foreign-toplevel).
                let fullscreen = flags.contains(&3);
                top.maximized = flags.contains(&0) || fullscreen;
                if std::mem::replace(&mut top.fullscreen, fullscreen) != fullscreen {
                    app.surfaces[Kind::Dock as usize].dirty = true;
                    app.surfaces[Kind::Island as usize].dirty = true;
                }
            }
            handle::Event::OutputEnter { output } => top.output = Some(output),
            handle::Event::OutputLeave { output } => {
                top.output.take_if(|o| *o == output);
            }
            handle::Event::Done => app.update_running_apps(),
            handle::Event::Closed => {
                let id = app.toplevels[index].id;
                app.overview.remove(id);
                app.recent.retain(|w| *w != id);
                if let Some(switcher) = &mut app.switcher {
                    switcher.remove(id);
                    app.surfaces[Kind::Launcher as usize].dirty = true;
                }
                app.toplevels.remove(index);
                handle.destroy();
                app.update_running_apps();
            }
            _ => {}
        }
    }
}

// ── Vistas previas: lista de ventanas y captura ─────────────────────────────

impl Dispatch<ExtList, ()> for App {
    fn event(
        app: &mut Self,
        _: &ExtList,
        event: ext_list::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_list::Event::Toplevel { toplevel } = event {
            app.ext_toplevels.push(ExtToplevel {
                handle: toplevel,
                identifier: String::new(),
                app_id: String::new(),
                title: String::new(),
            });
        }
    }
    wayland_client::event_created_child!(App, ExtList, [ext_list::EVT_TOPLEVEL_OPCODE => (ExtHandle, ())]);
}

impl Dispatch<ExtHandle, ()> for App {
    fn event(
        app: &mut Self,
        handle: &ExtHandle,
        event: ext_handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(index) = app.ext_toplevels.iter().position(|e| e.handle == *handle) else {
            return;
        };
        match event {
            ext_handle::Event::Identifier { identifier } => {
                app.ext_toplevels[index].identifier = identifier
            }
            ext_handle::Event::AppId { app_id } => app.ext_toplevels[index].app_id = app_id,
            ext_handle::Event::Title { title } => app.ext_toplevels[index].title = title,
            ext_handle::Event::Closed => {
                app.ext_toplevels.remove(index);
                handle.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<WsManager, ()> for App {
    fn event(
        app: &mut Self,
        _: &WsManager,
        event: ws_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ws_manager::Event::Done = event {
            app.surfaces[Kind::Island as usize].dirty = true;
        }
    }
    wayland_client::event_created_child!(App, WsManager, [
        ws_manager::EVT_WORKSPACE_GROUP_OPCODE => (WsGroup, ()),
        ws_manager::EVT_WORKSPACE_OPCODE => (WsHandle, ()),
    ]);
}

impl Dispatch<WsGroup, ()> for App {
    fn event(
        app: &mut Self,
        group: &WsGroup,
        event: ws_group::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ws_group::Event::Capabilities { .. } => app.workspace_group = Some(group.clone()),
            ws_group::Event::WorkspaceEnter { workspace } => {
                if !app.workspaces.iter().any(|s| s.handle == workspace) {
                    app.workspaces.push(ShellWorkspace {
                        handle: workspace,
                        id: String::new(),
                        name: String::new(),
                        active: false,
                    });
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WsHandle, ()> for App {
    fn event(
        app: &mut Self,
        handle: &WsHandle,
        event: ws_handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let i = app.workspaces.iter().position(|s| s.handle == *handle);
        match event {
            ws_handle::Event::Id { id } => {
                if let Some(i) = i {
                    app.workspaces[i].id = id;
                } else {
                    app.workspaces.push(ShellWorkspace {
                        handle: handle.clone(),
                        id,
                        name: String::new(),
                        active: false,
                    });
                }
            }
            ws_handle::Event::Name { name } => {
                if let Some(i) = i {
                    app.workspaces[i].name = name;
                } else {
                    app.workspaces.push(ShellWorkspace {
                        handle: handle.clone(),
                        id: String::new(),
                        name,
                        active: false,
                    });
                }
            }
            ws_handle::Event::State {
                state: WEnum::Value(state),
            } => {
                if let Some(i) = i {
                    app.workspaces[i].active = state.contains(ws_handle::State::Active);
                }
            }
            ws_handle::Event::Removed => {
                app.workspaces.retain(|s| s.handle != *handle);
                handle.destroy();
            }
            _ => {}
        }
        app.surfaces[Kind::Island as usize].dirty = true;
        if app.panel.visible() {
            app.refresh_window_spaces();
            app.surfaces[Kind::Dock as usize].dirty = true;
            app.surfaces[Kind::Launcher as usize].dirty = true;
        }
    }
}

impl Dispatch<CaptureSession, String> for App {
    fn event(
        app: &mut Self,
        _: &CaptureSession,
        event: capture_session::Event,
        key: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(job) = app.captures.iter_mut().find(|j| j.key == *key) else {
            return;
        };
        match event {
            capture_session::Event::BufferSize { width, height } => {
                job.size = Some((width, height))
            }
            capture_session::Event::ShmFormat {
                format: WEnum::Value(format),
            } => {
                // ARGB conserva la transparencia de las esquinas; XRGB solo si es lo único.
                if format == wl_shm::Format::Argb8888
                    || (format == wl_shm::Format::Xrgb8888 && job.format.is_none())
                {
                    job.format = Some(format);
                }
            }
            capture_session::Event::Done => app.request_frame(key),
            capture_session::Event::Stopped => app.finish_capture(key),
            _ => {}
        }
    }
}

impl Dispatch<CaptureFrame, String> for App {
    fn event(
        app: &mut Self,
        _: &CaptureFrame,
        event: capture_frame::Event,
        key: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            capture_frame::Event::Ready => app.capture_ready(key),
            capture_frame::Event::Failed { reason } => {
                eprintln!(
                    "{{\"shell\":\"preview-failed\",\"reason\":{:?}}}",
                    format!("{reason:?}")
                );
                app.finish_capture(key);
            }
            _ => {}
        }
    }
}

delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: SourceManager);
delegate_noop!(App: CaptureManager);
delegate_noop!(App: CaptureSource);

#[cfg(test)]
mod topbar_tests {
    use super::*;

    #[test]
    fn topbar_reserves_its_row_and_leaves_room_for_the_open_island() {
        let plan = build_layer_plan(&DesktopShell::new(1440.0, 900.0, true).dock, false);
        assert_eq!(plan[2].namespace, "cairn-topbar");
        assert_eq!(plan[2].exclusive_zone, crate::topbar::EXCLUSIVE_ZONE);
        let open = crate::island::ISLAND_TOP_MARGIN + crate::island::ISLAND_OPEN_HEIGHT;
        assert!(TOPBAR_SURFACE_H as f32 >= open);
    }
}

#[cfg(test)]
mod window_identity_tests {
    use super::WorkspaceWindow;

    fn window(line: &str) -> WorkspaceWindow {
        WorkspaceWindow::parse(line).unwrap()
    }

    #[test]
    fn dos_ventanas_con_el_mismo_titulo_no_se_confunden() {
        let one = window("workspace-1\t1\tTerminal\t~\t0\t0\t800\t600\taaa");
        let two = window("workspace-2\t2\tTerminal\t~\t0\t0\t800\t600\tbbb");
        assert!(one.is(Some("aaa"), "Terminal", "~") && !two.is(Some("aaa"), "Terminal", "~"));
        // El título puede ir por detrás en una de las listas: manda el identificador.
        assert!(two.is(Some("bbb"), "Terminal", "otro"));
    }

    #[test]
    fn una_pestana_oculta_no_es_ninguna_ventana_del_dock() {
        let hidden = window("workspace-1\t1\tTerminal\t~\t0\t0\t800\t600\t");
        assert!(!hidden.is(Some("aaa"), "Terminal", "~") && !hidden.is(None, "Terminal", "~"));
    }

    #[test]
    fn sin_identificador_se_usan_app_y_titulo() {
        let old = window("workspace-1\t1\tTerminal\t~\t0\t0\t800\t600");
        assert!(old.is(Some("aaa"), "Terminal", "~") && !old.is(Some("aaa"), "Terminal", "otro"));
        assert!(WorkspaceWindow::parse("ok").is_none());
    }
}
