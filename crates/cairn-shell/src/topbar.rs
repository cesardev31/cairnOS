//! Barra superior: tres islas de vidrio alineadas con la isla dinámica.
//!
//! - Izquierda: marca Cairn, selector de escritorios (en posición fija, su
//!   píldora activa se desliza y se estira con un muelle) y la app activa con
//!   el título atenuado.
//! - Centro: la isla dinámica (`island.rs`), que se dibuja aparte.
//! - Derecha: bandeja; un resalte común se desliza bajo el icono señalado.
//!
//! Todo es geometría y dibujo en CPU sin Wayland, para poder probarlo.

use cairn_theme::motion::{MotionSpec, SpringIntegrator, SpringSpec};

use crate::desktop_render::{TextPainter, TextStyle};
use crate::controls::Sensor;
use crate::island::{ISLAND_CLOSED_HEIGHT, ISLAND_TOP_MARGIN};
use crate::paint::{Canvas, Color, Rect, Shadow};

/// Alto de las islas laterales: el mismo que la isla dinámica cerrada.
pub const BAR_H: f32 = ISLAND_CLOSED_HEIGHT;
/// Borde superior común con la isla dinámica.
pub const BAR_Y: f32 = ISLAND_TOP_MARGIN;
/// Zona reservada para que las ventanas maximizadas no queden debajo.
pub const EXCLUSIVE_ZONE: i32 = 48;
const SIDE_MARGIN: f32 = 12.0;
const RADIUS: f32 = BAR_H * 0.5;
const LOGO: f32 = 20.0;
const DOT: f32 = 6.0;
const DOT_GAP: f32 = 7.0;
const ACTIVE_DOT_W: f32 = 18.0;
const SLOT_W: f32 = 32.0;
const TRAY_PAD: f32 = 5.0;
/// Separación mínima con la isla dinámica.
const CENTER_GAP: f32 = 16.0;

/// Botones fijos de la isla derecha: portapapeles, centro de control y energía.
/// Las notificaciones viven en la isla dinámica (pestaña Avisos).
pub const TRAY: [&str; 3] = ["ClipboardList", "SlidersHorizontal", "Power"];
/// Índices de los botones en [`TopbarLayout::slots`].
pub const CLIPBOARD_SLOT: usize = 0;
pub const CONTROL_SLOT: usize = 1;
pub const POWER_SLOT: usize = 2;
/// Hueco del aviso de actualización para el resalte de la bandeja.
pub const UPDATE_SLOT: usize = usize::MAX;
/// Hueco del indicador de batería para el resalte de la bandeja.
pub const BATTERY_SLOT: usize = usize::MAX - 1;
/// Dónde va el porcentaje de la batería.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryLabel {
    Beside,
    Inside,
    Hidden,
}

/// Lo que muestra el indicador de batería y cómo (Ajustes → Energía).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatteryLook {
    pub percent: u8,
    pub charging: bool,
    /// Conectada y llena: ni carga ni gasta.
    pub full: bool,
    pub vertical: bool,
    pub label: BatteryLabel,
    /// Nivel que se dibuja (0 a 1): sigue a `percent` con un muelle.
    pub fill: f32,
    /// Brillo que recorre la carga al conectar (0: nada) y su fase (0 a 1).
    pub wave: f32,
    pub phase: f32,
}

impl BatteryLook {
    /// Con las preferencias `battery_shape` y `battery_percent`.
    pub fn new(percent: u8, charging: bool, full: bool, shape: &str, place: &str) -> Self {
        let label = match place {
            "inside" => BatteryLabel::Inside,
            "none" => BatteryLabel::Hidden,
            _ => BatteryLabel::Beside,
        };
        let percent = percent.min(100);
        Self { percent, charging, full, vertical: shape == "vertical", label, fill: percent as f32 / 100.0, wave: 0.0, phase: 0.0 }
    }

    /// Conectada al cargador, cargue o no.
    pub fn plugged(&self) -> bool {
        self.charging || self.full
    }

    /// Ancho del hueco en la isla.
    pub fn width(&self) -> f32 {
        match (self.vertical, self.label) {
            (false, BatteryLabel::Beside) => 64.0,
            (false, BatteryLabel::Inside) => 48.0,
            (false, BatteryLabel::Hidden) => 38.0,
            (true, BatteryLabel::Beside) => 52.0,
            (true, BatteryLabel::Inside) => 34.0,
            (true, BatteryLabel::Hidden) => 28.0,
        }
    }
}
/// Hueco del indicador de privacidad en [`TopbarLayout::slots`].
pub const PRIVACY_SLOT: usize = TRAY.len();
/// Lo que ocupa cada icono del indicador de privacidad.
const SENSOR_W: f32 = 21.0;
const PRIVACY_PAD: f32 = 12.0;

/// Muelle del selector: algo flojo para que la píldora se estire y rebote.
const SWITCHER_SPRING: SpringSpec = SpringSpec {
    mass: 1.0,
    stiffness: 340.0,
    damping: 24.0,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopbarHit {
    /// Selector de escritorios (abre el panel).
    Spaces,
    Clipboard,
    Control,
    Power,
    Indicator(usize),
    /// Micrófono, cámara o pantalla en uso; solo existe mientras dura.
    Privacy,
    /// Hay una versión nueva de CairnOS: solo existe mientras la haya.
    Update,
    /// Indicador de batería: abre el centro de control.
    Battery,
    /// Marca de CairnOS: muestra el escritorio (minimiza o devuelve las ventanas).
    Logo,
    /// Resto de la isla izquierda.
    Left,
}

/// Geometría de un cuadro concreto de la barra.
#[derive(Debug, Clone, PartialEq)]
pub struct TopbarLayout {
    pub left: Rect,
    pub switcher: Rect,
    pub right: Rect,
    pub slots: Vec<Rect>,
    pub indicators: Vec<Rect>,
    /// Aviso de actualización, si hay versión nueva.
    pub update: Option<Rect>,
    /// Indicador de batería, en equipos con batería.
    pub battery: Option<Rect>,
}

impl TopbarLayout {
    pub fn hit(&self, x: f32, y: f32) -> Option<TopbarHit> {
        let inside = |r: &Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
        if inside(&self.switcher) {
            return Some(TopbarHit::Spaces);
        }
        if let Some(i) = self.slots.iter().position(inside) {
            return Some([TopbarHit::Clipboard, TopbarHit::Control, TopbarHit::Power, TopbarHit::Privacy][i]);
        }
        if self.update.as_ref().is_some_and(inside) {
            return Some(TopbarHit::Update);
        }
        if self.battery.as_ref().is_some_and(inside) {
            return Some(TopbarHit::Battery);
        }
        if let Some(i) = self.indicators.iter().position(inside) {
            return Some(TopbarHit::Indicator(i));
        }
        if inside(&self.left) {
            if x < self.switcher.x {
                return Some(TopbarHit::Logo);
            }
            return Some(TopbarHit::Left);
        }
        None
    }

    /// Zonas que deben recibir el puntero (el resto de la franja lo deja pasar).
    pub fn input_rects(&self) -> [Rect; 2] {
        [self.left, self.right]
    }
}

/// Qué hace la marca al pulsarla, como «mostrar escritorio» de Windows.
#[derive(Debug, PartialEq, Eq)]
pub enum DesktopToggle {
    /// Minimizar estas ventanas (las visibles del escritorio activo).
    Hide(Vec<u64>),
    /// Devolver las que se minimizaron con el clic anterior.
    Restore(Vec<u64>),
    Nothing,
}

/// `windows`: ventanas del escritorio activo por uso reciente, con si están
/// minimizadas. `hidden`: las que escondió el clic anterior.
pub fn desktop_toggle(windows: &[(u64, bool)], hidden: &[u64]) -> DesktopToggle {
    let visible: Vec<u64> = windows.iter().filter(|w| !w.1).map(|w| w.0).collect();
    if !visible.is_empty() {
        return DesktopToggle::Hide(visible);
    }
    let back: Vec<u64> = hidden.iter().copied().filter(|id| windows.iter().any(|w| w.0 == *id && w.1)).collect();
    if back.is_empty() { DesktopToggle::Nothing } else { DesktopToggle::Restore(back) }
}

/// Ancho del selector para `count` escritorios.
pub fn switcher_width(count: usize) -> f32 {
    let n = count.max(1) as f32;
    // Puntos + píldora activa + icono de capas + márgenes.
    n * DOT + (n - 1.0) * DOT_GAP + (ACTIVE_DOT_W - DOT) + 10.0 + 20.0 + 22.0
}

/// Ancho máximo de la isla izquierda sin invadir la isla dinámica.
pub fn left_max_width(output_w: f32, center_w: f32) -> f32 {
    ((output_w - center_w) * 0.5 - SIDE_MARGIN - CENTER_GAP).max(120.0)
}

/// Ancho del indicador de privacidad con `count` sensores en uso.
pub fn privacy_width(count: usize) -> f32 {
    if count == 0 { 0.0 } else { count as f32 * SENSOR_W + PRIVACY_PAD }
}

/// `privacy_w`: ancho actual (animado) del indicador de privacidad.
pub fn layout(output_w: f32, left_w: f32, space_count: usize, privacy_w: f32) -> TopbarLayout {
    let left = Rect::new(SIDE_MARGIN, BAR_Y, left_w.max(80.0), BAR_H);
    let sw = switcher_width(space_count);
    // Fijo tras la marca: no se mueve cuando cambia el título.
    let switcher = Rect::new(left.x + 8.0 + LOGO + 8.0, left.y + 4.0, sw, BAR_H - 8.0);
    let right_w = TRAY.len() as f32 * SLOT_W + TRAY_PAD * 2.0 + privacy_w;
    let right = Rect::new(output_w - SIDE_MARGIN - right_w, BAR_Y, right_w, BAR_H);
    let first = right.x + TRAY_PAD + privacy_w;
    let mut slots: Vec<Rect> = (0..TRAY.len())
        .map(|i| Rect::new(first + i as f32 * SLOT_W, right.y + 4.0, SLOT_W, BAR_H - 8.0))
        .collect();
    // A la izquierda de los botones, que no se mueven cuando aparece.
    if privacy_w > 1.0 {
        slots.push(Rect::new(right.x + TRAY_PAD, right.y + 4.0, privacy_w, BAR_H - 8.0));
    }
    TopbarLayout { left, switcher, right, slots, indicators: Vec::new(), update: None, battery: None }
}

/// Lo que muestra la barra en este cuadro.
pub struct TopbarModel<'a> {
    pub app: &'a str,
    pub title: &'a str,
    pub space_count: usize,
    pub active_space: usize,
    pub panel_open: bool,
    /// Sensores en uso ahora.
    pub sensors: &'a [Sensor],
    /// Batería casi vacía: un punto rojo en el centro de control.
    pub low_battery: bool,
    /// El sistema vio una versión nueva de CairnOS.
    pub update_available: bool,
    /// Nivel de la batería y cómo mostrarlo; `None` sin batería.
    pub battery: Option<BatteryLook>,
}

/// Estado animado de la barra.
#[derive(Debug, Clone)]
pub struct TopbarState {
    /// Entrada escalonada de las islas izquierda y derecha.
    pub intro: [SpringIntegrator; 2],
    pub elapsed: f32,
    pub left_w: SpringIntegrator,
    label: String,
    previous_label: String,
    pub crossfade: SpringIntegrator,
    pub space_pos: SpringIntegrator,
    pub switcher_hover: SpringIntegrator,
    pub tray_x: SpringIntegrator,
    pub tray_alpha: SpringIntegrator,
    pub tray_w: SpringIntegrator,
    pub tray_hover: Option<usize>,
    pub privacy_w: SpringIntegrator,
    /// Sensores que se ven; al terminar siguen mientras se recoge el hueco.
    sensors: Vec<Sensor>,
    pub press: SpringIntegrator,
    started: bool,
    /// Nivel dibujado de la batería y si cargaba en la última lectura.
    pub battery_fill: SpringIntegrator,
    battery_charging: Option<bool>,
    /// Segundos que quedan del brillo de carga.
    charge_wave: f32,
    /// Puntero sobre la marca: las losas se separan y el brillo crece.
    pub logo_hover: SpringIntegrator,
}

/// Lo que dura el brillo que recorre la pila al conectar el cargador.
pub const CHARGE_WAVE_SECS: f32 = 2.4;

impl Default for TopbarState {
    fn default() -> Self {
        Self::new()
    }
}

impl TopbarState {
    pub fn new() -> Self {
        Self {
            intro: [SpringIntegrator::new(0.0, MotionSpec::DESKTOP_PANEL); 2],
            elapsed: 0.0,
            left_w: SpringIntegrator::new(220.0, MotionSpec::DYNAMIC_ISLAND),
            label: String::new(),
            previous_label: String::new(),
            crossfade: SpringIntegrator::new(1.0, MotionSpec::TOGGLE),
            space_pos: SpringIntegrator::new(0.0, SWITCHER_SPRING),
            switcher_hover: SpringIntegrator::new(0.0, MotionSpec::TOGGLE),
            tray_x: SpringIntegrator::new(0.0, MotionSpec::SEGMENTED),
            tray_alpha: SpringIntegrator::new(0.0, MotionSpec::TOGGLE),
            tray_w: SpringIntegrator::new(SLOT_W, MotionSpec::SEGMENTED),
            tray_hover: None,
            privacy_w: SpringIntegrator::new(0.0, MotionSpec::DYNAMIC_ISLAND),
            sensors: Vec::new(),
            press: SpringIntegrator::new(0.0, MotionSpec::TOGGLE),
            started: false,
            battery_fill: SpringIntegrator::new(0.0, MotionSpec::LAUNCHER),
            battery_charging: None,
            charge_wave: 0.0,
            logo_hover: SpringIntegrator::new(0.0, SWITCHER_SPRING),
        }
    }

    /// Ajusta los objetivos al modelo actual (ancho, título, escritorio activo).
    pub fn sync(
        &mut self,
        model: &TopbarModel,
        output_w: f32,
        center_w: f32,
        text: &mut dyn TextPainter,
        reduced: bool,
    ) {
        let label = format!("{}\u{1}{}", model.app, model.title);
        if label != self.label {
            if self.label.is_empty() {
                self.crossfade.value = 1.0;
            } else if self.previous_label.is_empty() {
                self.previous_label = std::mem::take(&mut self.label);
                self.crossfade.value = 0.0;
                self.crossfade.velocity = 0.0;
                self.crossfade.set_target(1.0, reduced);
            }
            self.label = label;
        }
        let max = left_max_width(output_w, center_w);
        let target = content_width(model, text, max);
        if !self.started {
            self.left_w.value = target;
            self.space_pos.value = model.active_space as f32;
            self.started = true;
        }
        self.left_w.set_target(target, reduced);
        self.privacy_w.set_target(privacy_width(model.sensors.len()), reduced);
        if !model.sensors.is_empty() {
            self.sensors = model.sensors.to_vec();
        }
        self.space_pos.set_target(model.active_space as f32, reduced);
        self.switcher_hover.set_target(
            if model.panel_open { 1.0 } else { self.switcher_hover.target.min(0.6) },
            reduced,
        );
    }

    pub fn set_switcher_hover(&mut self, hover: bool, panel_open: bool, reduced: bool) {
        let target = if panel_open { 1.0 } else if hover { 0.6 } else { 0.0 };
        self.switcher_hover.set_target(target, reduced);
    }

    pub fn set_tray_hover(&mut self, slot: Option<usize>, layout: &TopbarLayout, reduced: bool) {
        if slot == self.tray_hover {
            return;
        }
        if let Some(Rect { x, w, .. }) = slot.and_then(|i| if i == UPDATE_SLOT { layout.update.as_ref() } else if i == BATTERY_SLOT { layout.battery.as_ref() } else if i > PRIVACY_SLOT { layout.indicators.get(i-PRIVACY_SLOT-1) } else { layout.slots.get(i) }).copied() {
            if self.tray_alpha.value < 0.05 {
                // Aparece en su sitio; después se desliza de un icono a otro.
                self.tray_x.value = x;
                self.tray_x.velocity = 0.0;
                self.tray_w.value = w;
                self.tray_w.velocity = 0.0;
            }
            self.tray_w.set_target(w, reduced);
            self.tray_x.set_target(x, reduced);
            self.tray_alpha.set_target(1.0, reduced);
        } else {
            self.tray_alpha.set_target(0.0, reduced);
        }
        self.tray_hover = slot;
    }

    /// Lo que el puntero resalta ahora; si no cambia no hay que repintar.
    pub fn hover_state(&self) -> (Option<usize>, f32, f32) {
        (self.tray_hover, self.switcher_hover.target, self.logo_hover.target)
    }

    pub fn set_logo_hover(&mut self, hover: bool, reduced: bool) {
        self.logo_hover.set_target(if hover { 1.0 } else { 0.0 }, reduced);
    }

    pub fn press(&mut self, reduced: bool) {
        self.press.value = 1.0;
        self.press.velocity = 0.0;
        self.press.set_target(0.0, reduced);
    }

    /// Avanza las animaciones; devuelve si hay que volver a dibujar.
    /// Lectura nueva de la batería. Al conectar el cargador la pila se vacía y
    /// se llena hasta su nivel, con un brillo que la recorre unos segundos.
    pub fn set_battery(&mut self, percent: u8, charging: bool, reduced: bool) {
        let level = percent.min(100) as f32 / 100.0;
        match self.battery_charging.replace(charging) {
            None => self.battery_fill.value = level,
            Some(false) if charging && !reduced => {
                self.battery_fill.value = 0.0;
                self.battery_fill.velocity = 0.0;
                self.charge_wave = CHARGE_WAVE_SECS;
            }
            _ => {}
        }
        if !charging {
            self.charge_wave = 0.0;
        }
        self.battery_fill.set_target(level, reduced);
    }

    /// Pone en `look` el nivel animado y el brillo de carga.
    pub fn animate_battery(&self, look: &mut BatteryLook) {
        if self.battery_charging.is_some() {
            look.fill = self.battery_fill.value.clamp(0.0, 1.0);
        }
        look.wave = (self.charge_wave / 0.6).min(1.0);
        look.phase = (self.elapsed * 0.9).fract();
    }

    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        self.elapsed += dt;
        let mut moving = false;
        moving |= self.battery_fill.step(dt, reduced);
        moving |= self.logo_hover.step(dt, reduced);
        if self.charge_wave > 0.0 {
            self.charge_wave = (self.charge_wave - dt).max(0.0);
            moving = true;
        }
        for (i, intro) in self.intro.iter_mut().enumerate() {
            if self.elapsed >= 0.08 + i as f32 * 0.09 {
                intro.set_target(1.0, reduced);
            }
            moving |= intro.step(dt, reduced);
        }
        moving |= self.left_w.step_px(dt, reduced);
        moving |= self.crossfade.step(dt, reduced);
        moving |= self.space_pos.step(dt, reduced);
        moving |= self.switcher_hover.step(dt, reduced);
        moving |= self.tray_x.step_px(dt, reduced);
        moving |= self.tray_w.step_px(dt, reduced);
        moving |= self.privacy_w.step_px(dt, reduced);
        moving |= self.tray_alpha.step(dt, reduced);
        moving |= self.press.step(dt, reduced);
        if self.crossfade.value >= 0.999 {
            self.previous_label.clear();
        }
        moving || self.intro.iter().any(|i| i.value < 1.0)
    }
}

fn app_style(alpha: f32) -> TextStyle {
    TextStyle { size_px: 13.0, weight: 650.0, display: false, color: Color::WHITE.with_alpha(alpha) }
}

fn title_style(alpha: f32) -> TextStyle {
    TextStyle { size_px: 12.0, weight: 500.0, display: false, color: Color::WHITE.with_alpha(alpha * 0.55) }
}

/// Ancho que necesita la isla izquierda para su contenido.
fn content_width(model: &TopbarModel, text: &mut dyn TextPainter, max: f32) -> f32 {
    let fixed = 8.0 + LOGO + 8.0 + switcher_width(model.space_count) + 14.0 + 16.0;
    let app = text.measure(model.app, app_style(1.0));
    let title = if model.title.is_empty() || model.title == model.app {
        0.0
    } else {
        16.0 + text.measure(model.title, title_style(1.0)).min(220.0)
    };
    (fixed + app + title).clamp(fixed + 40.0, max)
}

/// Recorta `value` con «…» para que quepa en `limit` píxeles.
fn ellipsize(text: &mut dyn TextPainter, value: &str, style: TextStyle, limit: f32) -> String {
    if limit <= 0.0 {
        return String::new();
    }
    if text.measure(value, style) <= limit {
        return value.to_owned();
    }
    let mut chars: Vec<char> = value.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>().trim_end().to_owned() + "…";
        if text.measure(&candidate, style) <= limit {
            return candidate;
        }
    }
    String::new()
}

/// Cápsula de vidrio oscuro común a las islas (la isla dinámica usa el mismo tono).
pub fn glass_capsule(canvas: &mut Canvas, rect: Rect, radius: f32, alpha: f32, glow: f32) {
    if alpha <= 0.0 {
        return;
    }
    canvas.drop_shadow(
        rect,
        radius,
        Shadow { offset_x: 0.0, offset_y: 10.0, blur: 28.0, spread: -8.0, color: Color::BLACK.with_alpha(0.38 * alpha) },
    );
    canvas.drop_shadow(
        rect,
        radius,
        Shadow { offset_x: 0.0, offset_y: 1.0, blur: 3.0, spread: 0.0, color: Color::BLACK.with_alpha(0.22 * alpha) },
    );
    let top = Color::new(0.11, 0.12, 0.27, 0.80);
    let bottom = Color::new(0.04, 0.045, 0.13, 0.88);
    canvas.fill_rounded_with(rect, radius, |t| {
        let c = bottom.mix(top, t);
        c.with_alpha(c.a * alpha)
    });
    // Brillo especular superior y borde fino.
    canvas.inset_highlight(rect, radius, Color::WHITE.with_alpha((0.20 + glow * 0.10) * alpha));
    canvas.stroke_rounded(rect, radius, 1.0, Color::WHITE.with_alpha((0.10 + glow * 0.08) * alpha));
}

/// Dibuja las islas laterales. Devuelve la geometría usada (entrada y vidrio).
pub fn draw(
    canvas: &mut Canvas,
    state: &TopbarState,
    model: &TopbarModel,
    output_w: f32,
    accent: Color,
    text: &mut dyn TextPainter,
) -> TopbarLayout {
    draw_with_indicators(canvas, state, model, output_w, accent, text, 0)
}

pub fn draw_with_indicators(
    canvas: &mut Canvas, state: &TopbarState, model: &TopbarModel, output_w: f32,
    accent: Color, text: &mut dyn TextPainter, count: usize,
) -> TopbarLayout {
    let mut layout = layout(output_w, state.left_w.value, model.space_count, state.privacy_w.value.max(0.0));
    let update = usize::from(model.update_available);
    let battery_w = model.battery.map_or(0.0, |b| b.width());
    let extra = SLOT_W * (count + update) as f32 + battery_w;
    layout.right.x -= extra;
    layout.right.w += extra;
    for i in 0..count {
        layout.indicators.push(Rect::new(layout.right.x + TRAY_PAD + i as f32 * SLOT_W,
            BAR_Y + 4., SLOT_W, BAR_H - 8.));
    }
    // El aviso de actualización va junto a los botones fijos.
    if update == 1 {
        layout.update = Some(Rect::new(layout.right.x + TRAY_PAD + count as f32 * SLOT_W, BAR_Y + 4., SLOT_W, BAR_H - 8.));
    }
    // La batería, justo antes de los botones fijos.
    if model.battery.is_some() {
        layout.battery = Some(Rect::new(layout.right.x + TRAY_PAD + (count + update) as f32 * SLOT_W, BAR_Y + 4., battery_w, BAR_H - 8.));
    }
    let [li, ri] = [state.intro[0].value.clamp(0.0, 1.2), state.intro[1].value.clamp(0.0, 1.2)];
    let drop = |v: f32| (1.0 - v.min(1.0)) * -14.0;

    // ---- Isla izquierda --------------------------------------------------
    let left = Rect::new(layout.left.x, layout.left.y + drop(li), layout.left.w, layout.left.h);
    let la = li.min(1.0);
    glass_capsule(canvas, left, RADIUS, la, 0.0);
    let cy = left.y + left.h * 0.5;
    let logo = Rect::new(left.x + 8.0, cy - LOGO * 0.5, LOGO, LOGO);
    let lift = state.logo_hover.value.max(0.0);
    let glow = LOGO * (1.0 + 0.35 * lift.min(1.2));
    canvas.radial_glow(logo.x + LOGO * 0.5, cy, glow, accent.with_alpha((0.35 + 0.3 * lift.min(1.0)) * la), &[(0.0, 1.0), (1.0, 0.0)]);
    draw_cairn_mark_lifted(canvas, logo, la, lift);

    let switcher = Rect::new(layout.switcher.x, layout.switcher.y + drop(li), layout.switcher.w, layout.switcher.h);
    let text_x = switcher.x + switcher.w + 14.0;
    let text_limit = left.x + left.w - 14.0 - text_x;
    // Texto: el anterior sube y se desvanece, el nuevo entra desde abajo.
    let fade = state.crossfade.value.clamp(0.0, 1.0);
    let base = cy + 4.5;
    let draw_label = |canvas: &mut Canvas, text: &mut dyn TextPainter, label: &str, alpha: f32, dy: f32| {
        let (app, title) = label.split_once('\u{1}').unwrap_or((label, ""));
        let app_s = app_style(alpha);
        let shown = ellipsize(text, app, app_s, text_limit);
        let w = text.draw(canvas, text_x, base + dy, &shown, app_s);
        if !title.is_empty() && title != app {
            let rest = text_limit - w - 16.0;
            let shown = ellipsize(text, title, title_style(alpha), rest);
            if !shown.is_empty() {
                canvas.fill_circle(text_x + w + 8.0, cy + dy, 1.5, Color::WHITE.with_alpha(0.35 * alpha));
                text.draw(canvas, text_x + w + 16.0, base + dy, &shown, title_style(alpha));
            }
        }
    };
    if !state.previous_label.is_empty() && fade < 1.0 {
        draw_label(canvas, text, &state.previous_label, (1.0 - fade) * la, -6.0 * fade);
    }
    draw_label(canvas, text, &state.label, fade * la, 6.0 * (1.0 - fade));

    // Separador y selector de escritorios.
    canvas.fill_rounded(
        Rect::new(switcher.x + switcher.w + 7.0, cy - 8.0, 1.0, 16.0),
        0.5,
        Color::WHITE.with_alpha(0.14 * la),
    );
    let hover = state.switcher_hover.value.clamp(0.0, 1.0);
    let press = state.press.value.clamp(0.0, 1.0) * 0.06;
    let sw = Rect::new(
        switcher.x + switcher.w * press * 0.5,
        switcher.y + switcher.h * press * 0.5,
        switcher.w * (1.0 - press),
        switcher.h * (1.0 - press),
    );
    if hover > 0.01 {
        canvas.fill_rounded(sw, sw.h * 0.5, Color::WHITE.with_alpha(0.10 * hover * la));
        canvas.stroke_rounded(sw, sw.h * 0.5, 1.0, Color::WHITE.with_alpha(0.10 * hover * la));
    }
    let n = model.space_count.max(1);
    let dots_x = sw.x + 10.0;
    let dot_x = |i: f32| dots_x + i * (DOT + DOT_GAP) + if i > state.space_pos.value { ACTIVE_DOT_W - DOT } else { 0.0 };
    for i in 0..n {
        let x = dot_x(i as f32);
        canvas.fill_circle(x + DOT * 0.5, cy, DOT * 0.5, Color::WHITE.with_alpha((0.32 + hover * 0.18) * la));
    }
    // Píldora activa: se desliza con el muelle y se estira según su velocidad.
    let pos = state.space_pos.value.clamp(0.0, (n - 1) as f32);
    let stretch = (state.space_pos.velocity.abs() * 3.5).min(14.0);
    let px = dots_x + pos * (DOT + DOT_GAP) - stretch * 0.5;
    let pill = Rect::new(px, cy - DOT * 0.5, ACTIVE_DOT_W + stretch, DOT);
    canvas.drop_shadow(pill, DOT * 0.5, Shadow { offset_x: 0.0, offset_y: 0.0, blur: 10.0, spread: 1.0, color: accent.with_alpha(0.65 * la) });
    let light = accent.mix(Color::WHITE, 0.6);
    canvas.fill_rounded_with(pill, DOT * 0.5, |t| accent.mix(light, t).with_alpha(la));
    let icon_x = sw.x + sw.w - 10.0 - 15.0;
    crate::icon::draw(canvas, "Layers", Rect::new(icon_x, cy - 7.5, 15.0, 15.0), 1.7, Color::WHITE.with_alpha((0.70 + hover * 0.3) * la));

    // ---- Isla derecha ----------------------------------------------------
    let right = Rect::new(layout.right.x, layout.right.y + drop(ri), layout.right.w, layout.right.h);
    let ra = ri.min(1.0);
    glass_capsule(canvas, right, RADIUS, ra, 0.0);
    let ta = state.tray_alpha.value.clamp(0.0, 1.0);
    if ta > 0.01 {
        let squeeze = state.press.value.clamp(0.0, 1.0) * 3.0;
        let hl = Rect::new(state.tray_x.value + 2.0 + squeeze, right.y + 4.0 + squeeze, state.tray_w.value - 4.0 - squeeze * 2.0, BAR_H - 8.0 - squeeze * 2.0);
        canvas.fill_rounded_with(hl, hl.h * 0.5, |t| Color::WHITE.with_alpha((0.16 - t * 0.06) * ta * ra));
        canvas.inset_highlight(hl, hl.h * 0.5, Color::WHITE.with_alpha(0.18 * ta * ra));
    }
    for (i, name) in TRAY.iter().enumerate() {
        let slot = layout.slots[i];
        // El icono señalado crece un poco y se ilumina.
        let near = if state.tray_hover == Some(i) { ta } else { 0.0 };
        let size = 16.0 + near * 1.5;
        let x = slot.x + (SLOT_W - size) * 0.5;
        crate::icon::draw(
            canvas,
            name,
            Rect::new(x, right.y + (BAR_H - size) * 0.5, size, size),
            1.7,
            Color::WHITE.with_alpha((0.72 + near * 0.28) * ra),
        );
        if i == CONTROL_SLOT && model.low_battery {
            canvas.fill_circle(x + size, right.y + 10.0, 3.0, Color::hex(0xff5f57).with_alpha(ra));
        }
    }
    if let Some(slot) = layout.slots.get(PRIVACY_SLOT) {
        // Se abre con el muelle: los iconos aparecen cuando caben.
        let shown = (slot.w / privacy_width(state.sensors.len())).clamp(0.0, 1.0);
        let near = if state.tray_hover == Some(PRIVACY_SLOT) { ta } else { 0.0 };
        draw_sensors(canvas, &state.sensors, slot.x + 6.0, right.y + BAR_H * 0.5, shown * shown * ra, near);
        canvas.fill_rounded(
            Rect::new(slot.x + slot.w - 2.0, right.y + BAR_H * 0.5 - 8.0, 1.0, 16.0),
            0.5,
            Color::WHITE.with_alpha(0.14 * shown * ra),
        );
    }
    if let Some(slot) = layout.update {
        // Flecha de descarga en el color de acento, con un punto que la señala.
        let near = if state.tray_hover == Some(UPDATE_SLOT) { ta } else { 0.0 };
        let size = 16.0 + near * 1.5;
        let x = slot.x + (SLOT_W - size) * 0.5;
        let light = accent.mix(Color::WHITE, 0.45);
        crate::icon::draw(canvas, "Download", Rect::new(x, right.y + (BAR_H - size) * 0.5, size, size), 1.9, light.with_alpha(ra));
        canvas.fill_circle(x + size, right.y + 10.0, 3.0, accent.with_alpha(ra));
    }
    if let (Some(slot), Some(mut look)) = (layout.battery, model.battery) {
        state.animate_battery(&mut look);
        let near = if state.tray_hover == Some(BATTERY_SLOT) { ta } else { 0.0 };
        draw_battery(canvas, slot, right.y + BAR_H * 0.5, look, accent, (0.78 + near * 0.22) * ra, text);
    }
    TopbarLayout { left, switcher, right, slots: layout.slots, indicators: layout.indicators, update: layout.update, battery: layout.battery }
}

/// Pila con su nivel: horizontal o vertical, con el porcentaje al lado,
/// dentro o sin él. Roja con 15 % o menos y del acento con un rayo al cargar.
pub fn draw_battery(canvas: &mut Canvas, slot: Rect, cy: f32, look: BatteryLook, accent: Color, alpha: f32, text: &mut dyn TextPainter) {
    let _ = accent;
    let inside = look.label == BatteryLabel::Inside;
    let (bw, bh) = match (look.vertical, inside) {
        (false, false) => (21.0, 11.0),
        (false, true) => (30.0, 15.0),
        (true, false) => (11.0, 18.0),
        (true, true) => (17.0, 22.0),
    };
    let body = Rect::new(slot.x + 7.0, cy - bh * 0.5 + if look.vertical { 1.0 } else { 0.0 }, bw, bh);
    let color = battery_color(&look);
    // Con el cargador el contorno toma el color del estado.
    let edge = if look.plugged() { color.mix(Color::WHITE, 0.35) } else { Color::WHITE }.with_alpha(0.75 * alpha);
    canvas.stroke_rounded(body, 3.0, 1.3, edge);
    if look.vertical {
        canvas.fill_rounded(Rect::new(body.x + bw * 0.5 - 2.5, body.y - 2.5, 5.0, 2.0), 1.0, edge);
    } else {
        canvas.fill_rounded(Rect::new(body.x + bw + 1.0, cy - 2.5, 2.0, 5.0), 1.0, edge);
    }
    let (iw, ih) = (bw - 4.0, bh - 4.0);
    let level = look.fill.clamp(0.0, 1.0);
    // Dentro, el nivel va más tenue para que el número se lea encima.
    let fill = color.with_alpha(if inside { 0.5 } else { 1.0 } * alpha);
    let inner = if look.vertical {
        let h = (ih * level).max(1.5);
        Rect::new(body.x + 2.0, body.y + 2.0 + ih - h, iw, h)
    } else {
        Rect::new(body.x + 2.0, body.y + 2.0, (iw * level).max(1.5), ih)
    };
    canvas.fill_rounded(inner, 1.5, fill);
    if look.wave > 0.0 {
        // Brillo que avanza en el sentido de la carga, recortado al nivel.
        let band = 0.45;
        let p = look.phase * (1.0 + band) - band;
        let glint = Color::WHITE.with_alpha(0.55 * look.wave * alpha);
        if look.vertical {
            let y0 = (inner.y + inner.h - (p + band) * ih).max(inner.y);
            let y1 = (inner.y + inner.h - p * ih).min(inner.y + inner.h);
            if y1 > y0 {
                canvas.fill_rounded(Rect::new(inner.x, y0, inner.w, y1 - y0), 1.5, glint);
            }
        } else {
            let x0 = (inner.x + p * iw).max(inner.x);
            let x1 = (inner.x + (p + band) * iw).min(inner.x + inner.w);
            if x1 > x0 {
                canvas.fill_rounded(Rect::new(x0, inner.y, x1 - x0, inner.h), 1.5, glint);
            }
        }
    }
    let dark = Color::hex(0x16182e).with_alpha(alpha);
    let mark = if look.charging { Some("Zap") } else if look.full { Some("Plug") } else { None };
    if inside {
        let number = look.percent.to_string();
        let size = if look.vertical { if look.percent >= 100 { 7.0 } else { 8.5 } } else { 10.0 };
        let style = TextStyle { size_px: size, weight: 700.0, display: false, color: Color::WHITE.with_alpha(alpha) };
        let tw = text.measure(&number, style);
        let bolt = if mark.is_some() && !look.vertical { 8.0 } else { 0.0 };
        let x = body.x + (bw - tw - bolt) * 0.5;
        if let Some(icon) = mark.filter(|_| bolt > 0.0) {
            crate::icon::draw(canvas, icon, Rect::new(x - 1.0, cy - 4.0, 8.0, 8.0), 1.8, Color::WHITE.with_alpha(alpha));
        }
        text.draw(canvas, x + bolt, body.y + bh * 0.5 + size * 0.36, &number, style);
    } else if let Some(icon) = mark {
        let g = if look.vertical { 9.0 } else { 10.0 };
        crate::icon::draw(canvas, icon, Rect::new(body.x + (bw - g) * 0.5, body.y + (bh - g) * 0.5, g, g), 1.6, dark);
    }
    if look.label == BatteryLabel::Beside {
        let style = TextStyle { size_px: 12.0, weight: 600.0, display: false, color: Color::WHITE.with_alpha(alpha) };
        let nub = if look.vertical { 0.0 } else { 3.0 };
        text.draw(canvas, body.x + bw + nub + 6.0, cy + 4.3, &format!("{}%", look.percent), style);
    }
}

/// Verde con el cargador, rojo casi vacía, ámbar baja y blanco en uso.
pub fn battery_color(look: &BatteryLook) -> Color {
    if look.plugged() {
        Color::hex(0x5ee08a)
    } else if look.percent <= 10 {
        Color::hex(0xff5f57)
    } else if look.percent <= 20 {
        Color::hex(0xffc46b)
    } else {
        Color::WHITE
    }
}

/// Iconos de color de los sensores en uso, uno junto a otro desde `x`.
pub fn draw_sensors(canvas: &mut Canvas, sensors: &[Sensor], x: f32, cy: f32, alpha: f32, near: f32) {
    if alpha <= 0.01 {
        return;
    }
    for (i, sensor) in sensors.iter().enumerate() {
        let color = crate::control_panel::sensor_color(*sensor);
        let cx = x + SENSOR_W * (i as f32 + 0.5) - 2.0;
        canvas.radial_glow(cx, cy, 13.0, color.with_alpha((0.30 + near * 0.15) * alpha), &[(0.0, 1.0), (1.0, 0.0)]);
        let size = 14.0 + near;
        let icon = crate::control_panel::sensor_icon(*sensor);
        crate::icon::draw(canvas, icon, Rect::new(cx - size * 0.5, cy - size * 0.5, size, size), 2.0, color.with_alpha(alpha));
    }
}

/// Marca Cairn (pirámide de losas) en `rect`.
pub fn draw_cairn_mark(canvas: &mut Canvas, rect: Rect, alpha: f32) {
    draw_cairn_mark_lifted(canvas, rect, alpha, 0.0);
}

/// Como [`draw_cairn_mark`], con las losas separadas hacia arriba según
/// `lift` (0 en reposo, 1 al pasar el puntero): cuanto más alta, más sube,
/// y la cima se inclina un poco, como una piedra que se equilibra.
pub fn draw_cairn_mark_lifted(canvas: &mut Canvas, rect: Rect, alpha: f32, lift: f32) {
    let point = |x: f32, y: f32| (rect.x + x * rect.w / 64.0, rect.y + y * rect.h / 64.0);
    let fill = |canvas: &mut Canvas, pts: &[(f32, f32)], c: u32, rise: f32, tilt: f32| {
        // Giro pequeño alrededor del centro de la losa.
        let (cx, cy) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        let (cx, cy) = (cx / pts.len() as f32, cy / pts.len() as f32);
        let (sin, cos) = tilt.sin_cos();
        let moved: Vec<(f32, f32)> = pts
            .iter()
            .map(|&(x, y)| {
                let (dx, dy) = (x - cx, y - cy);
                point(cx + dx * cos - dy * sin, cy + dx * sin + dy * cos - rise * lift)
            })
            .collect();
        canvas.fill_polygon(&moved, Color::hex(c).with_alpha(alpha), |_| 1.0);
    };
    fill(canvas, &[(10.8, 45.5), (52.5, 44.0), (59.5, 57.0), (4.5, 57.0)], 0x6669e8, 0.0, 0.0);
    fill(canvas, &[(20.7, 27.0), (42.5, 25.5), (49.8, 39.0), (13.4, 40.5)], 0x9da1ff, 4.0, -0.05 * lift);
    let tilt = 0.12 * lift;
    fill(canvas, &[(32.0, 7.0), (39.8, 20.5), (23.4, 22.0)], 0xd8d9ff, 9.0, tilt);
    fill(canvas, &[(32.0, 7.0), (39.8, 20.5), (32.0, 21.25)], 0xffc58d, 9.0, tilt);
}

#[cfg(test)]
mod tests {
    #[test]
    fn la_marca_se_eleva_y_rebota_al_pasar_el_puntero() {
        use crate::paint::{Canvas, Rect};
        // La cima sube: su primera fila pintada queda más arriba.
        let top = |lift: f32| {
            let mut c = Canvas::new(64, 64);
            super::draw_cairn_mark_lifted(&mut c, Rect::new(0.0, 0.0, 64.0, 64.0), 1.0, lift);
            (0..64).find(|y| (0..64).any(|x| c.data[y * 64 + x][3] > 0.5)).unwrap()
        };
        assert!(top(1.0) + 6 <= top(0.0));
        let mut state = super::TopbarState::new();
        state.set_logo_hover(true, false);
        let mut peak: f32 = 0.0;
        for _ in 0..90 {
            state.tick(1.0 / 60.0, false);
            peak = peak.max(state.logo_hover.value);
        }
        assert!(peak > 1.0, "rebota al llegar");
        assert!((state.logo_hover.value - 1.0).abs() < 0.01);
        if let Some(dir) = std::env::var_os("CAIRN_TOPBAR_PREVIEW") {
            let mut c = Canvas::new(200, 100);
            for (i, lift) in [0.0, 1.0].into_iter().enumerate() {
                super::draw_cairn_mark_lifted(&mut c, Rect::new(10.0 + i as f32 * 100.0, 15.0, 80.0, 80.0), 1.0, lift);
            }
            std::fs::write(std::path::Path::new(&dir).join("logo-hover.ppm"), c.to_ppm()).unwrap();
        }
    }

    #[test]
    fn la_marca_esconde_y_devuelve_las_ventanas() {
        use super::{desktop_toggle, DesktopToggle::*};
        // Dos visibles y una ya minimizada antes: solo se esconden las visibles.
        let all = [(1, false), (2, false), (3, true)];
        assert_eq!(desktop_toggle(&all, &[]), Hide(vec![1, 2]));
        // El segundo clic devuelve esas dos, no la que ya estaba minimizada.
        let hidden = [(1, true), (2, true), (3, true)];
        assert_eq!(desktop_toggle(&hidden, &[1, 2]), Restore(vec![1, 2]));
        // Si entre medias se abrió una, el clic vuelve a esconder.
        assert_eq!(desktop_toggle(&[(1, false), (2, true)], &[1, 2]), Hide(vec![1]));
        // Una cerrada mientras tanto no se intenta devolver.
        assert_eq!(desktop_toggle(&[(2, true)], &[1, 2]), Restore(vec![2]));
        assert_eq!(desktop_toggle(&[], &[]), Nothing);
    }

    use super::*;
    use crate::desktop_render::NoText;
    use crate::island::ISLAND_IDLE_WIDTH;

    fn model(title: &str, spaces: usize, active: usize) -> TopbarModel<'_> {
        TopbarModel { app: "Terminal", title, space_count: spaces, active_space: active, panel_open: false, sensors: &[], low_battery: false, update_available: false, battery: None }
    }

    #[test]
    fn islands_share_the_dynamic_island_row_and_never_overlap_it() {
        for output_w in [1024.0, 1280.0, 1920.0] {
            let max = left_max_width(output_w, ISLAND_IDLE_WIDTH);
            let l = layout(output_w, max, 4, privacy_width(3));
            let center_x = (output_w - ISLAND_IDLE_WIDTH) * 0.5;
            assert!(l.left.x + l.left.w <= center_x - CENTER_GAP + 0.5, "{output_w}");
            assert!(l.right.x >= center_x + ISLAND_IDLE_WIDTH + CENTER_GAP, "{output_w}");
            assert_eq!((l.left.y, l.left.h), (BAR_Y, BAR_H));
            assert_eq!((l.right.y, l.right.h), (BAR_Y, BAR_H));
            assert!(BAR_Y + BAR_H < EXCLUSIVE_ZONE as f32);
        }
    }

    #[test]
    fn la_bateria_va_en_la_isla_derecha_antes_de_los_botones() {
        let state = TopbarState::new();
        let mut m = model("x", 1, 0);
        m.battery = Some(BatteryLook::new(76, false, false, "horizontal", "beside"));
        let mut canvas = Canvas::new(1366, 60);
        let l = draw(&mut canvas, &state, &m, 1366.0, Color::hex(0x858ae3), &mut NoText);
        let b = l.battery.expect("con batería hay indicador");
        assert!(b.x >= l.right.x && b.x + b.w <= l.slots[CLIPBOARD_SLOT].x + 0.5);
        assert_eq!(l.hit(b.x + b.w * 0.5, b.y + 4.0), Some(TopbarHit::Battery));
        // Sin batería (equipo de escritorio) no ocupa sitio.
        let none = draw(&mut canvas, &state, &model("x", 1, 0), 1366.0, Color::hex(0x858ae3), &mut NoText);
        assert!(none.battery.is_none() && none.right.w + 60.0 < l.right.w);
    }

    #[test]
    fn hits_resolve_switcher_tray_and_pass_through_elsewhere() {
        let l = layout(1280.0, 300.0, 2, privacy_width(1));
        let s = l.switcher;
        assert_eq!(l.hit(s.x + 4.0, s.y + 4.0), Some(TopbarHit::Spaces));
        assert_eq!(l.hit(l.left.x + 12.0, l.left.y + 10.0), Some(TopbarHit::Logo));
        assert_eq!(l.hit(l.switcher.x + l.switcher.w + 6.0, l.left.y + 10.0), Some(TopbarHit::Left));
        for (slot, hit) in l.slots.iter().zip([TopbarHit::Clipboard, TopbarHit::Control, TopbarHit::Power, TopbarHit::Privacy]) {
            assert_eq!(l.hit(slot.x + slot.w * 0.5, slot.y + 4.0), Some(hit));
        }
        // Entre islas y bajo la barra no hay nada: el clic pasa a las ventanas.
        assert_eq!(l.hit(640.0, 100.0), None);
        assert_eq!(l.hit(l.left.x + l.left.w + 30.0, 20.0), None);
        // El selector siempre queda dentro de la isla izquierda.
        assert!(s.x > l.left.x && s.x + s.w <= l.left.x + l.left.w);
    }

    #[test]
    fn indicators_keep_power_in_place() {
        let mut c = Canvas::new(1280, 60);
        let l = draw_with_indicators(&mut c, &TopbarState::new(), &model("",1,0), 1280., Color::WHITE, &mut NoText, 3);
        assert_eq!(l.slots[POWER_SLOT].x, layout(1280., 220., 1, 0.).slots[POWER_SLOT].x);
        for (i, r) in l.indicators.iter().enumerate() {
            assert_eq!(l.hit(r.x + 8., r.y + 10.), Some(TopbarHit::Indicator(i)));
        }
        // Con versión nueva aparece el aviso, sin mover los botones fijos.
        let mut m = model("", 1, 0);
        m.update_available = true;
        let u = draw_with_indicators(&mut c, &TopbarState::new(), &m, 1280., Color::WHITE, &mut NoText, 3);
        let r = u.update.expect("aviso de actualización");
        assert_eq!(u.hit(r.x + 8., r.y + 10.), Some(TopbarHit::Update));
        assert_eq!(u.slots, l.slots);
        assert!(r.x > u.indicators[2].x && r.x < u.slots[CLIPBOARD_SLOT].x);
    }

    #[test]
    fn left_island_grows_with_the_title_and_stays_clamped() {
        let mut text = NoText;
        let max = left_max_width(1280.0, ISLAND_IDLE_WIDTH);
        let short = content_width(&model("", 1, 0), &mut text, max);
        let long = content_width(&model("cairn@cairn: ~/proyectos/muy/largo/para/caber", 1, 0), &mut text, max);
        assert!(long > short);
        assert!(long <= max);
        // Más escritorios ensanchan el selector.
        assert!(switcher_width(4) > switcher_width(1));
    }

    #[test]
    fn switcher_pill_springs_to_the_active_space_and_title_crossfades() {
        let mut state = TopbarState::new();
        let mut text = NoText;
        state.sync(&model("a", 3, 0), 1280.0, ISLAND_IDLE_WIDTH, &mut text, false);
        state.sync(&model("b", 3, 2), 1280.0, ISLAND_IDLE_WIDTH, &mut text, false);
        assert_eq!(state.space_pos.target, 2.0);
        assert!(state.crossfade.value < 0.01, "el título nuevo empieza invisible");
        let mut overshoot = false;
        for _ in 0..120 {
            state.tick(1.0 / 60.0, false);
            overshoot |= state.space_pos.value > 2.0;
        }
        assert!(overshoot, "la píldora rebota al llegar");
        assert!((state.space_pos.value - 2.0).abs() < 0.01);
        assert!(state.crossfade.value > 0.99);
        assert!(state.intro.iter().all(|i| (i.value - 1.0).abs() < 0.01));
    }

    #[test]
    fn privacy_appears_without_moving_the_buttons_and_leaves() {
        let mut state = TopbarState::new();
        let mut text = NoText;
        let mut m = model("a", 1, 0);
        state.sync(&m, 1280.0, ISLAND_IDLE_WIDTH, &mut text, true);
        state.tick(1.0, true);
        let before = layout(1280.0, 300.0, 1, state.privacy_w.value);
        assert_eq!(before.slots.len(), TRAY.len());
        m.sensors = &[Sensor::Microphone, Sensor::Screen];
        state.sync(&m, 1280.0, ISLAND_IDLE_WIDTH, &mut text, true);
        state.tick(1.0, true);
        let shown = layout(1280.0, 300.0, 1, state.privacy_w.value);
        assert_eq!(shown.slots[..TRAY.len()], before.slots[..]);
        assert!(shown.slots[PRIVACY_SLOT].w > 40.0 && shown.right.w > before.right.w);
        m.sensors = &[];
        state.sync(&m, 1280.0, ISLAND_IDLE_WIDTH, &mut text, true);
        state.tick(1.0, true);
        assert_eq!(layout(1280.0, 300.0, 1, state.privacy_w.value), before);
    }

    #[test]
    fn reduced_motion_jumps_without_animating() {
        let mut state = TopbarState::new();
        let mut text = NoText;
        state.sync(&model("a", 2, 0), 1280.0, ISLAND_IDLE_WIDTH, &mut text, true);
        state.sync(&model("b", 2, 1), 1280.0, ISLAND_IDLE_WIDTH, &mut text, true);
        state.tick(0.5, true);
        assert_eq!(state.space_pos.value, 1.0);
        assert!(!state.tick(1.0 / 60.0, true));
    }

    #[test]
    fn draws_three_glass_islands_without_touching_the_center() {
        let mut canvas = Canvas::new(1280, 60);
        let mut state = TopbarState::new();
        let mut text = NoText;
        let m = model("~", 2, 0);
        state.sync(&m, 1280.0, ISLAND_IDLE_WIDTH, &mut text, true);
        state.tick(1.0, true);
        let l = draw(&mut canvas, &state, &m, 1280.0, Color::hex(0x6366f1), &mut text);
        let alpha = |x: f32, y: f32| canvas.data[y as usize * 1280 + x as usize][3];
        assert!(alpha(l.left.x + l.left.w * 0.5, BAR_Y + BAR_H * 0.5) > 0.7);
        assert!(alpha(l.right.x + l.right.w * 0.5, BAR_Y + BAR_H * 0.5) > 0.7);
        assert!(alpha(640.0, BAR_Y + BAR_H * 0.5) < 0.05, "el centro es de la isla dinámica");
    }
}

#[cfg(all(test, target_os = "linux", feature = "fonts"))]
mod render_tests {
    use super::*;

    /// Con `CAIRN_TOPBAR_PREVIEW=DIR` deja `DIR/battery.ppm` (descargando y cargando).
    #[test]
    fn dibuja_la_bateria() {
        let mut text = crate::text::FontText::new().unwrap();
        let mut state = TopbarState::new();
        let looks = [
            (76, false, "horizontal", "beside"), (12, false, "horizontal", "beside"), (54, true, "horizontal", "beside"),
            (76, false, "horizontal", "inside"), (54, true, "horizontal", "inside"), (76, false, "horizontal", "none"),
            (76, false, "vertical", "beside"), (54, true, "vertical", "beside"), (76, false, "vertical", "inside"),
            (100, false, "vertical", "inside"), (12, false, "vertical", "none"), (54, true, "vertical", "none"),
        ];
        let mut canvas = Canvas::new(1366, 40 * looks.len());
        canvas.fill_rect(Rect::new(0.0, 0.0, 1366.0, 40.0 * looks.len() as f32), Color::hex(0x1a1d3d));
        for (i, (percent, charging, shape, place)) in looks.into_iter().enumerate() {
            // 100 % sin cargar en la lista hace de «conectada y llena».
            let battery = BatteryLook::new(percent, charging, percent == 100, shape, place);
            let m = TopbarModel { app: "Cairn", title: "", space_count: 1, active_space: 0, panel_open: false, sensors: &[], low_battery: false, update_available: false, battery: Some(battery) };
            state.sync(&m, 1366.0, 220.0, &mut text, true);
            state.tick(1.0, true);
            let mut row = Canvas::new(1366, 40);
            draw(&mut row, &state, &m, 1366.0, Color::hex(0x858ae3), &mut text);
            canvas.draw_canvas(&row, 0, i as i32 * 40);
        }
        if let Some(dir) = std::env::var_os("CAIRN_TOPBAR_PREVIEW") {
            std::fs::write(std::path::Path::new(&dir).join("battery.ppm"), canvas.to_ppm()).unwrap();
        }
    }
}
