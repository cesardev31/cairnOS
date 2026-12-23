//! Los tres paneles de la isla derecha: centro de control, energía y
//! privacidad. Nacen de su icono con el mismo vidrio que los escritorios.
//!
//! [`layout`] decide qué hay en el panel según lo que tiene el equipo y dónde va
//! cada cosa; [`draw`] y los clics usan ese mismo resultado.
use crate::controls::{Level, Power, Profile, Sensor, Status, duration};
use crate::desktop_render::{TextPainter, TextStyle};
use crate::i18n::{tr, trf};
use crate::paint::{Canvas, Color, Rect, Shadow};
use cairn_theme::motion::{MotionSpec, SpringIntegrator};

const PAD: f32 = 14.0;
const GAP: f32 = 8.0;
const RADIUS: f32 = 22.0;
const SLIDER_H: f32 = 38.0;
const ROW_H: f32 = 44.0;
const TILE_H: f32 = 84.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Control,
    Power,
    Privacy,
    /// Pregunta antes de cerrar las aplicaciones, en el centro de la pantalla.
    Confirm,
    /// Historial del portapapeles (Super + V).
    Clipboard,
    /// Batería: nivel, estado, modo de energía y acceso a sus ajustes.
    Battery,
}

impl Panel {
    fn width(self) -> f32 {
        match self {
            Self::Control => 372.0,
            Self::Power => 264.0,
            Self::Privacy => 320.0,
            Self::Confirm => 400.0,
            Self::Clipboard => crate::clipboard::CLIPBOARD_PANEL_WIDTH_PX,
            Self::Battery => 300.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    DoNotDisturb,
    Dark,
    Microphone,
    Wifi,
    Bluetooth,
    /// Elegir red: abre Ajustes en su sección.
    OpenNetwork,
    Brightness,
    Volume,
    Mute,
    Output(u32),
    Profile(Profile),
    OpenMonitor,
    /// Ajustes → Energía.
    OpenEnergy,
    StopSharing,
    Power(Power),
    Cancel,
    Confirm(Power),
    /// Casilla de la pregunta: volver a abrir las ventanas al entrar.
    Reopen,
    /// Vuelve a copiar una entrada del historial.
    ClipCopy(u64),
    ClipPin(u64),
    ClipRemove(u64),
    /// Vacía lo que no está fijado.
    ClipClear,
    Inside,
    Outside,
}

/// Lo que enseña el panel además del estado del equipo.
pub struct View<'a> {
    pub status: &'a Status,
    pub dark: bool,
    pub do_not_disturb: bool,
    /// Acción por la que pregunta [`Panel::Confirm`].
    pub confirm: Option<Power>,
    /// Casilla marcada en esa pregunta.
    pub reopen: bool,
    /// Adaptador Bluetooth y equipos, si el equipo lo tiene.
    pub bluetooth: Option<&'a crate::bluetooth::Report>,
    /// Historial del portapapeles y la hora (ms) para decir «hace 5 min».
    pub clipboard: Option<(&'a crate::clipboard::ClipboardPanel, u64)>,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Tile { icon: &'static str, title: String, detail: String, on: bool },
    Slider { icon: &'static str, value: u8, dim: bool },
    Label(String),
    Choice { icon: &'static str, label: String, on: bool },
    Segment { icon: &'static str, label: String, on: bool },
    Track,
    Info { icon: &'static str, title: String, detail: String },
    Power { icon: &'static str, label: String },
    Question { icon: &'static str, title: String, detail: String },
    Sensor { sensor: Sensor, title: String, detail: String },
    Button(String),
    Danger(String),
    Check { label: String, on: bool },
    Title(String),
    /// Botón pequeño con icono; apagado si no hay nada que hacer.
    Small { icon: &'static str, label: String, enabled: bool },
    Search { query: String, placeholder: String },
    Clip { id: u64, text: String, lines: usize, meta: String, selected: bool },
    ClipIcon { id: u64, icon: &'static str, on: bool },
    Empty(String),
    /// Pila grande con el nivel, que se llena al abrir el panel.
    Battery { percent: u8, charging: bool, full: bool, detail: String },
}

#[derive(Debug, Clone, PartialEq)]
struct Item {
    rect: Rect,
    kind: Kind,
    hit: Hit,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub panel: Panel,
    /// Panel en la salida; los elementos van en coordenadas del panel.
    pub rect: Rect,
    anchor: (f32, f32),
    items: Vec<Item>,
    /// Primera entrada del portapapeles que cabe; las de antes quedan arriba.
    pub clip_start: usize,
}

pub fn sensor_icon(sensor: Sensor) -> &'static str {
    match sensor {
        Sensor::Microphone => "Mic",
        Sensor::Camera => "Video",
        Sensor::Screen => "ScreenShare",
    }
}

pub fn sensor_color(sensor: Sensor) -> Color {
    Color::hex(match sensor {
        Sensor::Microphone => 0xffa94d,
        Sensor::Camera => 0x5ee08a,
        Sensor::Screen => 0xc59bff,
    })
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1u64 << 30) as f64)
}

/// Coloca los elementos del panel uno debajo de otro.
struct Stack {
    width: f32,
    y: f32,
    items: Vec<Item>,
}

impl Stack {
    fn row(&mut self, height: f32, kind: Kind, hit: Hit) -> Rect {
        let rect = Rect::new(PAD, self.y, self.width - PAD * 2.0, height);
        self.items.push(Item { rect, kind, hit });
        self.y += height + GAP;
        rect
    }

    /// Reparte `kinds` en una sola fila.
    fn columns(&mut self, height: f32, gap: f32, inset: f32, kinds: Vec<(Kind, Hit)>) {
        let n = kinds.len().max(1) as f32;
        let w = (self.width - (PAD + inset) * 2.0 - gap * (n - 1.0)) / n;
        for (i, (kind, hit)) in kinds.into_iter().enumerate() {
            let rect = Rect::new(PAD + inset + i as f32 * (w + gap), self.y, w, height);
            self.items.push(Item { rect, kind, hit });
        }
        self.y += height + GAP;
    }
}

fn control(stack: &mut Stack, view: &View) {
    let s = view.status;
    let state = |on: bool| tr(if on { "Activado" } else { "Desactivado" }).to_owned();
    let mut tiles = vec![
        (Kind::Tile {
            icon: if view.do_not_disturb { "BellOff" } else { "Bell" },
            title: tr("No molestar").into(),
            detail: state(view.do_not_disturb),
            on: view.do_not_disturb,
        }, Hit::DoNotDisturb),
        (Kind::Tile { icon: "Moon", title: tr("Modo oscuro").into(), detail: state(view.dark), on: view.dark }, Hit::Dark),
    ];
    if let Some(mic) = s.microphone {
        tiles.push((Kind::Tile {
            icon: if mic.muted { "MicOff" } else { "Mic" },
            title: tr("Micrófono").into(),
            detail: tr(if mic.muted { "Silenciado" } else { "Disponible" }).into(),
            on: !mic.muted,
        }, Hit::Microphone));
    }
    if let Some(wifi) = &s.wifi {
        use cairn_wifi::Link;
        let detail = match wifi.link {
            _ if !wifi.enabled => tr("Desactivado").into(),
            Link::Connected => wifi.name.clone(),
            Link::Connecting => tr("Conectando…").into(),
            Link::Idle => tr("Sin conexión").into(),
        };
        tiles.insert(0, (Kind::Tile {
            icon: if wifi.enabled { "Wifi" } else { "WifiOff" },
            title: "Wi-Fi".into(),
            detail,
            on: wifi.enabled,
        }, Hit::Wifi));
    }
    if let Some(bt) = view.bluetooth.filter(|b| b.adapter) {
        let on = bt.powered && !bt.blocked;
        let detail = match bt.connected() {
            Some(d) if on => d.name.clone(),
            _ => state(on),
        };
        let at = usize::from(s.wifi.is_some());
        tiles.insert(at, (Kind::Tile { icon: "Bluetooth", title: "Bluetooth".into(), detail, on }, Hit::Bluetooth));
    }
    // Cuatro no caben en una fila sin cortar sus nombres.
    let per_row = if tiles.len() > 3 { 2 } else { 3 };
    while !tiles.is_empty() {
        let rest = tiles.split_off(per_row.min(tiles.len()));
        stack.columns(TILE_H, GAP, 0.0, std::mem::replace(&mut tiles, rest));
    }
    if s.wifi.as_ref().is_some_and(|w| w.enabled) {
        stack.row(ROW_H, Kind::Info { icon: "Wifi", title: tr("Redes Wi-Fi").into(), detail: tr("Elegir red").into() }, Hit::OpenNetwork);
    }
    if let Some(value) = s.brightness {
        stack.row(SLIDER_H, Kind::Slider { icon: "Sun", value, dim: false }, Hit::Brightness);
        stack.y -= GAP;
    }
    if let Some(Level { percent, muted }) = s.volume {
        let silent = muted || percent == 0;
        stack.row(SLIDER_H, Kind::Slider { icon: if silent { "VolumeX" } else { "Volume2" }, value: percent, dim: muted }, Hit::Volume);
    } else if s.brightness.is_some() {
        stack.y += GAP;
    }
    if s.outputs.len() > 1 {
        stack.row(16.0, Kind::Label(tr("Salida de sonido").into()), Hit::Inside);
        for output in &s.outputs {
            let name = output.label.to_lowercase();
            let icon = if name.contains("hdmi") || name.contains("displayport") {
                "Monitor"
            } else if ["headphone", "headset", "auricular", "casco"].iter().any(|w| name.contains(w)) {
                "Headphones"
            } else {
                "Speaker"
            };
            stack.row(34.0, Kind::Choice { icon, label: output.label.clone(), on: output.active }, Hit::Output(output.id));
            stack.y -= GAP - 3.0;
        }
        stack.y += GAP - 3.0;
    }
    if !s.profiles.is_empty() {
        stack.row(16.0, Kind::Label(tr("Energía").into()), Hit::Inside);
        let track = stack.row(40.0, Kind::Track, Hit::Inside);
        stack.y = track.y + 4.0;
        let segments = s.profiles.iter().map(|p| {
            (Kind::Segment { icon: p.icon(), label: tr(p.label()).into(), on: s.profile == Some(*p) }, Hit::Profile(*p))
        }).collect();
        stack.columns(32.0, 2.0, 4.0, segments);
        stack.y = track.y + track.h + GAP;
    }
    // La batería tiene su propio panel; sin ella lo útil es la carga del equipo.
    if let Some((cpu, used, total)) = s.load.filter(|_| s.battery.is_none()) {
        stack.row(ROW_H, Kind::Info {
            icon: "Activity",
            title: trf("Procesador {} %", &[&cpu]),
            detail: trf("Memoria {} de {} GB", &[&gigabytes(used), &gigabytes(total)]),
        }, Hit::OpenMonitor);
    }
    if let Some(up) = s.wired {
        stack.row(ROW_H, Kind::Info {
            icon: "Cable",
            title: tr("Red por cable").into(),
            detail: tr(if up { "Conectada" } else { "Sin conexión" }).into(),
        }, Hit::Inside);
    }
}

/// Qué dice la batería: estado y tiempo, si el equipo lo calcula.
fn battery_detail(b: &crate::controls::Battery) -> String {
    if b.full {
        return tr("Conectada · cargada").to_owned();
    }
    match (b.charging, b.minutes) {
        (true, Some(m)) => trf("Cargando · llena en {}", &[&duration(m)]),
        (true, None) => tr("Cargando").into(),
        (false, Some(m)) => trf("Con batería · quedan {}", &[&duration(m)]),
        (false, None) => tr("Con batería").into(),
    }
}

fn battery(stack: &mut Stack, view: &View) {
    let s = view.status;
    let Some(b) = s.battery else { return };
    stack.row(104.0, Kind::Battery { percent: b.percent, charging: b.charging, full: b.full, detail: battery_detail(&b) }, Hit::Inside);
    if !s.profiles.is_empty() {
        stack.row(16.0, Kind::Label(tr("Modo de energía").into()), Hit::Inside);
        let track = stack.row(40.0, Kind::Track, Hit::Inside);
        stack.y = track.y + 4.0;
        let segments = s.profiles.iter().map(|p| {
            (Kind::Segment { icon: p.icon(), label: tr(p.label()).into(), on: s.profile == Some(*p) }, Hit::Profile(*p))
        }).collect();
        stack.columns(32.0, 2.0, 4.0, segments);
        stack.y = track.y + track.h + GAP;
    }
    stack.row(36.0, Kind::Power { icon: "Settings", label: tr("Opciones de energía").into() }, Hit::OpenEnergy);
}

fn power(stack: &mut Stack, view: &View) {
    for action in view.status.power_actions() {
        stack.row(ROW_H, Kind::Power { icon: action.icon(), label: tr(action.label()).into() }, Hit::Power(action));
        stack.y -= GAP - 4.0;
    }
    stack.y += GAP - 4.0;
}

fn confirm(stack: &mut Stack, view: &View) {
    let Some(action) = view.confirm else { return };
    let title = match action {
        Power::LogOut => "¿Cerrar tu sesión?",
        Power::Restart => "¿Reiniciar el equipo?",
        _ => "¿Apagar el equipo?",
    };
    stack.y += 8.0;
    stack.row(112.0, Kind::Question {
        icon: action.icon(),
        title: tr(title).into(),
        detail: tr("Se cerrarán las aplicaciones. Guarda tu trabajo.").into(),
    }, Hit::Inside);
    stack.row(34.0, Kind::Check { label: tr("Reabrir las ventanas al entrar").into(), on: view.reopen }, Hit::Reopen);
    stack.y += 6.0;
    stack.columns(42.0, 10.0, 0.0, vec![
        (Kind::Button(tr("Cancelar").into()), Hit::Cancel),
        (Kind::Danger(tr(action.label()).into()), Hit::Confirm(action)),
    ]);
}

fn privacy(stack: &mut Stack, view: &View) {
    let s = view.status;
    stack.row(16.0, Kind::Label(tr("En uso ahora").into()), Hit::Inside);
    for sensor in s.privacy.active() {
        let (title, apps) = match sensor {
            Sensor::Microphone => (tr("Micrófono"), s.privacy.microphone.join(", ")),
            Sensor::Camera => (tr("Cámara"), s.privacy.camera.join(", ")),
            Sensor::Screen => (tr("Pantalla"), tr("Se está compartiendo").to_owned()),
        };
        stack.row(52.0, Kind::Sensor { sensor, title: title.into(), detail: apps }, Hit::Inside);
        let button = match sensor {
            Sensor::Microphone => s.microphone.map(|m| (tr(if m.muted { "Activar" } else { "Silenciar" }), Hit::Microphone)),
            Sensor::Screen => Some((tr("Dejar de compartir"), Hit::StopSharing)),
            // La cámara la suelta la aplicación que la usa.
            Sensor::Camera => None,
        };
        if let Some((label, hit)) = button {
            stack.row(34.0, Kind::Button(label.into()), hit);
        }
    }
}

/// Caracteres que caben, más o menos, en una línea de una entrada.
const CLIP_CHARS: usize = 40;
const CLIP_LINE: f32 = 17.0;

/// Líneas (1–3) que ocupa un texto copiado, como `WebkitLineClamp: 3`.
fn clip_lines(text: &str) -> usize {
    let mut n = 0;
    for line in text.trim_end().split('\n') {
        n += line.chars().count().div_ceil(CLIP_CHARS).max(1);
        if n >= 3 {
            return 3;
        }
    }
    n.max(1)
}

/// Portapapeles: título, «Vaciar», buscador y las entradas que caben a partir
/// de la elegida. Devuelve la primera entrada mostrada.
fn clipboard(stack: &mut Stack, view: &View, output_h: f32) -> usize {
    let Some((clip, now)) = view.clipboard else { return 0 };
    let head = stack.row(28.0, Kind::Title(tr("Portapapeles").into()), Hit::Inside);
    let enabled = clip.has_unpinned();
    let small = Rect::new(head.x + head.w - 84.0, head.y, 84.0, 28.0);
    stack.items.push(Item {
        rect: small,
        kind: Kind::Small { icon: "Trash2", label: tr("Vaciar").into(), enabled },
        hit: if enabled { Hit::ClipClear } else { Hit::Inside },
    });
    stack.row(32.0, Kind::Search { query: clip.query.clone(), placeholder: tr("Buscar en el historial").into() }, Hit::Inside);
    let list = clip.visible_entries();
    if list.is_empty() {
        let text = if clip.query.is_empty() { "Copia texto (Ctrl+C) y aparecerá aquí." } else { "Sin resultados." };
        stack.row(110.0, Kind::Empty(tr(text).into()), Hit::Inside);
        return 0;
    }
    let max = (output_h - 200.0).clamp(120.0, 330.0);
    let heights: Vec<f32> = list.iter().map(|e| clip_lines(&e.text) as f32 * CLIP_LINE + 31.0).collect();
    let selected = clip.selected.min(list.len() - 1);
    let fits = |start: usize| -> usize {
        let (mut used, mut n) = (0.0, 0);
        for h in &heights[start..] {
            if n > 0 && used + h > max {
                break;
            }
            used += h + 6.0;
            n += 1;
        }
        n
    };
    // La elegida siempre se ve.
    let mut start = clip.scroll.min(selected).min(list.len() - 1);
    while start < selected && start + fits(start) <= selected {
        start += 1;
    }
    let count = fits(start);
    for entry in &list[start..start + count] {
        let lines = clip_lines(&entry.text);
        let height = lines as f32 * CLIP_LINE + 31.0;
        // Lo que no cabe en tres líneas no hace falta llevarlo al dibujo.
        let text: String = entry.text.chars().take(CLIP_CHARS * 4 + 40).collect();
        let meta = format!(
            "{} · {}",
            crate::clipboard::relative_time(entry.timestamp_ms, now),
            trf("{} caracteres", &[&entry.text.chars().count()]),
        );
        let row = stack.row(height, Kind::Clip {
            id: entry.id,
            text,
            lines,
            meta,
            selected: list.get(selected).is_some_and(|e| e.id == entry.id),
        }, Hit::ClipCopy(entry.id));
        stack.y -= GAP - 6.0;
        let pin = Rect::new(row.x + row.w - 58.0, row.y + 6.0, 24.0, 24.0);
        let close = Rect::new(row.x + row.w - 30.0, row.y + 6.0, 24.0, 24.0);
        stack.items.push(Item { rect: pin, kind: Kind::ClipIcon { id: entry.id, icon: "Pin", on: entry.pinned }, hit: Hit::ClipPin(entry.id) });
        stack.items.push(Item { rect: close, kind: Kind::ClipIcon { id: entry.id, icon: "X", on: false }, hit: Hit::ClipRemove(entry.id) });
    }
    stack.y += GAP - 6.0;
    if start + count < list.len() || start > 0 {
        let more = trf("Mostrando {} de {}", &[&(start + count), &list.len()]);
        stack.row(14.0, Kind::Label(more), Hit::Inside);
    }
    start
}

/// `icon`: icono del que nace. `above`: el panel va encima (barra inferior).
pub fn layout(panel: Panel, view: &View, output: (f32, f32), icon: Rect, above: bool) -> Layout {
    let width = panel.width().min(output.0 - 24.0);
    let mut stack = Stack { width, y: PAD, items: Vec::new() };
    let mut clip_start = 0;
    match panel {
        Panel::Control => control(&mut stack, view),
        Panel::Power => power(&mut stack, view),
        Panel::Privacy => privacy(&mut stack, view),
        Panel::Confirm => confirm(&mut stack, view),
        Panel::Clipboard => clip_start = clipboard(&mut stack, view, output.1),
        Panel::Battery => battery(&mut stack, view),
    }
    let height = stack.y - GAP + PAD;
    if panel == Panel::Confirm {
        let rect = Rect::new(((output.0 - width) * 0.5).round(), ((output.1 - height) * 0.5).round(), width, height);
        return Layout { panel, rect, anchor: (output.0 * 0.5, output.1 * 0.5), items: stack.items, clip_start };
    }
    let x = (icon.x + icon.w * 0.5 - width * 0.5).clamp(12.0, (output.0 - width - 12.0).max(12.0));
    let y = if above { icon.y - height - 16.0 } else { icon.y + icon.h + 14.0 };
    Layout {
        panel,
        rect: Rect::new(x, y.max(8.0), width, height),
        anchor: (icon.x + icon.w * 0.5, icon.y + icon.h * 0.5),
        items: stack.items,
        clip_start,
    }
}

/// Zona de arrastre de un deslizador dentro de su fila.
fn slider_track(row: Rect) -> Rect {
    Rect::new(row.x + 44.0, row.y + row.h * 0.5 - 3.0, row.w - 44.0 - 46.0, 6.0)
}

fn inside(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

impl Layout {
    pub fn hit(&self, x: f32, y: f32) -> Hit {
        if !inside(&self.rect, x, y) {
            return Hit::Outside;
        }
        let (x, y) = (x - self.rect.x, y - self.rect.y);
        // El último dibujado está encima (los segmentos, sobre su carril).
        match self.items.iter().rev().find(|i| inside(&i.rect, x, y)) {
            // El icono del volumen silencia; el resto de la fila es el deslizador.
            Some(item) if item.hit == Hit::Volume && x < item.rect.x + 38.0 => Hit::Mute,
            Some(item) => item.hit,
            None => Hit::Inside,
        }
    }

    /// Valor (0–100) de un deslizador con el puntero en `x`.
    pub fn slider_value(&self, slider: Hit, x: f32) -> Option<u8> {
        let row = self.items.iter().find(|i| i.hit == slider && matches!(i.kind, Kind::Slider { .. }))?;
        let track = slider_track(row.rect);
        let t = (x - self.rect.x - track.x) / track.w;
        Some((t.clamp(0.0, 1.0) * 100.0).round() as u8)
    }

    /// Centro de una zona, para las pruebas.
    pub fn center(&self, hit: Hit) -> Option<(f32, f32)> {
        let r = self.items.iter().find(|i| i.hit == hit)?.rect;
        Some((self.rect.x + r.x + r.w * 0.5, self.rect.y + r.y + r.h * 0.5))
    }
}

/// Apertura y resalte animados.
#[derive(Debug, Clone)]
pub struct Anim {
    pub open: Option<Panel>,
    /// Panel que se ve; al cerrar sigue siendo el último.
    pub shown: Panel,
    pub progress: SpringIntegrator,
    pub hover: Hit,
    pub hover_t: SpringIntegrator,
}

impl Default for Anim {
    fn default() -> Self {
        Self {
            open: None,
            shown: Panel::Control,
            progress: SpringIntegrator::new(0.0, MotionSpec::DESKTOP_PANEL),
            hover: Hit::Outside,
            hover_t: SpringIntegrator::new(0.0, MotionSpec::TOGGLE),
        }
    }
}

impl Anim {
    pub fn set(&mut self, open: Option<Panel>, reduced: bool) {
        if let Some(panel) = open {
            if self.open.is_some() && self.shown != panel {
                // De un panel a otro: el nuevo nace en su icono.
                self.progress.value = 0.35;
                self.progress.velocity = 0.0;
            }
            self.shown = panel;
        }
        self.open = open;
        self.progress.set_target(if open.is_some() { 1.0 } else { 0.0 }, reduced);
        self.hover = Hit::Outside;
    }

    pub fn set_hover(&mut self, hit: Hit, reduced: bool) -> bool {
        if hit == self.hover {
            return false;
        }
        self.hover = hit;
        self.hover_t.value = 0.0;
        self.hover_t.velocity = 0.0;
        self.hover_t.set_target(1.0, reduced);
        true
    }

    pub fn visible(&self) -> bool {
        self.open.is_some() || self.progress.value > 0.01
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let a = self.progress.step(dt, reduced);
        let b = self.hover_t.step(dt, reduced);
        a || b
    }
}

fn style(size_px: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px, weight, display: false, color }
}

fn fit(text: &mut dyn TextPainter, value: &str, s: TextStyle, limit: f32) -> String {
    if text.measure(value, s) <= limit {
        return value.to_owned();
    }
    let mut chars: Vec<char> = value.chars().collect();
    while chars.pop().is_some() {
        let c = chars.iter().collect::<String>().trim_end().to_owned() + "…";
        if text.measure(&c, s) <= limit {
            return c;
        }
    }
    String::new()
}

/// Parte `value` en hasta `max` líneas que caben en `width`; la última acaba
/// en «…» si sobra texto.
fn wrap(text: &mut dyn TextPainter, value: &str, s: TextStyle, width: f32, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cut = false;
    'lines: for para in value.trim_end().split('\n') {
        let mut line = String::new();
        for ch in para.replace('\t', "    ").chars() {
            line.push(ch);
            if text.measure(&line, s) > width {
                line.pop();
                if out.len() + 1 == max {
                    cut = true;
                    out.push(line);
                    break 'lines;
                }
                // Corta en el último espacio si lo hay.
                let rest = match line.rfind(' ') {
                    Some(i) if i > 0 => {
                        let rest = line[i + 1..].to_owned();
                        line.truncate(i);
                        rest
                    }
                    _ => String::new(),
                };
                out.push(std::mem::replace(&mut line, rest));
                line.push(ch);
            }
        }
        if out.len() == max {
            cut = true;
            break;
        }
        out.push(line);
    }
    if out.len() > max {
        out.truncate(max);
        cut = true;
    }
    if cut && let Some(last) = out.last_mut() {
        *last = fit(text, &format!("{last}…"), s, width);
        if !last.ends_with('…') {
            last.push('…');
        }
    }
    out
}

/// Dibuja el panel; devuelve su vidrio (rectángulo y radio).
pub fn draw(canvas: &mut Canvas, layout: &Layout, anim: &Anim, accent: Color, text: &mut dyn TextPainter) -> (Rect, f32) {
    let p = anim.progress.value.clamp(0.0, 1.05);
    let alpha = p.min(1.0);
    let r = layout.rect;
    if layout.panel == Panel::Confirm {
        // El resto de la pantalla se apaga: lo único que hay que hacer es responder.
        let veil = Color::new(0.01, 0.01, 0.05, 0.50 * alpha);
        canvas.fill_rect(Rect::new(0.0, 0.0, canvas.width as f32, canvas.height as f32), veil);
    }
    let mut panel = Canvas::new(r.w.ceil() as usize + 1, r.h.ceil() as usize + 1);
    draw_body(&mut panel, layout, anim, p, accent, text);
    let scale = 0.86 + 0.14 * p;
    let (ax, ay) = layout.anchor;
    let shown = Rect::new(ax + (r.x - ax) * scale, ay + (r.y - ay) * scale, r.w * scale, r.h * scale);
    let radius = RADIUS * scale;
    for (y, blur, spread, a) in [(24.0, 56.0, -10.0, 0.46), (2.0, 6.0, 0.0, 0.25)] {
        canvas.drop_shadow(shown, radius, Shadow { offset_x: 0.0, offset_y: y, blur, spread, color: Color::BLACK.with_alpha(a * alpha) });
    }
    let size = Rect::new(shown.x, shown.y, panel.width as f32 * scale, panel.height as f32 * scale);
    canvas.draw_canvas_scaled(&panel, size, alpha);
    (shown, radius)
}

fn draw_body(c: &mut Canvas, layout: &Layout, anim: &Anim, p: f32, accent: Color, text: &mut dyn TextPainter) {
    let r = Rect::new(0.0, 0.0, layout.rect.w, layout.rect.h);
    let (top, bottom) = (Color::new(0.12, 0.13, 0.30, 0.80), Color::new(0.05, 0.055, 0.15, 0.88));
    c.fill_rounded_with(r, RADIUS, |t| bottom.mix(top, t));
    c.inset_highlight(r, RADIUS, Color::WHITE.with_alpha(0.22));
    c.stroke_rounded(r, RADIUS, 1.0, Color::WHITE.with_alpha(0.12));
    c.radial_glow(r.w * 0.82, 0.0, r.w * 0.5, accent.with_alpha(0.16), &[(0.0, 1.0), (1.0, 0.0)]);
    c.mask_rounded(r, RADIUS, 1.0);
    let white = Color::WHITE;
    let light = accent.mix(white, 0.62);
    let red = Color::hex(0xe5484d);
    for (i, item) in layout.items.iter().enumerate() {
        // Entrada escalonada de arriba abajo.
        let t = ((p * 1.3 - i as f32 * 0.03 - 0.15) / 0.85).clamp(0.0, 1.0);
        let b = Rect::new(item.rect.x, item.rect.y + (1.0 - t) * 8.0, item.rect.w, item.rect.h);
        let hovered = anim.hover == item.hit && !matches!(item.hit, Hit::Inside | Hit::Outside);
        let h = if hovered { anim.hover_t.value.clamp(0.0, 1.0) } else { 0.0 };
        let ink = |a: f32| white.with_alpha(a * t);
        let cy = b.y + b.h * 0.5;
        let card = |c: &mut Canvas, radius: f32, a: f32| {
            c.fill_rounded(b, radius, white.with_alpha((a + h * 0.05) * t));
            c.inset_highlight(b, radius, white.with_alpha((0.06 + h * 0.08) * t));
        };
        let lit = |c: &mut Canvas, radius: f32| {
            c.drop_shadow(b, radius, Shadow { offset_x: 0.0, offset_y: 6.0, blur: 16.0, spread: -6.0, color: accent.with_alpha(0.55 * t) });
            c.fill_rounded_with(b, radius, |v| accent.mix(light, v * 0.8 + h * 0.2).with_alpha(t));
            c.inset_highlight(b, radius, white.with_alpha(0.28 * t));
        };
        match &item.kind {
            Kind::Tile { icon, title, detail, on } => {
                if *on { lit(c, 16.0) } else { card(c, 16.0, 0.07) }
                crate::icon::draw(c, icon, Rect::new(b.x + 12.0, b.y + 12.0, 19.0, 19.0), 1.8, ink(0.95));
                let ts = style(12.5, 650.0, ink(1.0));
                let title = fit(text, title, ts, b.w - 22.0);
                text.draw(c, b.x + 12.0, b.y + b.h - 26.0, &title, ts);
                let ds = style(11.0, 500.0, ink(0.72));
                let detail = fit(text, detail, ds, b.w - 22.0);
                text.draw(c, b.x + 12.0, b.y + b.h - 11.0, &detail, ds);
            }
            Kind::Slider { icon, value, dim } => {
                if item.hit == Hit::Volume && anim.hover == Hit::Mute {
                    c.fill_circle(b.x + 17.0, cy, 15.0, ink(0.12));
                }
                crate::icon::draw(c, icon, Rect::new(b.x + 8.0, cy - 9.0, 18.0, 18.0), 1.8, ink(0.85));
                let track = slider_track(b);
                c.fill_rounded(track, 3.0, ink(0.16));
                let x = track.x + track.w * f32::from(*value) / 100.0;
                let fill = Rect::new(track.x, track.y, (x - track.x).max(6.0), track.h);
                c.fill_rounded_with(fill, 3.0, |v| if *dim { ink(0.35) } else { accent.mix(light, v).with_alpha(t) });
                let knob = 9.0 + h;
                c.drop_shadow(Rect::new(x - knob, cy - knob, knob * 2.0, knob * 2.0), knob, Shadow { offset_x: 0.0, offset_y: 2.0, blur: 6.0, spread: 0.0, color: Color::BLACK.with_alpha(0.4 * t) });
                c.fill_circle(x, cy, knob, ink(1.0));
                let s = style(12.0, 600.0, ink(0.65));
                let label = value.to_string();
                let w = text.measure(&label, s);
                text.draw(c, b.x + b.w - 6.0 - w, cy + 4.5, &label, s);
            }
            Kind::Label(label) => {
                let s = style(11.5, 650.0, ink(0.50));
                let label = fit(text, label, s, b.w - 8.0);
                text.draw(c, b.x + 4.0, b.y + 12.0, &label, s);
            }
            Kind::Choice { icon, label, on } => {
                if *on || h > 0.0 {
                    c.fill_rounded(b, 11.0, ink(if *on { 0.11 } else { 0.07 * h }));
                }
                crate::icon::draw(c, icon, Rect::new(b.x + 10.0, cy - 8.0, 16.0, 16.0), 1.8, ink(0.85));
                let s = style(12.5, if *on { 650.0 } else { 500.0 }, ink(if *on { 1.0 } else { 0.75 }));
                let label = fit(text, label, s, b.w - 70.0);
                text.draw(c, b.x + 36.0, cy + 4.5, &label, s);
                if *on {
                    crate::icon::draw(c, "Check", Rect::new(b.x + b.w - 26.0, cy - 7.5, 15.0, 15.0), 2.2, light.with_alpha(t));
                }
            }
            Kind::Track => {
                c.fill_rounded(b, 14.0, Color::BLACK.with_alpha(0.22 * t));
                c.stroke_rounded(b, 14.0, 1.0, ink(0.07));
            }
            Kind::Segment { icon, label, on } => {
                if *on {
                    lit(c, 11.0);
                } else if h > 0.0 {
                    c.fill_rounded(b, 11.0, ink(0.08 * h));
                }
                let s = style(12.0, if *on { 650.0 } else { 550.0 }, ink(if *on { 1.0 } else { 0.72 }));
                let label = fit(text, label, s, b.w - 22.0);
                let w = text.measure(&label, s);
                let x = b.x + (b.w - w - 18.0) * 0.5;
                crate::icon::draw(c, icon, Rect::new(x, cy - 7.0, 14.0, 14.0), 1.9, s.color);
                text.draw(c, x + 18.0, cy + 4.3, &label, s);
            }
            Kind::Info { icon, title, detail } => {
                card(c, 14.0, 0.05);
                crate::icon::draw(c, icon, Rect::new(b.x + 12.0, cy - 8.5, 17.0, 17.0), 1.8, ink(0.85));
                let ts = style(12.5, 600.0, ink(0.95));
                let w = text.draw(c, b.x + 40.0, cy + 4.5, title, ts);
                let ds = style(12.0, 500.0, ink(0.60));
                let detail = fit(text, detail, ds, b.w - 40.0 - w - 28.0);
                let dw = text.measure(&detail, ds);
                text.draw(c, b.x + b.w - 14.0 - dw, cy + 4.5, &detail, ds);
            }
            Kind::Power { icon, label } => {
                if h > 0.0 {
                    c.fill_rounded(b, 14.0, ink(0.10 * h));
                }
                crate::icon::draw(c, icon, Rect::new(b.x + 14.0, cy - 9.0, 18.0, 18.0), 1.8, ink(0.92));
                let s = style(13.5, 600.0, ink(0.98));
                let label = fit(text, label, s, b.w - 56.0);
                text.draw(c, b.x + 46.0, cy + 4.8, &label, s);
            }
            Kind::Question { icon, title, detail } => {
                let cx = b.x + b.w * 0.5;
                c.fill_circle(cx, b.y + 24.0, 24.0, red.with_alpha(0.20 * t));
                crate::icon::draw(c, icon, Rect::new(cx - 11.0, b.y + 13.0, 22.0, 22.0), 2.0, Color::hex(0xff8a8a).with_alpha(t));
                let ts = TextStyle { size_px: 18.0, weight: 700.0, display: true, color: ink(1.0) };
                let w = text.measure(title, ts);
                text.draw(c, cx - w * 0.5, b.y + 76.0, title, ts);
                let ds = style(13.0, 500.0, ink(0.68));
                let detail = fit(text, detail, ds, b.w);
                let w = text.measure(&detail, ds);
                text.draw(c, cx - w * 0.5, b.y + 100.0, &detail, ds);
            }
            Kind::Check { label, on } => {
                // La casilla y su texto van centrados, como el resto de la pregunta.
                let s = style(13.0, 550.0, ink(if *on || h > 0.0 { 0.95 } else { 0.75 }));
                let label = fit(text, label, s, b.w - 40.0);
                let x = b.x + (b.w - text.measure(&label, s) - 28.0) * 0.5;
                let mark = Rect::new(x, cy - 9.0, 18.0, 18.0);
                if *on {
                    c.fill_rounded(mark, 6.0, light.with_alpha(t));
                    crate::icon::draw(c, "Check", Rect::new(x + 3.0, cy - 6.0, 12.0, 12.0), 2.8, Color::hex(0x14163a).with_alpha(t));
                } else {
                    c.fill_rounded(mark, 6.0, ink(0.06 + 0.08 * h));
                    c.stroke_rounded(mark, 6.0, 1.4, ink(0.45));
                }
                text.draw(c, x + 28.0, cy + 4.6, &label, s);
            }
            Kind::Danger(label) => {
                c.drop_shadow(b, 12.0, Shadow { offset_x: 0.0, offset_y: 6.0, blur: 16.0, spread: -6.0, color: red.with_alpha(0.5 * t) });
                c.fill_rounded(b, 12.0, red.mix(white, 1.0 - h * 0.12).with_alpha(0.92 * t));
                c.inset_highlight(b, 12.0, white.with_alpha(0.22 * t));
                let s = style(13.0, 650.0, ink(1.0));
                let w = text.measure(label, s);
                text.draw(c, b.x + (b.w - w) * 0.5, cy + 4.6, label, s);
            }
            Kind::Sensor { sensor, title, detail } => {
                let color = sensor_color(*sensor);
                c.fill_circle(b.x + 22.0, cy, 18.0, color.with_alpha(0.20 * t));
                crate::icon::draw(c, sensor_icon(*sensor), Rect::new(b.x + 13.0, cy - 9.0, 18.0, 18.0), 1.9, color.with_alpha(t));
                text.draw(c, b.x + 52.0, cy - 3.0, title, style(13.5, 650.0, ink(1.0)));
                let ds = style(12.0, 500.0, ink(0.65));
                let detail = fit(text, detail, ds, b.w - 58.0);
                text.draw(c, b.x + 52.0, cy + 14.0, &detail, ds);
            }
            Kind::Title(title) => {
                let ts = TextStyle { size_px: 15.0, weight: 700.0, display: true, color: ink(1.0) };
                text.draw(c, b.x + 2.0, cy + 5.0, title, ts);
            }
            Kind::Small { icon, label, enabled } => {
                let a = if *enabled { 1.0 } else { 0.4 };
                c.fill_rounded(b, b.h * 0.5, white.with_alpha((0.10 + h * 0.06) * t * a));
                c.inset_highlight(b, b.h * 0.5, white.with_alpha(0.08 * t * a));
                let s = style(12.0, 600.0, ink(0.92 * a));
                let w = text.measure(label, s);
                let x = b.x + (b.w - w - 18.0) * 0.5;
                crate::icon::draw(c, icon, Rect::new(x, cy - 6.5, 13.0, 13.0), 1.9, s.color);
                text.draw(c, x + 18.0, cy + 4.2, label, s);
            }
            Kind::Search { query, placeholder } => {
                c.fill_rounded(b, b.h * 0.5, Color::BLACK.with_alpha(0.22 * t));
                c.stroke_rounded(b, b.h * 0.5, 1.0, accent.mix(white, 0.4).with_alpha(0.45 * t));
                crate::icon::draw(c, "Search", Rect::new(b.x + 12.0, cy - 6.5, 13.0, 13.0), 1.9, ink(0.55));
                let (value, s) = if query.is_empty() {
                    (placeholder.as_str(), style(12.5, 500.0, ink(0.45)))
                } else {
                    (query.as_str(), style(12.5, 500.0, ink(0.95)))
                };
                let value = fit(text, value, s, b.w - 48.0);
                let w = text.draw(c, b.x + 32.0, cy + 4.4, &value, s);
                // Cursor: se escribe directamente, sin pulsar en el campo.
                let x = if query.is_empty() { b.x + 32.0 } else { b.x + 33.0 + w };
                c.fill_rect(Rect::new(x, cy - 7.0, 1.5, 14.0), light.with_alpha(0.9 * t));
            }
            Kind::Clip { id, text: value, lines, meta, selected } => {
                let row_hover = matches!(anim.hover, Hit::ClipCopy(i) | Hit::ClipPin(i) | Hit::ClipRemove(i) if i == *id);
                let hv = if row_hover { anim.hover_t.value.clamp(0.0, 1.0) } else { 0.0 };
                c.fill_rounded(b, 12.0, white.with_alpha((0.06 + hv * 0.05 + if *selected { 0.05 } else { 0.0 }) * t));
                c.inset_highlight(b, 12.0, white.with_alpha((0.06 + hv * 0.06) * t));
                if *selected {
                    c.stroke_rounded(b, 12.0, 1.2, light.with_alpha(0.65 * t));
                }
                let s = style(12.5, 500.0, ink(0.95));
                let wrapped = wrap(text, value, s, b.w - 12.0 - 64.0, *lines);
                for (n, line) in wrapped.iter().enumerate() {
                    text.draw(c, b.x + 12.0, b.y + 20.0 + n as f32 * CLIP_LINE, line, s);
                }
                let ms = style(10.5, 500.0, ink(0.55));
                let meta = fit(text, meta, ms, b.w - 24.0);
                text.draw(c, b.x + 12.0, b.y + b.h - 9.0, &meta, ms);
            }
            Kind::ClipIcon { id, icon, on } => {
                let row_hover = matches!(anim.hover, Hit::ClipCopy(i) | Hit::ClipPin(i) | Hit::ClipRemove(i) if i == *id);
                let selected = layout.items.iter().any(|i| matches!(i.kind, Kind::Clip { id: other, selected: true, .. } if other == *id));
                // La X solo aparece en la fila señalada, como en el prototipo.
                let a = if *icon == "X" && !row_hover && !selected { 0.0 } else { 1.0 };
                if hovered {
                    c.fill_circle(b.x + b.w * 0.5, cy, 12.0, ink(0.12 * h));
                }
                let color = if *on { light.with_alpha(t) } else { ink(0.70 * a) };
                crate::icon::draw(c, icon, Rect::new(b.x + 5.5, cy - 6.5, 13.0, 13.0), 1.9, color);
            }
            Kind::Empty(message) => {
                crate::icon::draw(c, "ClipboardList", Rect::new(b.x + b.w * 0.5 - 13.0, b.y + 26.0, 26.0, 26.0), 1.8, ink(0.5));
                let s = style(12.5, 500.0, ink(0.6));
                let message = fit(text, message, s, b.w - 16.0);
                let w = text.measure(&message, s);
                text.draw(c, b.x + (b.w - w) * 0.5, b.y + 80.0, &message, s);
            }
            Kind::Battery { percent, charging, full, detail } => {
                let plugged = *charging || *full;
                let color = crate::topbar::battery_color(plugged, *percent);
                // Pila grande: el nivel crece mientras el panel se abre.
                let body = Rect::new(b.x + 6.0, b.y + 8.0, 92.0, 44.0);
                c.stroke_rounded(body, 10.0, 2.0, ink(0.8));
                c.fill_rounded(Rect::new(body.x + body.w + 3.0, body.y + 15.0, 4.0, 14.0), 2.0, ink(0.8));
                let level = f32::from(*percent) / 100.0 * ((p - 0.2) / 0.8).clamp(0.0, 1.0);
                let inner = Rect::new(body.x + 5.0, body.y + 5.0, ((body.w - 10.0) * level).max(4.0), body.h - 10.0);
                c.fill_rounded_with(inner, 6.0, |v| color.mix(white, 0.25 * (1.0 - v)).with_alpha(0.9 * t));
                if plugged {
                    let icon = if *charging { "Zap" } else { "Plug" };
                    crate::icon::draw(c, icon, Rect::new(body.x + body.w * 0.5 - 10.0, body.y + body.h * 0.5 - 10.0, 20.0, 20.0), 2.0, Color::hex(0x16182e).with_alpha(t));
                }
                let big = TextStyle { size_px: 34.0, weight: 700.0, display: true, color: ink(1.0) };
                let number = percent.to_string();
                let x = body.x + body.w + 22.0;
                let w = text.draw(c, x, body.y + 38.0, &number, big);
                text.draw(c, x + w + 3.0, body.y + 38.0, "%", style(16.0, 650.0, ink(0.7)));
                let ds = style(12.5, 550.0, if plugged { color.with_alpha(t) } else { ink(0.7) });
                let detail = fit(text, detail, ds, b.w - 12.0);
                text.draw(c, b.x + 6.0, b.y + b.h - 18.0, &detail, ds);
            }
            Kind::Button(label) => {
                card(c, 12.0, 0.10);
                let s = style(12.5, 650.0, ink(0.95));
                let w = text.measure(label, s);
                text.draw(c, b.x + (b.w - w) * 0.5, cy + 4.5, label, s);
            }
        }
    }
}

/// Estados de ejemplo para las capturas de diseño: portátil y escritorio.
pub fn samples() -> [Status; 2] {
    use crate::controls::{Battery, Output, Privacy};
    let laptop = Status {
        volume: Some(Level { percent: 40, muted: false }),
        microphone: Some(Level { percent: 80, muted: false }),
        brightness: Some(72),
        profiles: Profile::ALL.to_vec(),
        profile: Some(Profile::Balanced),
        battery: Some(Battery { percent: 82, charging: false, full: false, minutes: Some(250) }),
        can_power: true,
        can_suspend: true,
        can_switch: true,
        wifi: Some(crate::controls::Wifi { enabled: true, link: cairn_wifi::Link::Connected, name: "Casa".into() }),
        privacy: Privacy { microphone: vec!["Brave".into()], camera: vec!["Brave".into()], screen: true },
        ..Status::default()
    };
    let desktop = Status {
        brightness: None,
        battery: None,
        wifi: None,
        outputs: vec![
            Output { id: 1, label: "Altavoces USB".into(), active: true },
            Output { id: 2, label: "HDMI LG UltraWide".into(), active: false },
        ],
        wired: Some(true),
        load: Some((12, 3_400_000_000, 16_600_000_000)),
        ..laptop.clone()
    };
    [laptop, desktop]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    const OUTPUT: (f32, f32) = (1280.0, 800.0);

    fn view(status: &Status) -> View<'_> {
        View { status, dark: true, do_not_disturb: false, confirm: None, reopen: false, bluetooth: None, clipboard: None }
    }

    fn at(panel: Panel, v: &View) -> Layout {
        layout(panel, v, OUTPUT, Rect::new(1200.0, 11.0, 32.0, 26.0), false)
    }

    #[test]
    fn a_laptop_shows_brightness_and_a_desktop_shows_the_load() {
        let [laptop, desktop] = samples();
        let l = at(Panel::Control, &view(&laptop));
        let d = at(Panel::Control, &view(&desktop));
        let battery = |l: &Layout| l.items.iter().any(|i| matches!(&i.kind, Kind::Info { icon: "BatteryFull", .. }));
        assert!(l.center(Hit::Brightness).is_some() && !battery(&l), "la batería tiene su propio panel");
        assert!(l.center(Hit::OpenMonitor).is_none());
        assert!(d.center(Hit::Brightness).is_none() && !battery(&d));
        assert!(d.center(Hit::OpenMonitor).is_some() && d.center(Hit::Output(2)).is_some());
        assert!(l.center(Hit::Output(1)).is_none(), "con una salida no hay nada que elegir");
    }

    #[test]
    fn nothing_is_offered_that_the_machine_lacks() {
        let empty = Status::default();
        let l = at(Panel::Control, &view(&empty));
        for hit in [Hit::Volume, Hit::Microphone, Hit::Brightness, Hit::Profile(Profile::Saver)] {
            assert!(l.center(hit).is_none(), "{hit:?}");
        }
        assert!(l.center(Hit::Dark).is_some() && l.center(Hit::Wifi).is_none());
        let [mut laptop, _] = samples();
        assert!(at(Panel::Control, &view(&laptop)).center(Hit::OpenNetwork).is_some());
        laptop.wifi.as_mut().unwrap().enabled = false;
        let off = at(Panel::Control, &view(&laptop));
        assert!(off.center(Hit::Wifi).is_some() && off.center(Hit::OpenNetwork).is_none());
        assert!(off.center(Hit::Bluetooth).is_none(), "sin adaptador no hay baldosa");
        let bt = crate::bluetooth::tests::sample();
        let with = View { bluetooth: Some(&bt), ..view(&laptop) };
        let l = at(Panel::Control, &with);
        assert!(l.center(Hit::Bluetooth).is_some());
        assert!(l.items.iter().any(|i| matches!(&i.kind, Kind::Tile { icon: "Bluetooth", detail, on: true, .. } if detail == "Auriculares")));
    }

    #[test]
    fn every_panel_fits_and_its_items_do_not_overlap() {
        for status in samples() {
            for panel in [Panel::Control, Panel::Power, Panel::Privacy, Panel::Battery] {
                let l = at(panel, &view(&status));
                assert!(l.rect.x >= 12.0 && l.rect.x + l.rect.w <= OUTPUT.0 - 12.0);
                assert!(l.rect.y + l.rect.h < OUTPUT.1, "{panel:?}");
                let solid: Vec<&Item> = l.items.iter().filter(|i| i.kind != Kind::Track).collect();
                for (i, a) in solid.iter().enumerate() {
                    assert!(a.rect.y + a.rect.h <= l.rect.h - PAD + 0.5, "{panel:?}");
                    for b in &solid[i + 1..] {
                        let apart = a.rect.x + a.rect.w <= b.rect.x + 0.5 || a.rect.y + a.rect.h <= b.rect.y + 0.5;
                        assert!(apart, "{panel:?}: {a:?} y {b:?}");
                    }
                }
            }
        }
        let [laptop, _] = samples();
        let up = layout(Panel::Power, &view(&laptop), OUTPUT, Rect::new(900.0, 760.0, 32.0, 32.0), true);
        assert!(up.rect.y + up.rect.h < 760.0, "con la barra abajo sale hacia arriba");
    }

    #[test]
    fn sliders_follow_the_pointer_and_the_speaker_icon_mutes() {
        let [laptop, _] = samples();
        let l = at(Panel::Control, &view(&laptop));
        let row = l.items.iter().find(|i| i.hit == Hit::Volume).unwrap().rect;
        let track = slider_track(row);
        let x = |t: f32| l.rect.x + track.x + track.w * t;
        assert_eq!(l.slider_value(Hit::Volume, x(0.5)), Some(50));
        assert_eq!(l.slider_value(Hit::Volume, 0.0), Some(0));
        assert_eq!(l.slider_value(Hit::Volume, 5000.0), Some(100));
        let y = l.rect.y + row.y + row.h * 0.5;
        assert_eq!(l.hit(l.rect.x + row.x + 10.0, y), Hit::Mute);
        assert_eq!(l.hit(x(0.5), y), Hit::Volume);
        assert_eq!(l.hit(5.0, 790.0), Hit::Outside);
        let (x, y) = l.center(Hit::Profile(Profile::Saver)).unwrap();
        assert_eq!(l.hit(x, y), Hit::Profile(Profile::Saver), "el segmento está sobre su carril");
    }

    #[test]
    fn closing_apps_asks_in_the_middle_of_the_screen() {
        let [laptop, _] = samples();
        for action in [Power::LogOut, Power::Restart, Power::PowerOff] {
            assert!(action.closes_apps());
            let mut v = view(&laptop);
            v.confirm = Some(action);
            let l = at(Panel::Confirm, &v);
            assert!((l.rect.x + l.rect.w * 0.5 - 640.0).abs() < 1.0 && (l.rect.y + l.rect.h * 0.5 - 400.0).abs() < 1.0);
            let (cancel, accept) = (l.center(Hit::Cancel).unwrap(), l.center(Hit::Confirm(action)).unwrap());
            assert!(cancel.0 < accept.0 && cancel.1 == accept.1);
            assert_eq!(l.hit(10.0, 10.0), Hit::Outside);
            let check = l.center(Hit::Reopen).unwrap();
            assert!(check.1 < accept.1);
        }
    }

    #[test]
    fn draws_each_panel_and_grows_from_its_icon() {
        let [laptop, _] = samples();
        for panel in [Panel::Control, Panel::Power, Panel::Privacy, Panel::Battery] {
            let l = at(panel, &view(&laptop));
            let mut anim = Anim::default();
            anim.set(Some(panel), true);
            let mut canvas = Canvas::new(1280, 800);
            let (shown, _) = draw(&mut canvas, &l, &anim, Color::hex(0x6366f1), &mut NoText);
            assert_eq!(shown, l.rect);
            let px = canvas.data[(l.rect.y + l.rect.h * 0.5) as usize * 1280 + (l.rect.x + 6.0) as usize];
            assert!(px[3] > 0.6 && px[3] < 0.99, "vidrio translúcido: {px:?}");
        }
    }

    #[test]
    fn the_clipboard_lists_pinned_first_and_keeps_the_selection_in_view() {
        let status = Status::default();
        let mut clip = crate::clipboard::ClipboardPanel::default();
        let empty = View { clipboard: Some((&clip, 0)), ..view(&status) };
        let l = at(Panel::Clipboard, &empty);
        assert!(l.items.iter().any(|i| matches!(&i.kind, Kind::Empty(_))), "sin copias enseña cómo empezar");
        assert!(l.center(Hit::ClipClear).is_none(), "nada que vaciar");
        let first = clip.push("primero", 1_000);
        for i in 0..30u64 {
            clip.push(format!("entrada {i} con algo de texto"), 2_000 + i);
        }
        clip.toggle_pin(first);
        let v = View { clipboard: Some((&clip, 600_000)), ..view(&status) };
        let l = at(Panel::Clipboard, &v);
        assert!(l.rect.w == 372.0 && l.rect.y + l.rect.h < OUTPUT.1);
        let ids: Vec<u64> = l.items.iter().filter_map(|i| match i.kind { Kind::Clip { id, .. } => Some(id), _ => None }).collect();
        assert_eq!(ids[0], first, "lo fijado va primero");
        assert!(ids.len() < 31, "no caben todas");
        let (x, y) = l.center(Hit::ClipPin(first)).unwrap();
        assert_eq!(l.hit(x, y), Hit::ClipPin(first), "la chincheta está sobre su fila");
        let (x, y) = l.center(Hit::ClipCopy(first)).unwrap();
        assert_eq!(l.hit(x - 60.0, y), Hit::ClipCopy(first));
        clip.selected = 25;
        let v = View { clipboard: Some((&clip, 600_000)), ..view(&status) };
        let l = at(Panel::Clipboard, &v);
        assert!(l.clip_start > 0);
        assert!(l.items.iter().any(|i| matches!(i.kind, Kind::Clip { selected: true, .. })));
        let mut anim = Anim::default();
        anim.set(Some(Panel::Clipboard), true);
        let mut canvas = Canvas::new(1280, 800);
        draw(&mut canvas, &l, &anim, Color::hex(0x6366f1), &mut NoText);
    }

    #[test]
    fn the_battery_panel_shows_level_state_modes_and_settings() {
        let _l = crate::i18n::test_lock();
        let [laptop, desktop] = samples();
        let l = at(Panel::Battery, &view(&laptop));
        assert!(l.items.iter().any(|i| matches!(&i.kind, Kind::Battery { percent: 82, detail, .. } if detail.contains("4 h"))));
        assert!(l.center(Hit::Profile(Profile::Saver)).is_some());
        let (x, y) = l.center(Hit::OpenEnergy).unwrap();
        assert_eq!(l.hit(x, y), Hit::OpenEnergy);
        let mut charging = laptop.clone();
        charging.battery = Some(crate::controls::Battery { percent: 40, charging: true, full: false, minutes: Some(70) });
        let l = at(Panel::Battery, &view(&charging));
        assert!(l.items.iter().any(|i| matches!(&i.kind, Kind::Battery { charging: true, detail, .. } if detail.starts_with("Cargando"))));
        // Sin batería no hay pila, pero sí el acceso a los ajustes.
        let l = at(Panel::Battery, &view(&desktop));
        assert!(!l.items.iter().any(|i| matches!(i.kind, Kind::Battery { .. })));
    }

    #[test]
    fn long_copies_are_cut_to_three_lines() {
        assert_eq!(clip_lines("corto"), 1);
        assert_eq!(clip_lines("a\nb"), 2);
        assert_eq!(clip_lines(&"x".repeat(500)), 3);
    }
}
