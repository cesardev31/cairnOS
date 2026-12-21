//! Modelo de la Isla Dinámica (`cairn-desktop-src/cairn/src/islands/DynamicIsland.jsx`).
//!
//! Reposo con reloj y fecha; actividades en vivo (temporizador y avisos breves);
//! vista abierta con las pestañas Ahora, Temporizador y Bandeja. Se abre al
//! pasar el puntero (120 ms) o al pulsar, y se cierra al salir (240 ms).

use crate::i18n::tr;
use cairn_theme::motion::{MotionSpec, SpringIntegrator};
use cairn_theme::surfaces::RADII;

use crate::window::Rect;

pub const ISLAND_CLOSED_HEIGHT: f32 = 34.0;
pub const ISLAND_OPEN_HEIGHT: f32 = 214.0;
pub const ISLAND_OPEN_WIDTH: f32 = 448.0;
pub const ISLAND_IDLE_WIDTH: f32 = 190.0;
/// En reposo con hora de 12 horas («9:04 p. m.»): cabe la fecha sin recortar.
pub const ISLAND_IDLE_WIDE_WIDTH: f32 = 232.0;
pub const ISLAND_ACTIVITY_WIDTH: f32 = 276.0;
pub const ISLAND_TOP_MARGIN: f32 = 7.0;
/// Retardos de `enter` y `leave` del prototipo.
pub const HOVER_OPEN_SECS: f32 = 0.12;
pub const HOVER_CLOSE_SECS: f32 = 0.24;
/// Duración de un aviso breve (`flashMsg`).
pub const FLASH_SECS: f32 = 2.2;
/// Tiempo que una notificación queda visible en la isla compacta.
pub const NOTICE_SECS: f32 = 5.0;
/// Notificaciones que conserva la pestaña Avisos.
pub const NOTICE_LIMIT: usize = 20;
/// Tarjeta de una notificación entrante en la isla compacta.
pub const NOTICE_WIDTH: f32 = 372.0;
pub const NOTICE_HEIGHT: f32 = 64.0;
pub const NOTICE_RADIUS: f32 = 24.0;

/// Notificación recibida por `org.freedesktop.Notifications`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub body: String,
    /// Id de dock de la aplicación que la envió, para pintar su icono.
    pub icon: Option<String>,
}
/// Duraciones rápidas del temporizador (`PRESETS`).
pub const TIMER_PRESETS: [(u32, &str); 4] =
    [(60, "1 min"), (300, "5 min"), (600, "10 min"), (1500, "Pomodoro 25")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandTab {
    Calendar,
    Ahora,
    Timer,
    Avisos,
    Bandeja,
}

impl IslandTab {
    pub const ALL: [IslandTab; 5] = [IslandTab::Calendar, IslandTab::Ahora, IslandTab::Timer, IslandTab::Avisos, IslandTab::Bandeja];

    pub fn label(self) -> &'static str {
        match self {
            IslandTab::Calendar => tr("Calendario"),
            IslandTab::Ahora => tr("Ahora"),
            IslandTab::Timer => tr("Temporizador"),
            IslandTab::Avisos => tr("Avisos"),
            IslandTab::Bandeja => tr("Bandeja"),
        }
    }

    /// Nombre guardado en las preferencias (`island_tabs`).
    pub fn id(self) -> &'static str {
        match self {
            IslandTab::Calendar => "calendario",
            IslandTab::Ahora => "ahora",
            IslandTab::Timer => "temporizador",
            IslandTab::Avisos => "avisos",
            IslandTab::Bandeja => "bandeja",
        }
    }

    /// Vistas elegidas en Ajustes, en su orden; sin ninguna válida, todas.
    pub fn parse_list(list: &str) -> Vec<IslandTab> {
        let tabs: Vec<IslandTab> = Self::ALL.into_iter().filter(|t| list.split(',').any(|id| id.trim() == t.id())).collect();
        if tabs.is_empty() { Self::ALL.to_vec() } else { tabs }
    }

    pub fn icon(self) -> &'static str {
        match self {
            IslandTab::Calendar => "CalendarDays",
            IslandTab::Ahora => "Music2",
            IslandTab::Timer => "Timer",
            IslandTab::Avisos => "Bell",
            IslandTab::Bandeja => "Inbox",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IslandMode {
    Idle,
    Media { title: String, playing: bool },
    Timer { left_secs: u32, total_secs: u32, done: bool },
    Flash { text: String },
    /// Cambio de batería (cargador, nivel bajo, carga completa).
    Power { tone: crate::battery_alerts::PowerTone, text: String, percent: u8 },
    /// Notificación entrante: la isla crece a una tarjeta y luego se recoge.
    Notice(Notice),
}

/// Temporizador de la isla (`useTimer`): cuenta atrás real, con pausa.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IslandTimer {
    pub total_secs: u32,
    pub left_secs: f32,
    pub running: bool,
    pub done: bool,
}

impl IslandTimer {
    pub fn start(&mut self, total_secs: u32) {
        *self = Self {
            total_secs,
            left_secs: total_secs as f32,
            running: true,
            done: false,
        };
    }
    pub fn pause(&mut self) {
        self.running = false;
    }
    pub fn resume(&mut self) {
        if self.left_secs > 0.0 {
            self.running = true;
        }
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn active(&self) -> bool {
        self.running || self.done
    }
    /// Fracción restante para el anillo de progreso.
    pub fn fraction(&self) -> f32 {
        if self.total_secs == 0 {
            0.0
        } else {
            (self.left_secs / self.total_secs as f32).clamp(0.0, 1.0)
        }
    }
    /// Segundos restantes redondeados hacia arriba, como un reloj de cuenta atrás.
    pub fn left_whole(&self) -> u32 {
        self.left_secs.max(0.0).ceil() as u32
    }
    /// Avanza `dt` segundos; devuelve `true` en el instante en que termina.
    pub fn advance(&mut self, dt: f32) -> bool {
        if !self.running {
            return false;
        }
        self.left_secs -= dt;
        if self.left_secs <= 0.0 {
            self.left_secs = 0.0;
            self.running = false;
            self.done = true;
            return true;
        }
        false
    }
}

/// `m:ss` del prototipo (`mmss`).
pub fn mmss(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Acciones de las zonas pulsables de la isla abierta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IslandAction {
    Tab(IslandTab),
    Month(i32),
    Today,
    TimerPreset(u32),
    TimerPause,
    TimerResume,
    TimerReset,
    Media(crate::media::Command),
    MediaSelect,
    OpenFile(usize),
    /// Borra todas las notificaciones.
    ClearNotices,
    /// Descarta una notificación.
    DismissNotice(u32),
    /// Abre la notificación en su aplicación.
    OpenNotice(u32),
}

/// Archivo de la Bandeja (recientes del usuario).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFile {
    pub name: String,
    pub path: std::path::PathBuf,
}

/// Estado completo de la isla dinámica con resortes `380 / 34` y soporte `reduced-motion`.
#[derive(Debug, Clone)]
pub struct DynamicIslandState {
    pub hover: bool,
    pub pinned: bool,
    pub suppressed: bool,
    pub tab: IslandTab,
    pub month_offset: i32,
    pub mode: IslandMode,
    pub width: SpringIntegrator,
    /// La hora usa formato de 12 horas (más ancha).
    pub wide_clock: bool,
    pub height: SpringIntegrator,
    pub radius: SpringIntegrator,
    pub timer: IslandTimer,
    pub recent: Vec<RecentFile>,
    pub players: Vec<crate::media::Player>,
    pub player: Option<crate::media::Player>,
    /// Notificaciones, la más reciente primero.
    pub notices: Vec<Notice>,
    /// Notificaciones que llegaron sin que se abriera la pestaña Avisos.
    pub unread: usize,
    /// Elegido en Ajustes: abrir al pasar el puntero, fecha en reposo, música
    /// en la isla y segundos que se ve una notificación.
    pub open_on_hover: bool,
    pub show_date: bool,
    pub show_media: bool,
    pub notice_secs: f32,
    /// Cambio de `hover` pendiente y segundos que faltan para aplicarlo.
    pending_hover: Option<(bool, f32)>,
    flash_left: f32,
    /// Vistas que se enseñan (Ajustes → Isla), en su orden.
    pub tabs: Vec<IslandTab>,
    /// Posición (en pestañas) de la píldora de la pestaña elegida: se desliza.
    pub tab_pos: SpringIntegrator,
    /// Entrada del contenido al cambiar de pestaña (0 a 1) y su sentido (±1).
    pub tab_change: SpringIntegrator,
    pub tab_dir: f32,
    /// Entrada del contenido compacto al cambiar de modo (hora, música, aviso…).
    pub mode_change: SpringIntegrator,
}

impl Default for DynamicIslandState {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicIslandState {
    pub fn new() -> Self {
        Self {
            hover: false,
            pinned: false,
            suppressed: false,
            tab: IslandTab::Calendar,
            month_offset: 0,
            mode: IslandMode::Idle,
            width: SpringIntegrator::new(ISLAND_IDLE_WIDTH, MotionSpec::DYNAMIC_ISLAND),
            wide_clock: false,
            height: SpringIntegrator::new(ISLAND_CLOSED_HEIGHT, MotionSpec::DYNAMIC_ISLAND),
            radius: SpringIntegrator::new(RADII.island_closed_px, MotionSpec::DYNAMIC_ISLAND),
            timer: IslandTimer::default(),
            recent: Vec::new(),
            players: Vec::new(),
            player: None,
            notices: Vec::new(),
            unread: 0,
            open_on_hover: true,
            show_date: true,
            show_media: true,
            notice_secs: NOTICE_SECS,
            pending_hover: None,
            flash_left: 0.0,
            tabs: IslandTab::ALL.to_vec(),
            tab_pos: SpringIntegrator::new(0.0, MotionSpec::SEGMENTED),
            tab_change: SpringIntegrator::new(1.0, MotionSpec::SEGMENTED),
            tab_dir: 1.0,
            mode_change: SpringIntegrator::new(1.0, MotionSpec::SEGMENTED),
        }
    }

    /// Lugar de `tab` entre las vistas que se enseñan.
    pub fn tab_index(&self, tab: IslandTab) -> Option<usize> {
        self.tabs.iter().position(|t| *t == tab)
    }

    /// Cambia de pestaña: la píldora se desliza y el contenido entra desde ese lado.
    /// Una vista quitada en Ajustes no se abre.
    pub fn set_tab(&mut self, tab: IslandTab) {
        let (Some(to), from) = (self.tab_index(tab), self.tab_index(self.tab)) else { return };
        if tab == self.tab {
            return;
        }
        self.tab_dir = if from.is_some_and(|f| f > to) { -1.0 } else { 1.0 };
        self.tab = tab;
        self.tab_pos.target = to as f32;
        self.tab_change.value = 0.0;
        self.tab_change.velocity = 0.0;
        self.tab_change.target = 1.0;
    }

    /// Pone `tab` sin animar (al abrir la isla).
    fn jump_tab(&mut self, tab: IslandTab) {
        let tab = if self.tab_index(tab).is_some() { tab } else { self.tabs[0] };
        self.tab = tab;
        let i = self.tab_index(tab).unwrap_or(0) as f32;
        self.tab_pos.value = i;
        self.tab_pos.target = i;
        self.tab_pos.velocity = 0.0;
        self.tab_change.value = 1.0;
        self.tab_change.target = 1.0;
    }

    pub fn is_open(&self) -> bool {
        (self.hover || self.pinned) && !self.suppressed
    }

    /// Ancho objetivo exacto de `DynamicIsland.jsx`:
    /// `open ? 448 : idle ? 190 : flash ? min(360, 96 + len * 7.4) : 276`.
    pub fn target_width(&self) -> f32 {
        if self.is_open() {
            return ISLAND_OPEN_WIDTH;
        }
        match &self.mode {
            // El contador de avisos sin leer ocupa 22 px más.
            IslandMode::Idle => {
                let base = match (self.show_date, self.wide_clock) {
                    (true, false) => ISLAND_IDLE_WIDTH,
                    (true, true) => ISLAND_IDLE_WIDE_WIDTH,
                    (false, wide) => if wide { 124.0 } else { 88.0 },
                };
                base + if self.unread > 0 { 22.0 } else { 0.0 }
            }
            IslandMode::Flash { text } => (96.0 + (text.chars().count() as f32) * 7.4).min(360.0),
            // La pila ocupa algo más que el icono de un aviso normal.
            IslandMode::Power { text, .. } => (110.0 + (text.chars().count() as f32) * 7.4).min(380.0),
            IslandMode::Notice(_) => NOTICE_WIDTH,
            IslandMode::Media { .. } | IslandMode::Timer { .. } => ISLAND_ACTIVITY_WIDTH,
        }
    }

    /// Progreso de apertura (0 cerrada, 1 abierta) según la altura animada.
    pub fn openness(&self) -> f32 {
        ((self.height.value - ISLAND_CLOSED_HEIGHT) / (ISLAND_OPEN_HEIGHT - ISLAND_CLOSED_HEIGHT))
            .clamp(0.0, 1.0)
    }

    pub fn sync_targets(&mut self, reduced_motion: bool) {
        let open = self.is_open();
        let notice = matches!(self.mode, IslandMode::Notice(_));
        self.width.set_target(self.target_width(), reduced_motion);
        self.height.set_target(
            if open {
                ISLAND_OPEN_HEIGHT
            } else if notice {
                NOTICE_HEIGHT
            } else {
                ISLAND_CLOSED_HEIGHT
            },
            reduced_motion,
        );
        self.radius.set_target(
            if open {
                RADII.island_open_px
            } else if notice {
                NOTICE_RADIUS
            } else {
                RADII.island_closed_px
            },
            reduced_motion,
        );
    }

    pub fn set_mode(&mut self, mode: IslandMode, reduced_motion: bool) {
        if matches!(mode, IslandMode::Timer { done: true, .. }) {
            self.set_tab(IslandTab::Timer);
        }
        // Otro tipo de contenido compacto: entra subiendo y aparece.
        if std::mem::discriminant(&mode) != std::mem::discriminant(&self.mode) && !reduced_motion {
            self.mode_change.value = 0.0;
            self.mode_change.velocity = 0.0;
            self.mode_change.target = 1.0;
        }
        match mode {
            IslandMode::Flash { .. } => self.flash_left = FLASH_SECS,
            IslandMode::Power { tone, .. } => self.flash_left = tone.secs(),
            IslandMode::Notice(_) => self.flash_left = self.notice_secs,
            _ => {}
        }
        self.mode = mode;
        self.sync_targets(reduced_motion);
    }

    /// Lo que suena, si se quiere ver en la isla cerrada.
    pub fn shown_player(&self) -> Option<&crate::media::Player> {
        self.player.as_ref().filter(|_| self.show_media)
    }

    /// Aplica lo elegido en Ajustes.
    pub fn configure(&mut self, hover: bool, date: bool, media: bool, notice_secs: u8, tabs: Vec<IslandTab>, reduced_motion: bool) {
        (self.open_on_hover, self.show_date, self.show_media) = (hover, date, media);
        if !tabs.is_empty() && tabs != self.tabs {
            self.tabs = tabs;
            let tab = self.tab;
            self.jump_tab(tab);
        }
        self.notice_secs = notice_secs as f32;
        self.refresh_mode(reduced_motion);
        self.sync_targets(reduced_motion);
    }

    /// Modo compacto derivado del estado: aviso, temporizador o reposo.
    fn refresh_mode(&mut self, reduced_motion: bool) {
        if self.flash_left > 0.0 {
            return;
        }
        let mode = if self.timer.active() {
            IslandMode::Timer {
                left_secs: self.timer.left_whole(),
                total_secs: self.timer.total_secs,
                done: self.timer.done,
            }
        } else {
            if let Some(p) = self.shown_player() {
                IslandMode::Media { title: p.title.clone(), playing: p.playing }
            } else { IslandMode::Idle }
        };
        if mode != self.mode {
            self.set_mode(mode, reduced_motion);
        }
    }

    /// Aviso breve (`flashMsg`): se muestra 2,2 s y vuelve al modo anterior.
    pub fn flash(&mut self, text: impl Into<String>, reduced_motion: bool) {
        self.set_mode(IslandMode::Flash { text: text.into() }, reduced_motion);
    }

    /// Aviso de batería: como `flash`, con icono y color propios.
    pub fn power(&mut self, tone: crate::battery_alerts::PowerTone, text: String, percent: u8, reduced_motion: bool) {
        self.set_mode(IslandMode::Power { tone, text, percent }, reduced_motion);
    }

    /// Segundos desde que apareció el aviso actual (para sus animaciones).
    pub fn flash_elapsed(&self) -> f32 {
        match &self.mode {
            IslandMode::Power { tone, .. } => (tone.secs() - self.flash_left).max(0.0),
            _ => (FLASH_SECS - self.flash_left).max(0.0),
        }
    }

    /// Muestra una notificación en la isla y la guarda en Avisos. Si `id`
    /// ya existe, la sustituye (`replaces_id`).
    pub fn notify(&mut self, notice: Notice, reduced_motion: bool) {
        self.keep(notice.clone());
        self.set_mode(IslandMode::Notice(notice), reduced_motion);
    }

    /// Guarda una notificación en Avisos sin enseñarla («No molestar»).
    pub fn keep(&mut self, notice: Notice) {
        let replaced = self.notices.iter().any(|n| n.id == notice.id);
        self.notices.retain(|n| n.id != notice.id);
        self.notices.insert(0, notice);
        self.notices.truncate(NOTICE_LIMIT);
        if !replaced && !(self.is_open() && self.tab == IslandTab::Avisos) {
            self.unread = (self.unread + 1).min(self.notices.len());
        }
    }

    /// Retira una notificación (`CloseNotification` o la × de Avisos).
    pub fn dismiss(&mut self, id: u32, reduced_motion: bool) {
        self.notices.retain(|n| n.id != id);
        self.unread = self.unread.min(self.notices.len());
        if matches!(&self.mode, IslandMode::Notice(n) if n.id == id) {
            self.flash_left = 0.0;
            self.mode = IslandMode::Idle;
            self.refresh_mode(reduced_motion);
            self.sync_targets(reduced_motion);
        }
    }

    /// Notificación que muestra ahora la tarjeta compacta.
    pub fn banner(&self) -> Option<&Notice> {
        match &self.mode {
            IslandMode::Notice(n) => Some(n),
            _ => None,
        }
    }

    /// ¿Hay un aviso visible en la isla compacta?
    pub fn flashing(&self) -> bool {
        self.flash_left > 0.0
    }

    fn open_calendar(&mut self) {
        self.month_offset = 0;
        self.jump_tab(IslandTab::Calendar);
    }

    pub fn click_open(&mut self, reduced_motion: bool) {
        if !self.is_open() && !self.suppressed {
            self.open_calendar();
            // Con avisos sin leer (o uno en pantalla) se abre directamente en Avisos.
            if (self.unread > 0 || self.banner().is_some()) && self.tab_index(IslandTab::Avisos).is_some() {
                self.jump_tab(IslandTab::Avisos);
                self.unread = 0;
            }
            if self.banner().is_some() {
                self.flash_left = 0.0;
                self.mode = IslandMode::Idle;
            }
            self.pinned = true;
            self.hover = true;
            self.pending_hover = None;
            self.sync_targets(reduced_motion);
        }
    }

    pub fn escape_close(&mut self, reduced_motion: bool) {
        self.pinned = false;
        self.hover = false;
        self.pending_hover = None;
        self.sync_targets(reduced_motion);
    }

    /// El puntero entra en la isla: se abre tras 120 ms si sigue dentro.
    pub fn pointer_enter(&mut self) {
        self.pending_hover = (!self.hover && (self.open_on_hover || self.pinned)).then_some((true, HOVER_OPEN_SECS));
    }

    /// El puntero sale: se cierra tras 240 ms. El shell no ve los clics dentro
    /// de otras ventanas, así que salir también suelta la isla fijada con clic.
    pub fn pointer_leave(&mut self) {
        self.pending_hover = (self.hover || self.pinned).then_some((false, HOVER_CLOSE_SECS));
    }

    pub fn set_suppressed(&mut self, suppressed: bool, reduced_motion: bool) {
        self.suppressed = suppressed;
        if suppressed {
            self.pinned = false;
            self.hover = false;
        }
        self.sync_targets(reduced_motion);
    }

    /// Aplica una acción de la vista abierta.
    pub fn apply(&mut self, action: &IslandAction, reduced_motion: bool) {
        match action {
            IslandAction::Month(delta) => self.month_offset = (self.month_offset + delta).clamp(-12000, 12000),
            IslandAction::Today => self.month_offset = 0,
            IslandAction::Tab(tab) => self.set_tab(*tab),
            IslandAction::ClearNotices => {
                self.notices.clear();
                self.unread = 0;
            }
            IslandAction::DismissNotice(id) | IslandAction::OpenNotice(id) => self.dismiss(*id, reduced_motion),
            IslandAction::TimerPreset(secs) => self.timer.start(*secs),
            IslandAction::TimerPause => self.timer.pause(),
            IslandAction::TimerResume => self.timer.resume(),
            IslandAction::TimerReset => self.timer.reset(),
            IslandAction::OpenFile(_) | IslandAction::Media(_) | IslandAction::MediaSelect => {}
        }
        if self.is_open() && self.tab == IslandTab::Avisos {
            self.unread = 0;
            self.sync_targets(reduced_motion);
        }
        self.refresh_mode(reduced_motion);
    }

    /// ¿Hay retardos o cuentas atrás que exijan despertar pronto?
    pub fn wants_timers(&self) -> bool {
        self.pending_hover.is_some() || self.flash_left > 0.0 || self.timer.running
    }

    /// Avanza retardos, aviso y temporizador `dt` segundos. Devuelve si hay
    /// que repintar y, si el temporizador acaba de terminar, su duración.
    pub fn advance(&mut self, dt: f32, reduced_motion: bool) -> (bool, Option<u32>) {
        let mut changed = false;
        if let Some((open, left)) = self.pending_hover {
            let left = left - dt;
            if left <= 0.0 {
                self.pending_hover = None;
                if !open {
                    self.pinned = false;
                }
                if open && !self.is_open() { self.open_calendar(); }
                self.hover = open;
                if open && self.unread > 0 && self.tab_index(IslandTab::Avisos).is_some() {
                    self.jump_tab(IslandTab::Avisos);
                    self.unread = 0;
                }
                self.sync_targets(reduced_motion);
                changed = true;
            } else {
                self.pending_hover = Some((open, left));
            }
        }
        if self.flash_left > 0.0 {
            self.flash_left -= dt;
            if self.flash_left <= 0.0 {
                self.flash_left = 0.0;
                self.mode = IslandMode::Idle;
                self.sync_targets(reduced_motion);
                changed = true;
            }
        }
        let before = self.timer.left_whole();
        let finished = self.timer.advance(dt);
        if finished {
            self.set_tab(IslandTab::Timer);
        }
        if finished || before != self.timer.left_whole() {
            changed = true;
        }
        self.refresh_mode(reduced_motion);
        (changed, finished.then_some(self.timer.total_secs))
    }

    pub fn tick(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        let a = self.width.step_px(dt_secs, reduced_motion);
        let b = self.height.step_px(dt_secs, reduced_motion);
        let c = self.radius.step(dt_secs, reduced_motion)
            | self.tab_pos.step(dt_secs, reduced_motion)
            | self.tab_change.step(dt_secs, reduced_motion)
            | self.mode_change.step(dt_secs, reduced_motion);
        // Los avisos de batería se animan mientras se ven.
        let power = !reduced_motion && matches!(self.mode, IslandMode::Power { .. });
        a || b || c || power
    }

    /// Rectángulo centrado en la parte superior de la pantalla (`top = 7`).
    pub fn rect(&self, output_w: f32) -> Rect {
        Rect::new(
            (output_w - self.width.value) * 0.5,
            ISLAND_TOP_MARGIN,
            self.width.value,
            self.height.value,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_expands_and_collapses_matching_jsx_geometry() {
        let mut island = DynamicIslandState::new();
        assert_eq!(island.target_width(), 190.0);
        assert_eq!(island.height.value, 34.0);

        island.set_mode(
            IslandMode::Flash {
                text: String::from("Wi-Fi conectado"),
            },
            false,
        );
        assert!((island.target_width() - (96.0 + 15.0 * 7.4)).abs() < 1e-4);

        island.click_open(false);
        assert!(island.is_open());
        assert_eq!(island.target_width(), 448.0);
        for _ in 0..120 {
            island.tick(1.0 / 60.0, false);
        }
        assert!((island.height.value - 214.0).abs() < 0.5);
        assert!((island.radius.value - 28.0).abs() < 0.5);
        assert!(island.openness() > 0.99);

        // Reduced motion salta de inmediato al cerrar.
        island.escape_close(true);
        assert!(!island.is_open());
        assert_eq!(island.height.value, 34.0);
        assert_eq!(island.radius.value, 17.0);
    }

    #[test]
    fn calendar_opens_first_and_resets_on_hover() {
        let mut island = DynamicIslandState::new();
        island.click_open(true);
        assert_eq!(IslandTab::ALL[0], IslandTab::Calendar);
        assert_eq!(island.tab, IslandTab::Calendar);
        island.apply(&IslandAction::Month(-1), true);
        assert_eq!(island.month_offset, -1);
        island.apply(&IslandAction::Today, true);
        assert_eq!(island.month_offset, 0);
        island.apply(&IslandAction::Tab(IslandTab::Ahora), true);
        island.escape_close(true);
        island.pointer_enter();
        island.advance(0.2, true);
        assert_eq!(island.tab, IslandTab::Calendar);
    }

    #[test]
    fn timer_done_switches_tab_to_timer() {
        let mut island = DynamicIslandState::new();
        island.set_mode(
            IslandMode::Timer {
                left_secs: 0,
                total_secs: 300,
                done: true,
            },
            true,
        );
        assert_eq!(island.tab, IslandTab::Timer);
    }

    #[test]
    fn hover_abre_y_cierra_con_retardo() {
        let mut island = DynamicIslandState::new();
        island.pointer_enter();
        assert!(island.wants_timers());
        island.advance(0.1, true);
        assert!(!island.is_open(), "aún no han pasado 120 ms");
        island.advance(0.03, true);
        assert!(island.is_open());
        assert_eq!(island.height.value, ISLAND_OPEN_HEIGHT);

        // Salir y volver antes de 240 ms no la cierra.
        island.pointer_leave();
        island.advance(0.2, true);
        island.pointer_enter();
        island.advance(0.5, true);
        assert!(island.is_open());

        // Salir la cierra aunque se hubiera fijado con clic.
        island.click_open(true);
        island.pointer_leave();
        island.advance(0.25, true);
        assert!(!island.is_open() && !island.pinned);
        assert!(!island.wants_timers());
    }

    #[test]
    fn temporizador_cuenta_pausa_y_termina() {
        let mut island = DynamicIslandState::new();
        island.apply(&IslandAction::TimerPreset(60), true);
        assert_eq!(island.target_width(), ISLAND_ACTIVITY_WIDTH);
        assert!(matches!(island.mode, IslandMode::Timer { left_secs: 60, done: false, .. }));

        island.advance(10.0, true);
        assert_eq!(island.timer.left_whole(), 50);
        island.apply(&IslandAction::TimerPause, true);
        island.advance(10.0, true);
        assert_eq!(island.timer.left_whole(), 50);
        island.apply(&IslandAction::TimerResume, true);

        island.tab = IslandTab::Ahora;
        let (_, finished) = island.advance(60.0, true);
        assert_eq!(finished, Some(60));
        assert!(island.timer.done && !island.timer.running);
        assert_eq!(island.tab, IslandTab::Timer);
        assert!(matches!(island.mode, IslandMode::Timer { done: true, .. }));

        island.apply(&IslandAction::TimerReset, true);
        assert_eq!(island.mode, IslandMode::Idle);
        assert_eq!(island.target_width(), ISLAND_IDLE_WIDTH);
    }

    #[test]
    fn aviso_breve_vuelve_al_temporizador() {
        let mut island = DynamicIslandState::new();
        island.apply(&IslandAction::TimerPreset(300), true);
        island.flash("Copiado al portapapeles", true);
        assert!(matches!(island.mode, IslandMode::Flash { .. }));
        island.advance(1.0, true);
        assert!(matches!(island.mode, IslandMode::Flash { .. }));
        island.advance(1.3, true);
        assert!(matches!(island.mode, IslandMode::Timer { .. }));
    }

    #[test]
    fn notificacion_crece_se_recoge_y_queda_sin_leer() {
        let mut island = DynamicIslandState::new();
        island.notify(Notice { id: 7, app: "Brave".into(), title: "Hola".into(), body: "cuerpo".into(), icon: None }, true);
        island.tick(1.0, true);
        assert_eq!(island.height.value, NOTICE_HEIGHT);
        assert_eq!(island.width.value, NOTICE_WIDTH);
        assert_eq!(island.unread, 1);
        island.advance(NOTICE_SECS + 0.1, true);
        island.tick(1.0, true);
        assert_eq!(island.height.value, ISLAND_CLOSED_HEIGHT);
        assert!(island.banner().is_none());
        // Al abrirla va a Avisos y los marca como leídos.
        island.click_open(true);
        island.apply(&IslandAction::Tab(IslandTab::Avisos), true);
        assert_eq!(island.tab, IslandTab::Avisos);
        assert_eq!(island.unread, 0);
        island.apply(&IslandAction::DismissNotice(7), true);
        assert!(island.notices.is_empty());
        island.notify(Notice { id: 8, app: String::new(), title: "a".into(), body: String::new(), icon: None }, true);
        island.apply(&IslandAction::ClearNotices, true);
        assert!(island.notices.is_empty() && island.unread == 0);
    }

    #[test]
    fn ajustes_de_la_isla() {
        let mut island = DynamicIslandState::new();
        island.configure(false, false, true, 8, IslandTab::ALL.to_vec(), true);
        assert!(island.width.value < 100.0, "sin fecha se queda en la hora");
        // Solo con clic: pasar el puntero no la abre, pulsar sí.
        island.pointer_enter();
        island.advance(1.0, true);
        assert!(!island.is_open());
        island.click_open(true);
        assert!(island.is_open());
        island.escape_close(true);
        island.notify(Notice { id: 1, app: String::new(), title: "a".into(), body: String::new(), icon: None }, true);
        island.advance(6.0, true);
        assert!(island.banner().is_some());
        island.advance(2.5, true);
        assert!(island.banner().is_none());
    }

    #[test]
    fn formato_mmss() {
        assert_eq!(mmss(0), "0:00");
        assert_eq!(mmss(65), "1:05");
        assert_eq!(mmss(1500), "25:00");
    }

    #[test]
    fn las_pestanas_se_deslizan_y_las_vistas_quitadas_no_se_abren() {
        let mut island = DynamicIslandState::new();
        island.configure(true, true, true, 8, IslandTab::parse_list("calendario,temporizador,avisos"), false);
        assert_eq!(island.tabs, vec![IslandTab::Calendar, IslandTab::Timer, IslandTab::Avisos]);
        island.click_open(false);
        assert_eq!(island.tab, IslandTab::Calendar);
        island.apply(&IslandAction::Tab(IslandTab::Avisos), false);
        assert_eq!((island.tab, island.tab_pos.target, island.tab_dir), (IslandTab::Avisos, 2.0, 1.0));
        assert!(island.tab_change.value < 0.01, "el contenido nuevo entra desde cero");
        let mut middle = false;
        for _ in 0..60 {
            island.tick(1.0 / 60.0, false);
            middle |= island.tab_pos.value > 0.5 && island.tab_pos.value < 1.5;
        }
        assert!(middle, "la píldora pasa por la pestaña del medio");
        assert!((island.tab_pos.value - 2.0).abs() < 0.01 && island.tab_change.value > 0.99);
        island.apply(&IslandAction::Tab(IslandTab::Calendar), false);
        assert_eq!(island.tab_dir, -1.0, "volver atrás entra desde la izquierda");
        // Una vista quitada en Ajustes no se abre.
        island.apply(&IslandAction::Tab(IslandTab::Bandeja), false);
        assert_eq!(island.tab, IslandTab::Calendar);
        assert_eq!(IslandTab::parse_list("nada"), IslandTab::ALL.to_vec());
    }

    #[test]
    fn el_modo_compacto_nuevo_entra_animado() {
        let mut island = DynamicIslandState::new();
        island.flash("Hola", false);
        assert!(island.mode_change.value < 0.01);
        for _ in 0..60 {
            island.tick(1.0 / 60.0, false);
        }
        assert!(island.mode_change.value > 0.99);
    }
}
