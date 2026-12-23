//! Onboarding de instalación: estado de la interfaz y composición Cairn.
use crate::{
    desktop_render::{self, TextPainter, TextStyle},
    icon,
    paint::{Canvas, Color, Rect, Shadow},
    topbar::draw_cairn_mark,
};
use cairn_installer::{Account, Disk, GIB, Plan, Reply, Request};
use crate::i18n::{tr, trf};
use crate::store::{BROWSERS, CATEGORIES, Choice};
use cairn_theme::colors::Accent;
const STEPS: [&str; 8] = [
    "Bienvenida",
    "Idioma y región",
    "Apariencia",
    "Disco de destino",
    "Tu cuenta",
    "Conexión",
    "Aplicaciones",
    "Revisar e instalar",
];
/// Último paso: el resumen antes de instalar.
const REVIEW: usize = STEPS.len() - 1;
/// Menú desplegable abierto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Language,
    Region,
    Keyboard,
}
#[derive(Clone, Debug)]
pub enum Action {
    Next,
    Back,
    Step(usize),
    /// Modo claro, oscuro o automático (`light`, `dark`, `auto`).
    Mode(&'static str),
    Accent(usize),
    Wallpaper(usize),
    Dock(usize),
    Language(usize),
    Region(&'static str),
    Clock(bool),
    Menu(Menu),
    Motion,
    Keyboard(&'static str),
    Disk(usize),
    Advanced(bool),
    Esp,
    Root(i32),
    Field(usize),
    Confirm,
    Install,
    Finish,
    Refresh,
    /// Enciende o apaga el Wi-Fi.
    WifiToggle,
    /// Elige una red (su SSID).
    WifiChoose(Vec<u8>),
    /// Conecta con la contraseña escrita.
    WifiJoin,
    WifiReveal,
    /// Cierra el asistente y abre el escritorio del medio live, sin instalar.
    Try,
    DiskPage(i32),
    /// Navegador elegido (índice en `browsers`).
    Browser(usize),
    /// Añade o quita una app (índice en `catalog`).
    App(usize),
    /// Filtra por categoría (índice en `CATEGORIES`).
    Category(usize),
    AppPage(i32),
}
pub struct Widget {
    pub rect: Rect,
    pub label: String,
    pub action: Action,
    pub enabled: bool,
    pub field: bool,
}
pub struct Onboarding {
    pub step: usize,
    pub reached: usize,
    pub disk_page: usize,
    pub account: Account,
    /// Nombre, usuario, contraseña, repetición, búsqueda de apps y clave del Wi-Fi.
    pub fields: [String; 6],
    pub disks: Vec<Disk>,
    pub selected: Option<usize>,
    pub advanced: bool,
    pub esp: u64,
    pub root: u64,
    pub plan: Option<Plan>,
    pub accepted: bool,
    pub error: String,
    pub widgets: Vec<Widget>,
    pub focus: Option<usize>,
    pub hover: Option<usize>,
    pub installing: bool,
    pub progress: u8,
    pub message: String,
    pub done: bool,
    pub close: bool,
    pub menu: Option<Menu>,
    /// Wi-Fi: redes a la vista y lo que hay que pedirle a `cairn-wifi`.
    pub wifi: crate::wifi::Picker,
    pub wifi_out: Vec<crate::wifi::Command>,
    /// Hora y fecha locales para la muestra de formato.
    pub clock: (String, String),
    /// Navegadores del catálogo y el elegido: sin uno no se puede seguir.
    pub browsers: Vec<Choice>,
    pub browser: Option<usize>,
    /// Las demás apps del catálogo y cuáles se instalarán.
    pub catalog: Vec<Choice>,
    pub picked: Vec<bool>,
    pub category: usize,
    pub app_page: usize,
    app_pages: usize,
    backdrop: Option<Canvas>,
    preview: Option<Canvas>,
    thumbs: Vec<Canvas>,
    /// Iconos reales de Flathub ya escalados al mosaico, por id de Flathub.
    /// Mientras no llegan (o sin red) se dibuja el color y el glifo del catálogo.
    icons: std::collections::HashMap<String, Canvas>,
}
impl Default for Onboarding {
    fn default() -> Self {
        let all = crate::store::choices();
        let browsers: Vec<Choice> = BROWSERS.iter().filter_map(|b| all.iter().find(|c| c.id == *b).cloned()).collect();
        let catalog: Vec<Choice> = all.into_iter().filter(|c| !BROWSERS.contains(&c.id)).collect();
        Self {
            step: 0,
            reached: 0,
            disk_page: 0,
            account: Account::default(),
            fields: [String::new(), "cairn".into(), String::new(), String::new(), String::new(), String::new()],
            disks: Vec::new(),
            selected: None,
            advanced: false,
            esp: 512,
            root: 0,
            plan: None,
            accepted: false,
            error: String::new(),
            widgets: Vec::new(),
            focus: None,
            hover: None,
            installing: false,
            progress: 0,
            message: String::new(),
            done: false,
            close: false,
            menu: None,
            wifi: crate::wifi::Picker::default(),
            wifi_out: Vec::new(),
            clock: (String::new(), String::new()),
            browsers,
            browser: None,
            picked: vec![false; catalog.len()],
            catalog,
            category: 0,
            app_page: 0,
            app_pages: 1,
            backdrop: None,
            preview: None,
            thumbs: Vec::new(),
            icons: std::collections::HashMap::new(),
        }
    }
}
impl Onboarding {
    fn wifi_press(&mut self, press: crate::wifi::Press) {
        if let Some(command) = self.wifi.press(press) {
            self.wifi_out.push(command);
        }
    }
    /// Ids de Flathub cuyos iconos aún faltan: primero los navegadores.
    pub fn missing_icons(&self) -> Vec<String> {
        self.browsers.iter().chain(&self.catalog).map(|c| c.flathub.to_string()).filter(|id| !self.icons.contains_key(id)).collect()
    }
    /// Guarda el icono descargado de una app, ya al tamaño del mosaico.
    pub fn set_icon(&mut self, flathub_id: String, icon: &Canvas) {
        self.icons.insert(flathub_id, crate::app_icons::scale(icon, TILE as usize, TILE as usize));
    }
    /// Nombre visible de cada app del catálogo, por id de Flathub.
    pub fn app_titles(&self) -> Vec<(String, String)> {
        self.browsers.iter().chain(&self.catalog).map(|c| (c.flathub.to_string(), c.title.to_string())).collect()
    }
    /// Apps marcadas para instalar, por id de Flathub.
    pub fn chosen_apps(&self) -> Vec<String> {
        self.catalog.iter().zip(&self.picked).filter(|(_, on)| **on).map(|(c, _)| c.flathub.to_string()).collect()
    }
    /// Índices de `catalog` que se ven con la categoría y la búsqueda actuales.
    fn visible_apps(&self) -> Vec<usize> {
        let query = crate::apps::normalize(self.fields[4].trim());
        let category = CATEGORIES[self.category].0;
        let mut out: Vec<usize> = (0..self.catalog.len())
            .filter(|&i| {
                let c = &self.catalog[i];
                (category == "all" || c.category == category)
                    && query.split_whitespace().all(|w| crate::apps::normalize(&format!("{} {} {}", c.title, c.summary, tr(c.summary))).contains(w))
            })
            .collect();
        out.sort_by_key(|&i| !self.catalog[i].featured);
        out
    }
    fn fill_account_apps(&mut self) {
        self.account.browser = self.browser.and_then(|i| self.browsers.get(i)).map(|b| b.flathub.to_string()).unwrap_or_default();
        self.account.apps = self.chosen_apps();
    }
    pub fn refresh(&mut self) {
        let mut reply = None;
        let result = cairn_installer::exchange(&Request::List, |v| reply = Some(v));
        match reply {
            Some(Reply::Disks { disks }) => {
                self.disks = disks;
                self.selected = None;
                self.disk_page = 0;
                self.plan = None;
                self.accepted = false;
                self.error.clear()
            }
            Some(Reply::Error { message }) => self.error = message,
            _ => self.error = result.err().unwrap_or(tr("No se encontraron discos").into()),
        }
    }
    fn get_plan(&mut self) -> bool {
        let Some(d) = self.selected.and_then(|i| self.disks.get(i)) else {
            self.error = tr("Selecciona un disco disponible").into();
            return false;
        };
        let mut reply = None;
        let result = cairn_installer::exchange(
            &Request::Plan {
                disk_id: d.id.clone(),
                esp_mib: if self.advanced { self.esp } else { 512 },
                root_gib: if self.advanced { self.root } else { 0 },
            },
            |v| reply = Some(v),
        );
        match reply {
            Some(Reply::Plan { plan }) => {
                self.plan = Some(plan);
                true
            }
            Some(Reply::Error { message }) => {
                self.error = message;
                false
            }
            _ => {
                self.error = result.err().unwrap_or(tr("No se pudo revisar el disco").into());
                false
            }
        }
    }
    pub fn activate(&mut self, action: Action) -> Option<Request> {
        if self.installing {
            return None;
        }
        self.error.clear();
        if !matches!(action, Action::Menu(_)) {
            self.menu = None;
        }
        match action {
            Action::Next => {
                if self.step == 3 && !self.get_plan() {
                    return None;
                }
                if self.step == 4 {
                    self.account.display_name = self.fields[0].clone();
                    self.account.username = self.fields[1].clone();
                    if self.fields[2] != self.fields[3] {
                        self.error = tr("Las contraseñas no coinciden").into();
                        return None;
                    }
                    if let Err(e) = self.account.validate(&self.fields[2]) {
                        self.error = e;
                        return None;
                    }
                }
                if self.step == 2 {
                    self.refresh();
                }
                if self.step == 6 && self.browser.is_none() {
                    self.error = tr("Elige un navegador para continuar").into();
                    return None;
                }
                if self.step < REVIEW {
                    self.step += 1;
                    self.reached = self.reached.max(self.step);
                    self.focus = None;
                    self.hover = None
                }
            }
            Action::Back => {
                self.step = self.step.saturating_sub(1);
                self.focus = None
            }
            Action::Step(i) => {
                if i <= self.reached {
                    if i == REVIEW {
                        self.account.display_name = self.fields[0].clone();
                        self.account.username = self.fields[1].clone();
                        if self.fields[2] != self.fields[3] {
                            self.error = tr("Las contraseñas no coinciden").into();
                            return None;
                        }
                        if let Err(e) = self.account.validate(&self.fields[2]) {
                            self.error = e;
                            return None;
                        }
                        if !self.get_plan() {
                            return None;
                        }
                        self.accepted = false;
                    }
                    self.step = i;
                    self.focus = None
                }
            }
            Action::Mode(m) => {
                self.account.mode = m.into();
                self.account.dark = m != "light"
            }
            Action::Wallpaper(i) => {
                if let Some(w) = crate::preferences::WALLPAPERS.get(i) {
                    self.account.wallpaper = w.0.into();
                    self.preview = None
                }
            }
            Action::Dock(i) => {
                if let Some(d) = crate::preferences::DOCKS.get(i) {
                    self.account.dock = d.0.into()
                }
            }
            Action::Language(i) => {
                if let Some(l) = crate::i18n::LANGUAGES.get(i) {
                    self.account.language = l.id.into();
                    // La región sigue al idioma salvo que ya sea de ese idioma.
                    if !self.account.region.starts_with(&format!("{}_", l.id)) {
                        self.account.region = l.locale.into();
                    }
                    self.account.keyboard = keyboard_for(l.id).into();
                }
            }
            Action::Region(r) => self.account.region = r.into(),
            Action::Clock(h24) => self.account.clock_24h = h24,
            Action::Menu(m) => self.menu = if self.menu == Some(m) { None } else { Some(m) },
            Action::Accent(i) => self.account.accent = Accent::ALL[i].id().into(),
            Action::Motion => self.account.reduced_motion = !self.account.reduced_motion,
            Action::Keyboard(k) => self.account.keyboard = k.into(),
            Action::Disk(i) => {
                self.selected = Some(i);
                self.accepted = false;
                self.plan = None
            }
            Action::Advanced(v) => {
                self.advanced = v;
                self.accepted = false;
                self.plan = None
            }
            Action::Esp => {
                self.esp = match self.esp {
                    256 => 512,
                    512 => 1024,
                    _ => 256,
                };
                self.plan = None;
                self.accepted = false
            }
            Action::Root(delta) => {
                self.root = if delta > 0 {
                    if self.root == 0 {
                        8
                    } else {
                        self.root.saturating_add(delta as u64)
                    }
                } else {
                    self.root.saturating_sub((-delta) as u64)
                };
                self.plan = None;
                self.accepted = false
            }
            Action::Field(_) => {}
            Action::Refresh => self.refresh(),
            Action::WifiToggle => self.wifi_press(crate::wifi::Press::Toggle),
            Action::WifiChoose(ssid) => {
                self.fields[5].clear();
                self.wifi_press(crate::wifi::Press::Choose(ssid))
            }
            Action::WifiJoin => {
                self.wifi.password = std::mem::take(&mut self.fields[5]);
                self.wifi_press(crate::wifi::Press::Join)
            }
            Action::WifiReveal => self.wifi_press(crate::wifi::Press::Reveal),
            Action::DiskPage(d) => {
                let max = self.disks.len().saturating_sub(1) / 2;
                self.disk_page = if d < 0 {
                    self.disk_page.saturating_sub(1)
                } else {
                    (self.disk_page + 1).min(max)
                };
            }
            Action::Browser(i) => self.browser = Some(i).filter(|i| *i < self.browsers.len()),
            Action::App(i) => {
                if let Some(on) = self.picked.get_mut(i) {
                    *on = !*on
                }
            }
            Action::Category(i) => {
                self.category = i.min(CATEGORIES.len() - 1);
                self.app_page = 0
            }
            Action::AppPage(d) => {
                self.app_page = if d < 0 { self.app_page.saturating_sub(1) } else { (self.app_page + 1).min(self.app_pages.saturating_sub(1)) }
            }
            Action::Confirm => self.accepted = !self.accepted,
            Action::Install => {
                if !self.accepted {
                    self.error = tr("Confirma que se borrará el disco seleccionado").into();
                    return None;
                }
                let reviewed = self.plan.clone();
                if !self.get_plan() {
                    return None;
                }
                if reviewed != self.plan {
                    self.accepted = false;
                    self.error = tr("El diseño cambió. Revisa el resumen y vuelve a confirmar").into();
                    return None;
                }
                self.account.display_name = self.fields[0].clone();
                self.account.username = self.fields[1].clone();
                if let Err(e) = self.account.validate(&self.fields[2]) {
                    self.error = e;
                    return None;
                }
                if self.fields[2] != self.fields[3] {
                    self.error = tr("Las contraseñas no coinciden").into();
                    return None;
                }
                self.fill_account_apps();
                if let Err(e) = self.account.validate_apps() {
                    self.error = e;
                    return None;
                }
                let plan = self.plan.clone().unwrap();
                self.installing = true;
                self.message = tr("Preparando la instalación").into();
                return Some(Request::Install {
                    confirmation: plan.token.clone(),
                    plan,
                    account: self.account.clone(),
                    password: std::mem::take(&mut self.fields[2]),
                });
            }
            Action::Finish => self.close = true,
            Action::Try => {
                // cairn-session ve la marca y abre el escritorio en lugar de cerrar.
                let marker = std::env::var_os("XDG_RUNTIME_DIR").map(|d| std::path::PathBuf::from(d).join("cairn-try"));
                match marker.map(|m| std::fs::write(m, b"")) {
                    Some(Ok(())) => self.close = true,
                    _ => self.error = tr("No se pudo abrir el escritorio").into(),
                }
            }
        }
        None
    }
    /// Idioma del asistente antes de elegir uno: el inglés es el que más gente entiende.
    pub fn start_in(&mut self, id: &str) {
        if let Some(l) = crate::i18n::index(id).map(|i| &crate::i18n::LANGUAGES[i]) {
            self.account.language = l.id.into();
            self.account.region = l.locale.into();
            self.account.keyboard = keyboard_for(l.id).into();
            self.adopt();
        }
    }
    /// Aplica ya el idioma y el teclado elegidos: el compositor lee estas
    /// preferencias, así que la contraseña se escribe con el teclado que se usará
    /// después, y el escritorio de prueba se abre en el mismo idioma.
    pub fn adopt(&self) {
        crate::i18n::set(&self.account.language);
        let mut d = crate::preferences::load().unwrap_or_default();
        d.language = self.account.language.clone();
        d.region = self.account.region.clone();
        d.keyboard = self.account.keyboard.clone();
        if let Err(e) = crate::preferences::save(&d) {
            eprintln!("cairn-onboarding: no se guardó el idioma: {e}");
        }
        crate::i18n::set(&self.account.language);
    }
    pub fn receive(&mut self, r: Reply) {
        match r {
            Reply::Progress { percent, message } => {
                self.progress = percent;
                self.message = message
            }
            Reply::Done { .. } => {
                self.done = true;
                self.installing = false;
                self.fields[2].clear();
                self.fields[3].clear()
            }
            Reply::Error { message } => {
                self.error = message;
                self.installing = false;
                self.accepted = false
            }
            _ => {}
        }
    }
    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        // Lo último dibujado queda encima (por ejemplo, el menú desplegable).
        self.widgets.iter().rposition(|w| {
            w.enabled
                && x >= w.rect.x as f64
                && y >= w.rect.y as f64
                && x < (w.rect.x + w.rect.w) as f64
                && y < (w.rect.y + w.rect.h) as f64
        })
    }
    pub fn input(&mut self, text: &str) {
        if let Some(Action::Field(i)) = self
            .focus
            .and_then(|i| self.widgets.get(i))
            .map(|w| w.action.clone())
        {
            if self.fields[i].len() + text.len() <= 128 && !text.chars().any(char::is_control) {
                self.fields[i].push_str(text);
                self.accepted = false;
                self.app_page = 0
            }
        }
    }
    pub fn backspace(&mut self) {
        if let Some(Action::Field(i)) = self
            .focus
            .and_then(|i| self.widgets.get(i))
            .map(|w| w.action.clone())
        {
            self.fields[i].pop();
            self.accepted = false;
            self.app_page = 0
        }
    }
    fn push(&mut self, r: Rect, action: Action, enabled: bool, field: bool) -> usize {
        self.widgets.push(Widget {
            rect: r,
            label: String::new(),
            action,
            enabled,
            field,
        });
        self.widgets.len() - 1
    }
    fn hot(&self, i: usize) -> bool {
        self.hover == Some(i) && self.widgets[i].enabled
    }
    fn account_missing(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.fields[0].trim().is_empty() {
            v.push(tr("tu nombre"))
        }
        let mut a = self.account.clone();
        a.username = self.fields[1].clone();
        if a.validate("una contraseña válida larga").is_err() {
            v.push(tr("un usuario válido"))
        }
        if self.fields[2].chars().count() < 12 {
            v.push(tr("una contraseña de 12 caracteres"))
        } else if self.fields[2] != self.fields[3] {
            v.push(tr("repetir la misma contraseña"))
        }
        v
    }
    fn accent(&self) -> Accent {
        Accent::ALL
            .into_iter()
            .find(|a| a.id() == self.account.accent)
            .unwrap_or(Accent::Indigo)
    }
    fn summary(&self) -> (&'static str, Vec<(String, String)>) {
        let kb = keyboard_label(&self.account.keyboard).to_string();
        let pending = |s: &str| if s.trim().is_empty() { tr("Pendiente").to_string() } else { s.to_string() };
        match self.step {
            1 => (tr("Idioma y región"), vec![
                (tr("Idioma").into(), language_label(&self.account.language).into()),
                (tr("Región").into(), crate::formats::name(&self.account.region)),
                (tr("Teclado").into(), kb),
            ]),
            2 => (tr("Apariencia"), vec![
                (tr("Modo").into(), mode_label(&self.account.mode).into()),
                (tr("Acento").into(), accent_label(self.accent()).into()),
                (tr("Movimiento").into(), if self.account.reduced_motion { tr("Reducido") } else { tr("Completo") }.into()),
            ]),
            3 => (tr("Disco de destino"), vec![
                (tr("Disco").into(), self.selected.and_then(|i| self.disks.get(i)).map(|d| d.name.clone()).unwrap_or(tr("Sin elegir").into())),
                (tr("Tamaño").into(), self.selected.and_then(|i| self.disks.get(i)).map(|d| format!("{:.1} GiB", d.bytes as f64 / GIB as f64)).unwrap_or("—".into())),
                (tr("Modo").into(), if self.advanced { tr("Avanzado") } else { tr("Sencillo") }.into()),
            ]),
            4 => (tr("Tu cuenta"), vec![
                (tr("Nombre").into(), pending(&self.fields[0])),
                (tr("Usuario").into(), pending(&self.fields[1])),
                (tr("Contraseña").into(), if self.fields[2].chars().count() >= 12 && self.fields[2] == self.fields[3] { tr("Lista") } else { tr("Pendiente") }.into()),
            ]),
            5 => (tr("Red"), vec![
                (tr("Conexión").into(), if network().iter().any(|n| n.up) { tr("Conectado") } else { tr("Sin conexión") }.into()),
                ("Wi-Fi".into(), if self.wifi.report.link == cairn_wifi::Link::Connected { cairn_wifi::name(&self.wifi.report.ssid) } else { "—".into() }),
            ]),
            6 => (tr("Aplicaciones"), vec![
                (tr("Navegador").into(), self.browser.and_then(|i| self.browsers.get(i)).map_or(tr("Sin elegir").into(), |b| b.title.to_string())),
                (tr("Más apps").into(), self.picked.iter().filter(|x| **x).count().to_string()),
                (tr("Descarga").into(), tr("Al instalar").into()),
            ]),
            _ => (tr("Instalación"), vec![
                (tr("Sistema").into(), "CairnOS".into()),
                (tr("Arranque").into(), "UEFI".into()),
                ("Internet".into(), tr("Para tus apps").into()),
            ]),
        }
    }
    pub fn paint(&mut self, width: u32, height: u32, text: &mut dyn TextPainter) -> Canvas {
        self.widgets.clear();
        let (w, h) = (width as f32, height as f32);
        let mut c = Canvas::new(width as usize, height as usize);
        if self.backdrop.as_ref().is_none_or(|b| b.width != c.width || b.height != c.height) {
            let mut b = Canvas::new(c.width, c.height);
            desktop_render::draw_wallpaper(&mut b, &desktop_render::LAGO_ALPINO);
            self.backdrop = Some(b);
        }
        c.draw_canvas(self.backdrop.as_ref().unwrap(), 0, 0);
        let accent = Color::from(self.accent().rgb());
        let mut p = Painter { c: &mut c, t: text, accent };
        let card = card_rect(w, h);
        let (x, y, cw, ch) = (card.x, card.y, card.w, card.h);
        p.c.drop_shadow(card, 26., Shadow { offset_x: 0., offset_y: 30., blur: 70., spread: 0., color: Color::hex(0x0a0b2a).with_alpha(0.55) });
        p.c.fill_rounded_with(card, 26., |t| Color::hex(0x2a2e6c).lerp(Color::hex(0x1e2150), t).with_alpha(0.97));
        p.c.radial_glow(x + cw * 0.62, y + ch * 0.32, 340., Color::hex(0x8b6fc9).with_alpha(0.16), &[(0.0, 1.0), (1.0, 0.0)]);
        let side = Rect::new(x, y, SIDE, ch);
        p.c.fill_rounded(side, 26., Color::hex(0x161840).with_alpha(0.42));
        p.c.fill_rounded(Rect::new(x + SIDE - 26., y, 26., ch), 0., Color::hex(0x161840).with_alpha(0.0));
        p.c.fill_rounded(Rect::new(x + SIDE, y + 1., 1., ch - 2.), 0., WHITE.with_alpha(0.08));
        p.c.stroke_rounded(card, 26., 1., WHITE.with_alpha(0.11));
        // Barra lateral: marca, pasos y resumen.
        for (i, col) in [0xff5f57u32, 0xfebc2e, 0x28c840].iter().enumerate() {
            p.c.fill_circle(x + 27. + i as f32 * 20., y + 26., 6., Color::hex(*col));
        }
        draw_cairn_mark(p.c, Rect::new(x + 20., y + 46., 32., 32.), 1.);
        let end = p.spaced(x + 60., y + 69., "CAIRN", 15., 700., TEXT, 3.2);
        p.text(end + 6., y + 69., "os", 10., 600., MUTED);
        let total = STEPS.len();
        let current = if self.done { total - 1 } else { self.step };
        p.spaced(x + 20., y + 111., &trf("PASO {} DE {}", &[&(current + 1), &total]), 10.5, 700., MUTED, 1.6);
        for (i, label) in STEPS.iter().enumerate() {
            let row = Rect::new(x + 20., y + 124. + i as f32 * 40., SIDE - 40., 38.);
            let enabled = i <= self.reached && !self.installing && !self.done;
            let id = self.push(row, Action::Step(i), enabled, false);
            let done = self.done || i < current;
            if i == current {
                p.c.fill_rounded(row, 10., accent.lerp(Color::hex(0x1c1e4a), 0.45).with_alpha(0.75));
            } else if self.hot(id) {
                p.c.fill_rounded(row, 10., WHITE.with_alpha(0.05));
            }
            let (cx, cy) = (row.x + 22., row.y + 19.);
            if done || i == current {
                p.c.fill_circle(cx, cy, 11., accent);
            } else {
                p.c.fill_circle(cx, cy, 11., WHITE.with_alpha(0.25));
                p.c.fill_circle(cx, cy, 10., Color::hex(0x1d1f4c));
            }
            if done && i != current {
                icon::draw(p.c, "Check", Rect::new(cx - 6.5, cy - 6.5, 13., 13.), 3., WHITE);
            } else {
                p.text_c(cx, cy + 4., &(i + 1).to_string(), 10.5, 700., if i == current { WHITE } else { MUTED });
            }
            p.text(row.x + 46., row.y + 24., tr(label), 13.5, if i == current { 600. } else { 400. }, if i == current || done { TEXT } else { MUTED });
        }
        let (title, rows) = self.summary();
        let sh = 44. + rows.len() as f32 * 26.;
        let sum = Rect::new(x + 20., y + ch - 20. - sh, SIDE - 40., sh);
        p.panel(sum, 14.);
        p.text(sum.x + 15., sum.y + 26., title, 12., 600., MUTED);
        for (i, (k, v)) in rows.iter().enumerate() {
            let ry = sum.y + 52. + i as f32 * 26.;
            p.text(sum.x + 15., ry, k, 12., 400., MUTED);
            let fitted = ellipsis(p.t, v, sum.w * 0.55, 12., 600.);
            p.text_r(sum.x + sum.w - 15., ry, &fitted, 12., 600., TEXT);
        }
        // Contenido.
        let mx = x + SIDE + 40.;
        let mw = cw - SIDE - 80.;
        let foot = y + ch - 72.;
        p.c.fill_rounded(Rect::new(x + SIDE + 1., foot, cw - SIDE - 2., 1.), 0., WHITE.with_alpha(0.07));
        if self.done {
            self.paint_done(&mut p, mx, mw, y, foot);
        } else if self.installing {
            self.paint_installing(&mut p, mx, mw, y, foot);
        } else {
            let headed = !matches!(self.step, 0 | REVIEW);
            let mut top = y + 160.;
            if headed {
                let (eyebrow, heading, sub) = HEADERS[self.step];
                let (eyebrow, heading, mut sub) = (tr(eyebrow), tr(heading), tr(sub));
                if self.step == 6 && !network().iter().any(|n| n.up) {
                    sub = tr("Sin internet ahora: se descargarán de Flathub la primera vez que entres con conexión. Vuelve a Conexión para elegir una red.");
                }
                p.text(mx, y + 46., eyebrow, 13., 600., LAVENDER);
                p.text(mx, y + 84., heading, 32., 700., TEXT);
                let end = p.wrap(mx, y + 116., mw - 140., sub, 14.5, MUTED, 21., false);
                top = end + 23.;
            }
            match self.step {
                0 => self.paint_welcome(&mut p, mx, mw, y, foot),
                1 => self.paint_region(&mut p, mx, mw, top),
                2 => self.paint_appearance(&mut p, mx, mw, top),
                3 => self.paint_disk(&mut p, mx, mw, top),
                4 => self.paint_account(&mut p, mx, mw, top),
                5 => self.paint_network(&mut p, mx, mw, top, foot),
                6 => self.paint_apps(&mut p, mx, mw, top, foot),
                _ => self.paint_review(&mut p, mx, mw, y, foot),
            }
            let back = Rect::new(mx, foot + 14., 104., 44.);
            let id = self.push(back, Action::Back, self.step > 0, false);
            p.secondary(back, tr("Atrás"), Some("ArrowLeft"), self.step > 0, self.hot(id));
            if !matches!(self.step, 0 | REVIEW) {
                let next = next_rect(card);
                let ok = (self.step != 3 || self.selected.is_some()) && (self.step != 6 || self.browser.is_some());
                let id = self.push(next, Action::Next, ok, false);
                p.primary(next, tr("Continuar"), Some("ArrowRight"), ok, self.hot(id));
            }
        }
        if !self.error.is_empty() {
            let r = Rect::new(mx, foot - 52., mw, 40.);
            p.c.fill_rounded(r, 11., Color::hex(0xf4a68a).with_alpha(0.12));
            p.c.stroke_rounded(r, 11., 1., Color::hex(0xf4a68a).with_alpha(0.35));
            icon::draw(p.c, "Info", Rect::new(r.x + 13., r.y + 11., 18., 18.), 2., CORAL);
            let fitted = ellipsis(p.t, tr(&self.error), r.w - 60., 13., 500.);
            p.text(r.x + 42., r.y + 25., &fitted, 13., 500., CORAL);
        }
        c
    }
    fn paint_welcome(&mut self, p: &mut Painter, mx: f32, mw: f32, y: f32, foot: f32) {
        let cx = mx + mw / 2.;
        let mid = (y + foot) / 2.;
        let tile = Rect::new(cx - 52., mid - 250., 104., 104.);
        p.c.fill_rounded(tile, 28., WHITE.with_alpha(0.07));
        p.c.stroke_rounded(tile, 28., 1., WHITE.with_alpha(0.14));
        draw_cairn_mark(p.c, Rect::new(cx - 34., mid - 234., 68., 68.), 1.);
        p.text_c(cx, mid - 76., tr("Bienvenido a Cairn"), 44., 700., TEXT);
        p.text_c(cx, mid - 36., tr("Tu sistema. Tus reglas."), 20., 600., LAVENDER);
        p.wrap(cx, mid + 6., 520., tr("CairnOS es un sistema operativo propio construido desde fuentes verificadas sobre Linux, con un escritorio hecho desde cero. En unos minutos tendrás un equipo a tu medida."), 15., MUTED, 22., true);
        let chips = [("Box", tr("Desde fuentes")), ("ShieldCheck", tr("Firmado y verificado")), ("Palette", tr("A tu manera"))];
        let widths: Vec<f32> = chips.iter().map(|(_, l)| p.t.measure(l, style(13., 600., TEXT)) + 46.).collect();
        let mut chip_x = cx - (widths.iter().sum::<f32>() + 10. * 2.) / 2.;
        for ((ic, l), cw) in chips.iter().zip(widths) {
            let r = Rect::new(chip_x, mid + 92., cw, 32.);
            p.c.fill_rounded(r, 16., WHITE.with_alpha(0.06));
            p.c.stroke_rounded(r, 16., 1., WHITE.with_alpha(0.14));
            icon::draw(p.c, ic, Rect::new(r.x + 13., r.y + 9., 14., 14.), 2., TEXT);
            p.text(r.x + 33., r.y + 21., l, 13., 600., TEXT);
            chip_x += cw + 10.;
        }
        let bw = (p.t.measure(tr("Probar sin instalar"), style(14., 600., TEXT)) + 40.).max(170.);
        let r = Rect::new(cx - 10. - bw, mid + 152., bw, 50.);
        let id = self.push(r, Action::Next, true, false);
        p.primary(r, tr("Instalar"), Some("ArrowRight"), true, self.hot(id));
        // Desde el USB se puede usar CairnOS tal cual, sin tocar los discos.
        let r = Rect::new(cx + 10., mid + 152., bw, 50.);
        let id = self.push(r, Action::Try, true, false);
        p.secondary(r, tr("Probar sin instalar"), None, true, self.hot(id));
        // El idioma, a la vista desde el principio: cada uno con su propio nombre.
        let widths = crate::i18n::LANGUAGES.each_ref().map(|l| p.t.measure(l.name, style(12.5, 600., TEXT)) + 24.);
        let mut at = cx - (widths.iter().sum::<f32>() + 6. * (widths.len() - 1) as f32) / 2.;
        for (i, w) in widths.into_iter().enumerate() {
            let l = &crate::i18n::LANGUAGES[i];
            let r = Rect::new(at, mid + 226., w, 30.);
            let id = self.push(r, Action::Language(i), true, false);
            let chosen = self.account.language == l.id;
            p.c.fill_rounded(r, 15., if chosen { p.accent.with_alpha(0.4) } else { WHITE.with_alpha(if self.hot(id) { 0.1 } else { 0.05 }) });
            p.text_c(at + w / 2., r.y + 20., l.name, 12.5, 600., if chosen { WHITE } else { MUTED });
            at += w + 6.;
        }
    }
    fn paint_region(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let col = (mw - 20.) / 2.;
        p.text(mx, top + 4., tr("Idioma del sistema"), 12.5, 600., MUTED);
        let lang = Rect::new(mx, top + 16., col, 46.);
        let id = self.push(lang, Action::Menu(Menu::Language), true, false);
        p.select(lang, "Languages", language_label(&self.account.language), true, self.hot(id) || self.menu == Some(Menu::Language));
        p.text(mx + col + 20., top + 4., tr("Región"), 12.5, 600., MUTED);
        let region = Rect::new(mx + col + 20., top + 16., col, 46.);
        let id = self.push(region, Action::Menu(Menu::Region), true, false);
        let name = ellipsis(p.t, &crate::formats::name(&self.account.region), col - 80., 15., 500.);
        p.select(region, "MapPin", &name, true, self.hot(id) || self.menu == Some(Menu::Region));
        p.text(mx, top + 92., tr("Distribución de teclado"), 12.5, 600., MUTED);
        let r = Rect::new(mx, top + 104., col, 46.);
        let id = self.push(r, Action::Menu(Menu::Keyboard), true, false);
        let kb = keyboard_label(&self.account.keyboard);
        p.select(r, "Keyboard", kb, true, self.hot(id) || self.menu == Some(Menu::Keyboard));
        p.text(mx + col + 20., top + 92., tr("Formato horario"), 12.5, 600., MUTED);
        let seg = Rect::new(mx + col + 20., top + 104., 240., 46.);
        p.segmented(seg, &[tr("24 horas"), tr("12 horas")], (!self.account.clock_24h) as usize);
        let half = (seg.w - 8.) / 2.;
        self.push(Rect::new(seg.x + 4., seg.y + 4., half, seg.h - 8.), Action::Clock(true), true, false);
        self.push(Rect::new(seg.x + 4. + half, seg.y + 4., half, seg.h - 8.), Action::Clock(false), true, false);
        // Muestra con la región y el formato elegidos.
        let card = Rect::new(mx, top + 174., mw, 92.);
        p.panel(card, 14.);
        let ic = Rect::new(card.x + 17., card.y + 24., 44., 44.);
        p.c.fill_rounded(ic, 12., p.accent.with_alpha(0.28));
        icon::draw(p.c, "Clock", Rect::new(ic.x + 11., ic.y + 11., 22., 22.), 2., TEXT);
        p.text(card.x + 77., card.y + 28., tr("Así verás la fecha, la hora y los números"), 12., 500., MUTED);
        let now = crate::clock::local_time();
        let time = crate::clock::strings(now, self.account.clock_24h).0;
        let sample = crate::formats::sample(&self.account.region, (now.year, now.month, now.day));
        let (when, numbers) = match &sample {
            Some(s) => (format!("{} · {time}", s.date), format!("{} · {}", s.number, s.money)),
            None => (format!("{} · {time}", self.clock.1), String::new()),
        };
        p.text(card.x + 77., card.y + 56., &when, 18., 700., TEXT);
        p.text(card.x + 77., card.y + 77., &numbers, 12.5, 400., MUTED);
        p.wrap(mx, top + 298., mw, tr("Se aplican al escritorio instalado y puedes cambiarlos luego en Ajustes. Elige el teclado que coincide con las teclas de tu equipo; se usará en la consola, la pantalla de inicio y el escritorio."), 12.5, MUTED, 19., false);
        // Menús desplegables, encima de lo demás.
        let (anchor, options): (Rect, Vec<(Action, String, bool)>) = match self.menu {
            Some(Menu::Language) => (lang, crate::i18n::LANGUAGES.iter().enumerate().map(|(i, l)| (Action::Language(i), l.name.to_string(), self.account.language == l.id)).collect()),
            Some(Menu::Region) => {
                let prefix = format!("{}_", self.account.language);
                (region, crate::formats::REGIONS.iter().filter(|r| r.starts_with(&prefix)).map(|r| (Action::Region(*r), crate::formats::name(r), self.account.region == *r)).collect())
            }
            Some(Menu::Keyboard) => (r, cairn_installer::KEYBOARDS.into_iter().map(|k| (Action::Keyboard(k), keyboard_label(k).to_string(), self.account.keyboard == k)).collect()),
            None => return,
        };
        // Las listas largas van en dos columnas.
        let cols = if options.len() > 8 { 2 } else { 1 };
        let rows = options.len().div_ceil(cols);
        let row_h = if rows > 8 { 32. } else { 40. };
        let mw2 = if cols == 2 { (mw).min(anchor.w * 2. + 20.) } else { anchor.w };
        let mx2 = if anchor.x + mw2 > mx + mw { mx + mw - mw2 } else { anchor.x };
        let m = Rect::new(mx2, anchor.y + anchor.h + 6., mw2, 10. + rows as f32 * row_h);
        p.c.drop_shadow(m, 14., Shadow { offset_x: 0., offset_y: 14., blur: 30., spread: 0., color: Color::hex(0x05061a).with_alpha(0.5) });
        p.c.fill_rounded(m, 14., Color::hex(0x2c3070));
        p.c.stroke_rounded(m, 14., 1., WHITE.with_alpha(0.14));
        let cw = (m.w - 10.) / cols as f32;
        for (i, (action, label, sel)) in options.into_iter().enumerate() {
            let (c, r) = (i / rows, i % rows);
            let o = Rect::new(m.x + 5. + c as f32 * cw, m.y + 5. + r as f32 * row_h, cw, row_h);
            let id = self.push(o, action, true, false);
            if sel || self.hot(id) {
                p.c.fill_rounded(o, 10., if sel { p.accent.with_alpha(0.45) } else { WHITE.with_alpha(0.07) });
            }
            let fitted = ellipsis(p.t, &label, cw - 50., 13.5, 500.);
            p.text(o.x + 14., o.y + row_h / 2. + 5., &fitted, 13.5, 500., TEXT);
            if sel {
                icon::draw(p.c, "Check", Rect::new(o.x + o.w - 30., o.y + row_h / 2. - 8., 16., 16.), 2.5, TEXT);
            }
        }
    }
    fn paint_appearance(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let col = (mw - 30.) * 0.52;
        p.text(mx, top + 4., tr("Modo"), 13., 600., TEXT);
        let seg = Rect::new(mx, top + 16., col.min(360.), 44.);
        let modes = ["light", "dark", "auto"];
        let current = modes.iter().position(|m| *m == self.account.mode).unwrap_or(1);
        p.segmented(seg, &[tr("Claro"), tr("Oscuro"), tr("Automático")], current);
        let third = (seg.w - 8.) / 3.;
        for (i, m) in modes.into_iter().enumerate() {
            self.push(Rect::new(seg.x + 4. + i as f32 * third, seg.y + 4., third, seg.h - 8.), Action::Mode(m), true, false);
        }
        p.text(mx, top + 90., tr("Color de acento"), 13., 600., TEXT);
        p.text_r(mx + col, top + 90., accent_label(self.accent()), 12.5, 400., MUTED);
        for (i, a) in Accent::ALL.into_iter().enumerate() {
            let cx = mx + 18. + i as f32 * 46.;
            let cy = top + 122.;
            let id = self.push(Rect::new(cx - 19., cy - 19., 38., 38.), Action::Accent(i), true, false);
            let sel = self.account.accent == a.id();
            if sel {
                p.c.fill_circle(cx, cy, 20., WHITE.with_alpha(0.85));
                p.c.fill_circle(cx, cy, 18., Color::hex(0x23265c));
            } else if self.hot(id) {
                p.c.fill_circle(cx, cy, 20., WHITE.with_alpha(0.25));
            }
            p.c.fill_circle(cx, cy, 16., Color::from(a.rgb()));
            if sel {
                icon::draw(p.c, "Check", Rect::new(cx - 8., cy - 8., 16., 16.), 3., WHITE);
            }
        }
        // Fondos: miniaturas pintadas igual que el escritorio.
        p.text(mx, top + 172., tr("Fondo"), 13., 600., TEXT);
        p.text_r(mx + col, top + 172., tr(crate::preferences::label(&crate::preferences::WALLPAPERS, &self.account.wallpaper)), 12.5, 400., MUTED);
        let n = crate::preferences::WALLPAPERS.len() as f32;
        let tw = (col - (n - 1.) * 10.) / n;
        let th = (tw * 0.6).round();
        if self.thumbs.len() != crate::preferences::WALLPAPERS.len() || self.thumbs.first().is_some_and(|t| t.width != tw as usize) {
            self.thumbs = crate::preferences::WALLPAPERS
                .iter()
                .map(|(id, _)| {
                    let mut b = Canvas::new(tw as usize, th as usize);
                    desktop_render::draw_wallpaper(&mut b, desktop_render::wallpaper(id));
                    b.mask_rounded(Rect::new(0., 0., tw, th), 10., 1.);
                    b
                })
                .collect();
        }
        for (i, (id, _)) in crate::preferences::WALLPAPERS.iter().enumerate() {
            let r = Rect::new(mx + i as f32 * (tw + 10.), top + 186., tw, th);
            let hit = self.push(r, Action::Wallpaper(i), true, false);
            p.c.draw_canvas(&self.thumbs[i], r.x as i32, r.y as i32);
            let sel = self.account.wallpaper == *id;
            let outline = Rect::new(r.x - 3., r.y - 3., r.w + 6., r.h + 6.);
            if sel {
                p.c.stroke_rounded(outline, 13., 2.5, p.accent.lerp(WHITE, 0.35));
            } else {
                p.c.stroke_rounded(r, 10., 1., WHITE.with_alpha(if self.hot(hit) { 0.5 } else { 0.18 }));
            }
        }
        let dy = top + 186. + th + 34.;
        p.text(mx, dy, tr("Panel y dock"), 13., 600., TEXT);
        let seg = Rect::new(mx, dy + 12., col.min(360.), 44.);
        let docks = crate::preferences::DOCKS;
        let current = docks.iter().position(|d| d.0 == self.account.dock).unwrap_or(0);
        p.segmented(seg, &[tr("Flotante"), tr("Barra"), tr("Lateral")], current);
        let third = (seg.w - 8.) / 3.;
        for i in 0..docks.len() {
            self.push(Rect::new(seg.x + 4. + i as f32 * third, seg.y + 4., third, seg.h - 8.), Action::Dock(i), true, false);
        }
        let row = Rect::new(mx, dy + 74., col, 64.);
        let id = self.push(row, Action::Motion, true, false);
        p.toggle_row(row, "Sparkles", tr("Reducir movimiento"), tr("Animaciones más suaves y breves."), self.account.reduced_motion, self.hot(id));
        // Vista previa del escritorio con el modo y el acento elegidos.
        let px = mx + col + 30.;
        let pw = mw - col - 30.;
        p.text(px, top + 4., tr("Vista previa"), 13., 600., TEXT);
        let pr = Rect::new(px, top + 16., pw, pw * 0.62);
        if self.preview.as_ref().is_none_or(|b| b.width != pr.w as usize || b.height != pr.h as usize) {
            let mut b = Canvas::new(pr.w as usize, pr.h as usize);
            desktop_render::draw_wallpaper(&mut b, desktop_render::wallpaper(&self.account.wallpaper));
            b.mask_rounded(Rect::new(0., 0., pr.w, pr.h), 14., 1.);
            self.preview = Some(b);
        }
        p.c.draw_canvas(self.preview.as_ref().unwrap(), pr.x as i32, pr.y as i32);
        p.c.stroke_rounded(pr, 14., 1., WHITE.with_alpha(0.18));
        let dark = match self.account.mode.as_str() {
            "light" => false,
            "auto" => !(7..19).contains(&crate::clock::local_time().hour),
            _ => true,
        };
        let bar = Rect::new(pr.x + 8., pr.y + 7., pr.w - 16., 12.);
        p.c.fill_rounded(bar, 6., if dark { Color::hex(0x141633).with_alpha(0.7) } else { WHITE.with_alpha(0.7) });
        draw_cairn_mark(p.c, Rect::new(bar.x + 5., bar.y + 1., 10., 10.), 1.);
        let win = Rect::new(pr.x + pr.w * 0.24, pr.y + pr.h * 0.24, pr.w * 0.52, pr.h * 0.46);
        p.c.drop_shadow(win, 9., Shadow { offset_x: 0., offset_y: 8., blur: 18., spread: 0., color: Color::hex(0x05061a).with_alpha(0.4) });
        let (wbg, line) = if dark { (Color::hex(0x2a2d63), WHITE.with_alpha(0.55)) } else { (Color::hex(0xf6f5ff), Color::hex(0x2a2d63).with_alpha(0.45)) };
        p.c.fill_rounded(win, 9., wbg.with_alpha(0.94));
        for (i, wd) in [0.4f32, 0.75, 0.55].iter().enumerate() {
            p.c.fill_rounded(Rect::new(win.x + 12., win.y + 20. + i as f32 * 11., win.w * wd, 4.), 2., if i == 0 { line.with_alpha(0.9) } else { line.with_alpha(0.5) });
        }
        p.c.fill_rounded(Rect::new(win.x + win.w - 52., win.y + win.h - 22., 40., 12.), 6., p.accent);
        // El dock según el estilo elegido: flotante, barra completa o lateral.
        let shade = if dark { Color::hex(0x141633).with_alpha(0.65) } else { WHITE.with_alpha(0.65) };
        let vertical = self.account.dock == "lateral";
        let dock = match self.account.dock.as_str() {
            "barra" => Rect::new(pr.x + 1., pr.y + pr.h - 18., pr.w - 2., 17.),
            "lateral" => Rect::new(pr.x + 6., pr.y + pr.h / 2. - 50., 16., 100.),
            _ => Rect::new(pr.x + pr.w / 2. - 50., pr.y + pr.h - 24., 100., 16.),
        };
        p.c.fill_rounded(dock, if self.account.dock == "barra" { 4. } else { 8. }, shade);
        for (i, a) in Accent::ALL.into_iter().enumerate() {
            let at = 9. + i as f32 * 14.5;
            let r = if vertical { Rect::new(dock.x + 3.5, dock.y + at, 9., 9.) } else { Rect::new(dock.x + if self.account.dock == "barra" { dock.w / 2. - 47. } else { 0. } + at, dock.y + 4., 9., 9.) };
            p.c.fill_rounded(r, 3., Color::from(a.rgb()));
        }
        let caption = [mode_label(&self.account.mode), accent_label(self.accent()), if self.account.reduced_motion { tr("Movimiento reducido") } else { "" }].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        p.text(px, pr.y + pr.h + 24., &caption, 12.5, 400., MUTED);
    }
    fn paint_disk(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let w = p.t.measure(tr("Volver a buscar"), style(14., 600., TEXT)) + 53.;
        let r = Rect::new(mx + mw - w, top - 102., w, 38.);
        let id = self.push(r, Action::Refresh, true, false);
        p.secondary(r, tr("Volver a buscar"), Some("RefreshCw"), true, self.hot(id));
        if self.disks.is_empty() {
            let e = Rect::new(mx, top, mw, 120.);
            p.panel(e, 16.);
            icon::draw(p.c, "HardDrive", Rect::new(e.x + mw / 2. - 16., e.y + 22., 32., 32.), 1.8, MUTED);
            p.text_c(e.x + mw / 2., e.y + 88., tr("No se encontraron discos. Conecta uno y pulsa Volver a buscar."), 14., 500., TEXT);
        }
        for row in 0..2 {
            let i = self.disk_page * 2 + row;
            let Some(d) = self.disks.get(i).cloned() else { break };
            let r = Rect::new(mx, top + row as f32 * 76., mw, 66.);
            let id = self.push(r, Action::Disk(i), d.blocked.is_none(), false);
            let sel = self.selected == Some(i);
            p.c.fill_rounded(r, 14., if sel { p.accent.with_alpha(0.22) } else if self.hot(id) { WHITE.with_alpha(0.09) } else { WHITE.with_alpha(0.055) });
            p.c.stroke_rounded(r, 14., if sel { 2. } else { 1. }, if sel { p.accent.lerp(WHITE, 0.35) } else { WHITE.with_alpha(0.12) });
            let ic = Rect::new(r.x + 14., r.y + 13., 40., 40.);
            p.c.fill_rounded(ic, 11., WHITE.with_alpha(0.08));
            icon::draw(p.c, "HardDrive", Rect::new(ic.x + 10., ic.y + 10., 20., 20.), 2., if d.blocked.is_some() { MUTED } else { TEXT });
            let fitted = ellipsis(p.t, &d.name, r.w - 260., 15., 600.);
            p.text(r.x + 68., r.y + 29., &fitted, 15., 600., if d.blocked.is_some() { MUTED } else { TEXT });
            p.text(r.x + 68., r.y + 49., &if d.blocked.is_some() { format!("{:.1} GiB · {}", d.bytes as f64 / GIB as f64, tr("Es el medio que estás usando")) } else { format!("{:.1} GiB", d.bytes as f64 / GIB as f64) }, 12.5, 400., MUTED);
            if sel {
                p.c.fill_circle(r.x + r.w - 30., r.y + 33., 12., p.accent);
                icon::draw(p.c, "Check", Rect::new(r.x + r.w - 37., r.y + 26., 14., 14.), 3., WHITE);
            } else if d.blocked.is_some() {
                p.badge(r.x + r.w - 16., r.y + 33., tr("En uso"), "Lock");
            } else {
                p.c.fill_circle(r.x + r.w - 30., r.y + 33., 12., WHITE.with_alpha(0.25));
                p.c.fill_circle(r.x + r.w - 30., r.y + 33., 10.5, Color::hex(0x24275c));
            }
        }
        let mut yy = top + 2. * 76.;
        if self.disks.len() > 2 {
            let a = Rect::new(mx, yy, 110., 34.);
            let id = self.push(a, Action::DiskPage(-1), self.disk_page > 0, false);
            p.secondary(a, tr("Anterior"), Some("ChevronLeft"), self.disk_page > 0, self.hot(id));
            let more = (self.disk_page + 1) * 2 < self.disks.len();
            let b = Rect::new(mx + 120., yy, 130., 34.);
            let id = self.push(b, Action::DiskPage(1), more, false);
            p.secondary(b, tr("Más discos"), Some("ChevronRight"), more, self.hot(id));
            yy += 48.;
        } else {
            yy += 4.;
        }
        p.text(mx, yy + 14., tr("Particiones"), 13., 600., TEXT);
        let seg = Rect::new(mx, yy + 26., 260., 44.);
        p.segmented(seg, &[tr("Sencillo"), tr("Avanzado")], self.advanced as usize);
        let half = (seg.w - 8.) / 2.;
        self.push(Rect::new(seg.x + 4., seg.y + 4., half, seg.h - 8.), Action::Advanced(false), true, false);
        self.push(Rect::new(seg.x + 4. + half, seg.y + 4., half, seg.h - 8.), Action::Advanced(true), true, false);
        let ny = yy + 92.;
        if self.advanced {
            let e = Rect::new(mx, ny, 170., 40.);
            let id = self.push(e, Action::Esp, true, false);
            p.secondary(e, &format!("EFI: {} MiB", self.esp), Some("RotateCw"), true, self.hot(id));
            let m = Rect::new(mx + 186., ny, 40., 40.);
            let id = self.push(m, Action::Root(-1), true, false);
            p.secondary(m, "", Some("Minus"), true, self.hot(id));
            let label = if self.root == 0 { tr("Sistema: todo el resto").to_string() } else { trf("Sistema: {} GiB", &[&self.root]) };
            let lw = p.t.measure(&label, style(13.5, 600., TEXT));
            p.text(mx + 240., ny + 26., &label, 13.5, 600., TEXT);
            let pl = Rect::new(mx + 254. + lw, ny, 40., 40.);
            let id = self.push(pl, Action::Root(1), true, false);
            p.secondary(pl, "", Some("Plus"), true, self.hot(id));
            p.wrap(mx, ny + 66., mw, tr("GPT nuevo · EFI FAT32 · / ext4 · sin swap. Un sistema de 0 GiB usa todo el espacio restante. No se conservan las particiones anteriores."), 12.5, MUTED, 19., false);
        } else {
            p.wrap(mx, ny + 8., mw, tr("Se usa el disco completo: 512 MiB para el arranque EFI y el resto para CairnOS (ext4). Se borrarán todas sus particiones. Mínimo 8 GiB."), 12.5, MUTED, 19., false);
        }
    }
    fn paint_account(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let fw = mw - 250.;
        let labels = [(tr("Nombre"), "User", tr("Cómo quieres que te llamemos")), (tr("Nombre de usuario"), "KeyRound", tr("usuario")), (tr("Contraseña"), "Lock", tr("Mínimo 12 caracteres")), (tr("Repetir contraseña"), "Lock", tr("Escríbela de nuevo"))];
        for (i, (label, ic, hint)) in labels.into_iter().enumerate() {
            let fy = top + i as f32 * 80. + if i >= 2 { 22. } else { 0. };
            p.text(mx, fy, label, 12.5, 600., MUTED);
            let r = Rect::new(mx, fy + 12., fw, 46.);
            let id = self.push(r, Action::Field(i), true, true);
            let value = if i >= 2 { "•".repeat(self.fields[i].chars().count()) } else { self.fields[i].clone() };
            p.input(r, ic, &value, hint, self.focus == Some(id), self.hot(id));
            if i == 1 {
                p.text(mx, fy + 75., tr("Con él iniciarás sesión. Minúsculas, números, - o _."), 12., 400., MUTED);
            }
        }
        let missing = self.account_missing();
        let msg = if missing.is_empty() { tr("Todo listo. Root quedará bloqueado; tu cuenta es la única para entrar.").to_string() } else { trf("Para continuar falta: {}.", &[&missing.join(", ")]) };
        p.wrap(mx, top + 362., fw, &msg, 12.5, if missing.is_empty() { Color::hex(0x9fe3bf) } else { MUTED }, 19., false);
        // Tarjeta de perfil.
        let card = Rect::new(mx + fw + 26., top - 10., 224., 250.);
        p.panel(card, 18.);
        let (cx, cy) = (card.x + card.w / 2., card.y + 68.);
        let a = p.accent;
        p.c.drop_shadow(Rect::new(cx - 42., cy - 42., 84., 84.), 42., Shadow { offset_x: 0., offset_y: 10., blur: 24., spread: 0., color: a.with_alpha(0.45) });
        p.c.fill_rounded_with(Rect::new(cx - 42., cy - 42., 84., 84.), 42., |t| a.lerp(WHITE, 0.35 * (1. - t)).lerp(Color::hex(0x7c4ddb), 0.3 * t));
        let name = self.fields[0].trim();
        let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or("?".into());
        p.text_c(cx, cy + 12., &initial, 32., 700., WHITE);
        let fitted = ellipsis(p.t, if name.is_empty() { tr("Tu nombre") } else { name }, card.w - 30., 18., 700.);
        p.text_c(cx, cy + 82., &fitted, 18., 700., TEXT);
        let user = if self.fields[1].is_empty() { tr("usuario") } else { &self.fields[1] };
        let fitted = ellipsis(p.t, &format!("@{user}"), card.w - 30., 13., 400.);
        p.text_c(cx, cy + 104., &fitted, 13., 400., MUTED);
        p.badge_c(cx, cy + 138., tr("Cuenta personal"), "ShieldCheck");
    }
    fn paint_network(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32, foot: f32) {
        use cairn_wifi::{Link, Security};
        let nets = network();
        let any = nets.iter().any(|n| n.up);
        let r = Rect::new(mx, top, mw, 70.);
        p.panel(r, 14.);
        p.icon_tile(Rect::new(r.x + 16., r.y + 14., 42., 42.), if any { "Globe" } else { "WifiOff" }, any);
        p.text(r.x + 72., r.y + 31., if any { tr("Conectado a internet") } else { tr("Sin conexión a internet") }, 15., 600., TEXT);
        let wired: Vec<&Net> = nets.iter().filter(|n| !n.wireless).collect();
        let detail = match (any, wired.iter().find(|n| n.up)) {
            (_, Some(n)) => trf("Por cable ({}). Tus apps se descargarán al instalar.", &[&n.name]),
            (true, None) => tr("Tus apps se descargarán al instalar.").to_string(),
            (false, None) if wired.is_empty() => tr("Elige una red Wi-Fi para descargar tu navegador y tus apps.").to_string(),
            (false, None) => tr("Conecta el cable o elige una red Wi-Fi.").to_string(),
        };
        let detail = ellipsis(p.t, &detail, r.w - 90., 12.5, 400.);
        p.text(r.x + 72., r.y + 51., &detail, 12.5, 400., MUTED);
        let mut yy = top + 88.;
        let w = &self.wifi;
        if !w.known || !w.report.adapter {
            let msg = if w.known { tr("Este equipo no tiene adaptador Wi-Fi. Las conexiones por cable se configuran solas.") } else { tr("Buscando el adaptador Wi-Fi…") };
            p.wrap(mx, yy + 18., mw, msg, 12.5, MUTED, 19., false);
            return;
        }
        // Cabecera con el interruptor del Wi-Fi.
        let head = Rect::new(mx, yy, mw, 44.);
        let id = self.push(head, Action::WifiToggle, !self.wifi.report.blocked, false);
        p.text(mx, yy + 18., "Wi-Fi", 14., 600., TEXT);
        let summary = ellipsis(p.t, self.wifi.summary(), mw - 90., 12., 400.);
        p.text(mx, yy + 37., &summary, 12., 400., MUTED);
        let on = self.wifi.report.enabled;
        let sw = Rect::new(mx + mw - 50., yy + 8., 48., 28.);
        p.c.fill_rounded(sw, 14., if on { p.accent } else { WHITE.with_alpha(if self.hot(id) { 0.24 } else { 0.16 }) });
        p.c.fill_circle(if on { sw.x + sw.w - 14. } else { sw.x + 14. }, sw.y + 14., 11., WHITE);
        yy += 56.;
        if !on {
            return;
        }
        let networks = self.wifi.report.networks.clone();
        let room = foot - 14. - yy;
        let chosen = self.wifi.chosen.clone();
        let mut used = 0.;
        for n in &networks {
            let open = chosen.as_ref() == Some(&n.ssid);
            let h = if open { 52. + 58. } else { 52. };
            if used + h > room {
                break;
            }
            let row = Rect::new(mx, yy, mw, h);
            p.c.fill_rounded(row, 13., if n.active { p.accent.with_alpha(0.18) } else { WHITE.with_alpha(0.055) });
            p.c.stroke_rounded(row, 13., 1., if n.active || open { p.accent.lerp(WHITE, 0.35) } else { WHITE.with_alpha(0.11) });
            let head = Rect::new(mx, yy, mw, 52.);
            let id = self.push(head, Action::WifiChoose(n.ssid.clone()), n.security != Security::Unsupported, false);
            if self.hot(id) && !n.active {
                p.c.fill_rounded(head, 13., WHITE.with_alpha(0.04));
            }
            icon::draw(p.c, crate::wifi::signal_icon(n.signal), Rect::new(mx + 16., yy + 16., 20., 20.), 2., TEXT);
            let name = ellipsis(p.t, &cairn_wifi::name(&n.ssid), mw - 180., 14., 600.);
            p.text(mx + 50., yy + 23., &name, 14., 600., TEXT);
            let (text, bad) = self.wifi.detail(n);
            p.text(mx + 50., yy + 41., text, 12., 400., if bad { CORAL } else { MUTED });
            if n.security == Security::Password {
                icon::draw(p.c, "Lock", Rect::new(mx + mw - 64., yy + 18., 15., 15.), 2., MUTED);
            }
            if n.active {
                p.c.fill_circle(mx + mw - 26., yy + 26., 10., p.accent);
                icon::draw(p.c, "Check", Rect::new(mx + mw - 32., yy + 20., 12., 12.), 3., WHITE);
            } else if self.wifi.report.link == Link::Connecting && self.wifi.report.ssid == n.ssid {
                p.text_r(mx + mw - 14., yy + 31., "…", 16., 700., MUTED);
            }
            if open {
                // Contraseña de la red elegida.
                let field = Rect::new(mx + 14., yy + 56., mw - 14. - 14. - 52. - 140. - 16., 42.);
                let fid = self.push(field, Action::Field(5), true, true);
                let shown = if self.wifi.reveal { self.fields[5].clone() } else { "•".repeat(self.fields[5].chars().count()) };
                p.input(field, "KeyRound", &shown, tr("Contraseña de la red"), self.focus == Some(fid), self.hot(fid));
                let eye = Rect::new(field.x + field.w + 8., field.y, 44., 42.);
                let eid = self.push(eye, Action::WifiReveal, true, false);
                p.secondary(eye, "", Some(if self.wifi.reveal { "EyeOff" } else { "Eye" }), true, self.hot(eid));
                let join = Rect::new(mx + mw - 14. - 140., field.y, 140., 42.);
                let ok = self.fields[5].len() >= 8;
                let jid = self.push(join, Action::WifiJoin, ok, false);
                p.primary(join, tr("Conectar"), None, ok, self.hot(jid));
            }
            yy += h + 8.;
            used += h + 8.;
        }
        if let Some(e) = &self.wifi.error {
            let e = ellipsis(p.t, e, mw, 12.5, 500.);
            p.text(mx, (yy + 16.).min(foot - 10.), &e, 12.5, 500., CORAL);
        }
    }
    fn paint_apps(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32, foot: f32) {
        // Navegador: obligatorio, CairnOS no trae ninguno.
        p.text(mx, top + 4., tr("Navegador"), 13., 600., TEXT);
        let (note, color) = if self.browser.is_some() { (tr("Será tu navegador predeterminado"), MUTED) } else { (tr("Obligatorio: elige uno para continuar"), CORAL) };
        p.text_r(mx + mw, top + 4., note, 12.5, 500., color);
        let n = self.browsers.len().max(1) as f32;
        let tw = (mw - (n - 1.) * 10.) / n;
        for i in 0..self.browsers.len() {
            let b = self.browsers[i].clone();
            let r = Rect::new(mx + i as f32 * (tw + 10.), top + 16., tw, 86.);
            let id = self.push(r, Action::Browser(i), true, false);
            let sel = self.browser == Some(i);
            p.c.fill_rounded(r, 14., if sel { p.accent.with_alpha(0.22) } else if self.hot(id) { WHITE.with_alpha(0.09) } else { WHITE.with_alpha(0.055) });
            p.c.stroke_rounded(r, 14., if sel { 2. } else { 1. }, if sel { p.accent.lerp(WHITE, 0.35) } else { WHITE.with_alpha(0.12) });
            app_tile(p.c, Rect::new(r.x + tw / 2. - TILE / 2., r.y + 13., TILE, TILE), b.hue, b.glyph, self.icons.get(b.flathub));
            let name = ellipsis(p.t, b.title, tw - 14., 12.5, 600.);
            p.text_c(r.x + tw / 2., r.y + 70., &name, 12.5, 600., TEXT);
            if sel {
                p.c.fill_circle(r.x + r.w - 15., r.y + 15., 9., p.accent);
                icon::draw(p.c, "Check", Rect::new(r.x + r.w - 20., r.y + 10., 10., 10.), 3., WHITE);
            }
        }
        // Más aplicaciones del catálogo de la Tienda.
        let y = top + 126.;
        p.text(mx, y + 4., tr("Más aplicaciones"), 13., 600., TEXT);
        let visible = self.visible_apps();
        let added = self.picked.iter().filter(|x| **x).count();
        let search = Rect::new(mx, y + 16., 280., 42.);
        let id = self.push(search, Action::Field(4), true, true);
        let value = self.fields[4].clone();
        p.input(search, "Search", &value, tr("Buscar en la tienda"), self.focus == Some(id), self.hot(id));
        let cats: Vec<usize> = (0..CATEGORIES.len()).filter(|&i| i == 0 || self.catalog.iter().any(|c| c.category == CATEGORIES[i].0)).collect();
        // En pantallas estrechas los chips se encogen para que quepan todos.
        let (size, pad) = [(12.5, 26.), (11.5, 16.), (10.5, 10.)]
            .into_iter()
            .find(|(size, pad)| cats.iter().map(|&i| p.t.measure(tr(CATEGORIES[i].1), style(*size, 600., TEXT)) + pad + 6.).sum::<f32>() <= mw + 6.)
            .unwrap_or((10.5, 10.));
        let mut cx = mx;
        for ci in cats {
            let label = tr(CATEGORIES[ci].1);
            let w = p.t.measure(label, style(size, 600., TEXT)) + pad;
            if cx + w > mx + mw {
                break;
            }
            let r = Rect::new(cx, y + 68., w, 30.);
            let id = self.push(r, Action::Category(ci), true, false);
            let sel = self.category == ci;
            p.c.fill_rounded(r, 15., if sel { p.accent.with_alpha(0.4) } else if self.hot(id) { WHITE.with_alpha(0.1) } else { WHITE.with_alpha(0.05) });
            p.c.stroke_rounded(r, 15., 1., if sel { p.accent.lerp(WHITE, 0.35) } else { WHITE.with_alpha(0.13) });
            p.text_c(r.x + w / 2., r.y + 20., label, size, 600., if sel { WHITE } else { TEXT });
            cx += w + 6.;
        }
        let list = y + 110.;
        let rows = (((foot - 14. - list) + 8.) / 64.).floor().max(1.) as usize;
        let per = rows * 2;
        self.app_pages = visible.len().div_ceil(per).max(1);
        self.app_page = self.app_page.min(self.app_pages - 1);
        // Páginas y recuento, a la derecha del buscador.
        let next = Rect::new(mx + mw - 38., y + 20., 38., 34.);
        let prev = Rect::new(next.x - 44., next.y, 38., 34.);
        let id = self.push(prev, Action::AppPage(-1), self.app_page > 0, false);
        p.secondary(prev, "", Some("ChevronLeft"), self.app_page > 0, self.hot(id));
        let more = self.app_page + 1 < self.app_pages;
        let id = self.push(next, Action::AppPage(1), more, false);
        p.secondary(next, "", Some("ChevronRight"), more, self.hot(id));
        let count = trf("{} añadidas · página {} de {}", &[&added, &(self.app_page + 1), &self.app_pages]);
        p.text_r(prev.x - 12., y + 42., &count, 12.5, 500., MUTED);
        if visible.is_empty() {
            p.text(mx, list + 24., tr("No hay aplicaciones que coincidan. Prueba con otra búsqueda o categoría."), 13., 400., MUTED);
        }
        let cw = (mw - 12.) / 2.;
        for (k, &i) in visible.iter().skip(self.app_page * per).take(per).enumerate() {
            let c = self.catalog[i].clone();
            let on = self.picked[i];
            let r = Rect::new(mx + (k % 2) as f32 * (cw + 12.), list + (k / 2) as f32 * 64., cw, 56.);
            let id = self.push(r, Action::App(i), true, false);
            p.c.fill_rounded(r, 13., if on { p.accent.with_alpha(0.18) } else if self.hot(id) { WHITE.with_alpha(0.09) } else { WHITE.with_alpha(0.055) });
            p.c.stroke_rounded(r, 13., if on { 1.5 } else { 1. }, if on { p.accent.lerp(WHITE, 0.35) } else { WHITE.with_alpha(0.11) });
            app_tile(p.c, Rect::new(r.x + 10., r.y + 10., TILE, TILE), c.hue, c.glyph, self.icons.get(c.flathub));
            let pill_w = [tr("Añadir"), tr("Añadida")].iter().map(|l| p.t.measure(l, style(12.5, 600., TEXT)) + 45.).fold(96., f32::max);
            let title = ellipsis(p.t, c.title, cw - 76. - pill_w, 13.5, 600.);
            p.text(r.x + 58., r.y + 24., &title, 13.5, 600., TEXT);
            let summary = ellipsis(p.t, tr(c.summary), cw - 76. - pill_w, 12., 400.);
            p.text(r.x + 58., r.y + 42., &summary, 12., 400., MUTED);
            let pill = Rect::new(r.x + r.w - pill_w - 10., r.y + 14., pill_w, 28.);
            p.c.fill_rounded(pill, 14., if on { p.accent } else { WHITE.with_alpha(0.08) });
            p.label(pill, if on { tr("Añadida") } else { tr("Añadir") }, Some(if on { "Check" } else { "Plus" }), 12.5, if on { WHITE } else { TEXT }, false);
        }
    }
    fn paint_review(&mut self, p: &mut Painter, mx: f32, mw: f32, y: f32, foot: f32) {
        let cx = mx + mw / 2.;
        let top = y + 52.;
        p.c.fill_circle(cx, top + 40., 46., p.accent.with_alpha(0.25));
        p.c.fill_circle(cx, top + 40., 36., p.accent);
        icon::draw(p.c, "HardDrive", Rect::new(cx - 16., top + 24., 32., 32.), 2.2, WHITE);
        p.text_c(cx, top + 124., tr("Todo listo para instalar"), 34., 700., TEXT);
        p.text_c(cx, top + 152., tr("Revisa el resumen antes de borrar el disco."), 15., 400., MUTED);
        let disk = self.plan.as_ref().map(|pl| format!("{} · {:.1} GiB", pl.path, pl.disk_bytes as f64 / GIB as f64)).unwrap_or("—".into());
        let efi = self.plan.as_ref().map(|pl| format!("{} MiB · FAT32", pl.esp_mib)).unwrap_or("—".into());
        let root = self.plan.as_ref().map(|pl| format!("{:.1} GiB · ext4", pl.root_sectors as f64 * 512. / GIB as f64)).unwrap_or("—".into());
        let cells = [
            (tr("Idioma"), language_label(&self.account.language).to_string()), (tr("Región"), crate::formats::name(&self.account.region)),
            (tr("Teclado"), keyboard_label(&self.account.keyboard).to_string()), (tr("Usuario"), self.fields[1].clone()),
            (tr("Apariencia"), format!("{} · {}", mode_label(&self.account.mode), accent_label(self.accent()))), (tr("Fondo"), tr(crate::preferences::label(&crate::preferences::WALLPAPERS, &self.account.wallpaper)).to_string()),
            (tr("Disco"), disk), (tr("Arranque"), efi),
            (tr("Sistema"), root), (tr("Hora"), if self.account.clock_24h { tr("24 horas") } else { tr("12 horas") }.to_string()),
            (tr("Navegador"), self.browser.and_then(|i| self.browsers.get(i)).map_or(tr("Sin elegir").into(), |b| b.title.to_string())),
            (tr("Más apps"), match self.picked.iter().filter(|x| **x).count() { 0 => tr("Ninguna").to_string(), n => trf("{} al instalar", &[&n]) }),
        ];
        let tw = mw.min(680.);
        let t = Rect::new(cx - tw / 2., top + 176., tw, cells.len().div_ceil(2) as f32 * 38. + 12.);
        p.panel(t, 16.);
        let colw = (tw - 48.) / 2.;
        for (i, (k, v)) in cells.iter().enumerate() {
            let (col, row) = (i % 2, i / 2);
            let lx = t.x + 16. + col as f32 * (colw + 16.);
            let ly = t.y + 6. + row as f32 * 38.;
            if row > 0 {
                p.c.fill_rounded(Rect::new(lx, ly, colw, 1.), 0., WHITE.with_alpha(0.07));
            }
            p.text(lx, ly + 25., k, 12.5, 400., MUTED);
            let fitted = ellipsis(p.t, v, colw - 90., 12.5, 600.);
            p.text_r(lx + colw, ly + 25., &fitted, 12.5, 600., TEXT);
        }
        let warn = Rect::new(t.x, t.y + t.h + 14., tw, 52.);
        let id = self.push(warn, Action::Confirm, true, false);
        p.c.fill_rounded(warn, 13., if self.accepted { CORAL.with_alpha(0.16) } else if self.hot(id) { CORAL.with_alpha(0.11) } else { CORAL.with_alpha(0.07) });
        p.c.stroke_rounded(warn, 13., 1., CORAL.with_alpha(if self.accepted { 0.6 } else { 0.3 }));
        let bx = Rect::new(warn.x + 16., warn.y + 15., 22., 22.);
        if self.accepted {
            p.c.fill_rounded(bx, 6., CORAL);
            icon::draw(p.c, "Check", Rect::new(bx.x + 4., bx.y + 4., 14., 14.), 3., Color::hex(0x2a1410));
        } else {
            p.c.stroke_rounded(bx, 6., 1.5, CORAL.with_alpha(0.8));
        }
        p.text(warn.x + 52., warn.y + 23., tr("Entiendo que se borrarán todos los datos del disco elegido"), 13.5, 600., TEXT);
        p.text(warn.x + 52., warn.y + 41., tr("Esta acción no se puede deshacer."), 12., 400., CORAL);
        let b = Rect::new(cx - 105., (warn.y + warn.h + foot) / 2. - 25., 210., 50.);
        let id = self.push(b, Action::Install, self.accepted, false);
        p.primary(b, tr("Instalar CairnOS"), Some("ArrowRight"), self.accepted, self.hot(id));
    }
    fn paint_installing(&mut self, p: &mut Painter, mx: f32, mw: f32, y: f32, foot: f32) {
        let cx = mx + mw / 2.;
        let mid = (y + foot) / 2.;
        p.c.fill_circle(cx, mid - 120., 46., p.accent.with_alpha(0.22));
        p.c.fill_circle(cx, mid - 120., 36., p.accent);
        icon::draw(p.c, "Download", Rect::new(cx - 16., mid - 136., 32., 32.), 2.2, WHITE);
        p.text_c(cx, mid - 30., tr("Instalando CairnOS"), 34., 700., TEXT);
        let fitted = ellipsis(p.t, tr(&self.message), mw - 40., 15., 400.);
        p.text_c(cx, mid + 2., &fitted, 15., 400., MUTED);
        let bw = mw.min(560.);
        let bar = Rect::new(cx - bw / 2., mid + 34., bw, 10.);
        p.c.fill_rounded(bar, 5., WHITE.with_alpha(0.1));
        let fill = Rect::new(bar.x, bar.y, (bw * self.progress as f32 / 100.).max(10.), 10.);
        let a = p.accent;
        p.c.fill_rounded_with(fill, 5., |_| a);
        p.c.radial_glow(fill.x + fill.w, bar.y + 5., 26., a.lerp(WHITE, 0.4).with_alpha(0.5), &[(0.0, 1.0), (1.0, 0.0)]);
        p.text_c(cx, mid + 82., &format!("{} %", self.progress), 22., 700., TEXT);
        p.text_c(cx, mid + 112., tr("Mantén el equipo encendido hasta que termine."), 13., 400., MUTED);
    }
    fn paint_done(&mut self, p: &mut Painter, mx: f32, mw: f32, y: f32, foot: f32) {
        let cx = mx + mw / 2.;
        let mid = (y + foot) / 2.;
        p.c.fill_circle(cx, mid - 110., 50., p.accent.with_alpha(0.25));
        p.c.fill_circle(cx, mid - 110., 40., p.accent);
        icon::draw(p.c, "Check", Rect::new(cx - 18., mid - 128., 36., 36.), 3., WHITE);
        p.text_c(cx, mid - 20., tr("Todo está listo"), 40., 700., TEXT);
        p.wrap(cx, mid + 18., 480., tr("CairnOS quedó instalado con tu cuenta y tus preferencias. El equipo arrancará de nuevo: retira el medio de instalación para que arranque desde el disco elegido."), 15., MUTED, 22., true);
        let b = Rect::new(cx - 90., mid + 100., 180., 50.);
        let id = self.push(b, Action::Finish, true, false);
        p.primary(b, tr("Reiniciar el equipo"), Some("ArrowRight"), true, self.hot(id));
    }
}

/// Lado de los mosaicos de apps del paso de aplicaciones.
const TILE: f32 = 36.;

/// Mosaico de una app del catálogo: su icono de Flathub si ya llegó; si no,
/// su color y su glifo.
fn app_tile(c: &mut Canvas, r: Rect, hue: u32, glyph: &str, real: Option<&Canvas>) {
    if let Some(image) = real {
        return c.draw_canvas(image, r.x.round() as i32, r.y.round() as i32);
    }
    let hue = Color::hex(hue);
    let light = hue.mix(WHITE, 0.66);
    c.fill_rounded_with(r, r.w * 0.26, |t| light.mix(hue, 1. - t));
    let g = r.w * 0.5;
    let inner = Rect::new(r.x + (r.w - g) / 2., r.y + (r.h - g) / 2., g, g);
    if !icon::draw(c, glyph, inner, 2., WHITE) {
        icon::draw(c, "Package", inner, 2., WHITE);
    }
}

/// Interpolación de `self` hacia `other` en proporción `k`.
trait Lerp {
    fn lerp(self, other: Color, k: f32) -> Color;
}
impl Lerp for Color {
    fn lerp(self, other: Color, k: f32) -> Color {
        other.mix(self, k)
    }
}
const SIDE: f32 = 256.;
const WHITE: Color = Color::new(1., 1., 1., 1.);
const TEXT: Color = Color::new(0.95, 0.94, 1., 1.);
const MUTED: Color = Color::new(0.66, 0.67, 0.85, 1.);
const LAVENDER: Color = Color::new(0.78, 0.79, 1., 1.);
const CORAL: Color = Color::new(0.96, 0.66, 0.55, 1.);
const HEADERS: [(&str, &str, &str); 8] = [
    ("", "", ""),
    ("Idioma y región", "Elige cómo te habla Cairn", "Estos ajustes definen el idioma del sistema, el teclado y cómo se muestran las fechas y horas."),
    ("Apariencia", "Dale tu estilo al escritorio", "Cada cambio se aplica al instante en la vista previa."),
    ("Disco de destino", "Elige dónde instalar", "Se borrará el disco que elijas. El medio que estás usando aparece bloqueado."),
    ("Tu cuenta", "Crea tu usuario", "Estos datos identifican tu cuenta cada vez que inicias sesión en Cairn."),
    ("Red", "Conéctate a internet", "Hace falta para descargar tu navegador y tus apps durante la instalación. La red Wi-Fi quedará guardada."),
    ("Aplicaciones", "Elige qué instalar", "Tu navegador y las apps que quieras. Se descargan de Flathub durante la instalación."),
    ("", "", ""),
];

/// Rectángulo de la ventana del asistente centrada en la salida.
pub fn card_rect(w: f32, h: f32) -> Rect {
    let cw = (w * 0.9).max(w - 140.).min(1240.).min(w - 24.);
    let ch = (h * 0.9).max(h - 140.).min(800.).min(h - 24.);
    Rect::new(((w - cw) / 2.).round(), ((h - ch) / 2.).round(), cw, ch)
}
fn next_rect(card: Rect) -> Rect {
    Rect::new(card.x + card.w - 36. - 150., card.y + card.h - 58., 150., 44.)
}

struct Net {
    name: String,
    up: bool,
    wireless: bool,
}
fn network() -> Vec<Net> {
    let mut v: Vec<Net> = std::fs::read_dir("/sys/class/net")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "lo" {
                return None;
            }
            let up = std::fs::read_to_string(e.path().join("operstate")).is_ok_and(|s| s.trim() == "up");
            Some(Net { wireless: e.path().join("phy80211").exists(), name, up })
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}
/// Teclado habitual de quien habla `language`.
fn keyboard_for(language: &str) -> &str {
    match language {
        "es" => "latam",
        "en" => "us",
        "pt" => "br",
        id => id,
    }
}
fn keyboard_label(k: &str) -> &'static str {
    match k {
        "es" => tr("Español (España)"),
        "us" => tr("Inglés de EE. UU."),
        "us-intl" => tr("Inglés internacional"),
        "br" => tr("Portugués de Brasil"),
        "fr" => tr("Francés"),
        "de" => tr("Alemán"),
        "it" => tr("Italiano"),
        _ => tr("Latinoamericano"),
    }
}
fn language_label(id: &str) -> &'static str {
    crate::i18n::LANGUAGES.iter().find(|l| l.id == id).map_or("Español", |l| l.name)
}
fn mode_label(id: &str) -> &'static str {
    match id {
        "light" => tr("Claro"),
        "auto" => tr("Automático"),
        _ => tr("Oscuro"),
    }
}
fn accent_label(a: Accent) -> &'static str {
    match a {
        Accent::Indigo => tr("Índigo"),
        Accent::Violeta => tr("Violeta"),
        Accent::Azul => "Azul",
        Accent::Turquesa => tr("Turquesa"),
        Accent::Rosa => "Rosa",
        Accent::Cobre => tr("Cobre"),
    }
}
fn style(size: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px: size, weight, display: weight >= 700., color }
}
fn ellipsis(t: &mut dyn TextPainter, s: &str, max: f32, size: f32, weight: f32) -> String {
    let st = style(size, weight, WHITE);
    if t.measure(s, st) <= max {
        return s.to_string();
    }
    let mut out: String = s.into();
    while !out.is_empty() && t.measure(&format!("{out}…"), st) > max {
        out.pop();
    }
    format!("{out}…")
}

struct Painter<'a> {
    c: &'a mut Canvas,
    t: &'a mut dyn TextPainter,
    accent: Color,
}
impl Painter<'_> {
    fn text(&mut self, x: f32, y: f32, s: &str, size: f32, weight: f32, color: Color) -> f32 {
        x + self.t.draw(self.c, x, y, s, style(size, weight, color))
    }
    fn text_c(&mut self, cx: f32, y: f32, s: &str, size: f32, weight: f32, color: Color) {
        let w = self.t.measure(s, style(size, weight, color));
        self.text(cx - w / 2., y, s, size, weight, color);
    }
    fn text_r(&mut self, rx: f32, y: f32, s: &str, size: f32, weight: f32, color: Color) {
        let w = self.t.measure(s, style(size, weight, color));
        self.text(rx - w, y, s, size, weight, color);
    }
    fn spaced(&mut self, mut x: f32, y: f32, s: &str, size: f32, weight: f32, color: Color, gap: f32) -> f32 {
        for ch in s.chars() {
            x = self.text(x, y, &ch.to_string(), size, weight, color) + gap + if ch == ' ' { size * 0.3 } else { 0. };
        }
        x - gap
    }
    fn wrap(&mut self, x: f32, mut y: f32, width: f32, s: &str, size: f32, color: Color, lh: f32, center: bool) -> f32 {
        let st = style(size, 400., color);
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in s.split_whitespace() {
            let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if self.t.measure(&next, st) > width && !line.is_empty() {
                lines.push(std::mem::replace(&mut line, word.into()));
            } else {
                line = next
            }
        }
        lines.push(line);
        for l in lines {
            if center {
                self.text_c(x, y, &l, size, 400., color);
            } else {
                self.text(x, y, &l, size, 400., color);
            }
            y += lh;
        }
        y
    }
    fn panel(&mut self, r: Rect, radius: f32) {
        self.c.fill_rounded(r, radius, WHITE.with_alpha(0.055));
        self.c.stroke_rounded(r, radius, 1., WHITE.with_alpha(0.11));
    }
    fn icon_tile(&mut self, r: Rect, name: &str, strong: bool) {
        self.c.fill_rounded(r, 11., if strong { self.accent.with_alpha(0.3) } else { WHITE.with_alpha(0.09) });
        let s = r.w * 0.48;
        icon::draw(self.c, name, Rect::new(r.x + (r.w - s) / 2., r.y + (r.h - s) / 2., s, s), 2., TEXT);
    }
    fn primary(&mut self, r: Rect, label: &str, ic: Option<&str>, enabled: bool, hot: bool) {
        let a = if enabled { self.accent } else { self.accent.lerp(Color::hex(0x23265c), 0.55) };
        if enabled {
            self.c.drop_shadow(r, 13., Shadow { offset_x: 0., offset_y: 10., blur: 26., spread: -2., color: a.with_alpha(if hot { 0.7 } else { 0.5 }) });
        }
        let top = if hot { a.lerp(WHITE, 0.18) } else { a.lerp(WHITE, 0.08) };
        self.c.fill_rounded_with(r, 13., |t| top.lerp(a, t));
        self.c.inset_highlight(r, 13., WHITE.with_alpha(0.18));
        let fg = if enabled { WHITE } else { WHITE.with_alpha(0.5) };
        let size = if r.h >= 48. { 16. } else { 15. };
        self.label(r, label, ic, size, fg, true);
    }
    fn secondary(&mut self, r: Rect, label: &str, ic: Option<&str>, enabled: bool, hot: bool) {
        self.c.fill_rounded(r, 12., WHITE.with_alpha(if hot { 0.11 } else { 0.05 }));
        self.c.stroke_rounded(r, 12., 1., WHITE.with_alpha(0.13));
        let fg = if enabled { TEXT } else { MUTED.with_alpha(0.55) };
        self.label(r, label, ic, 14., fg, false);
    }
    fn label(&mut self, r: Rect, label: &str, ic: Option<&str>, size: f32, fg: Color, trailing: bool) {
        let iw = if ic.is_some() { 16. } else { 0. };
        let gap = if ic.is_some() && !label.is_empty() { 9. } else { 0. };
        let mut size = size;
        let mut tw = if label.is_empty() { 0. } else { self.t.measure(label, style(size, 600., fg)) };
        // Hay idiomas más largos: el texto se reduce un poco antes de salirse del botón.
        let room = r.w - iw - gap - 16.;
        if tw > room {
            size = (size * room / tw).max(10.);
            tw = self.t.measure(label, style(size, 600., fg));
        }
        let mut x = r.x + (r.w - tw - iw - gap) / 2.;
        let iy = r.y + (r.h - 16.) / 2.;
        if let (Some(name), false) = (ic, trailing) {
            icon::draw(self.c, name, Rect::new(x, iy, 16., 16.), 2.2, fg);
            x += iw + gap;
        }
        if !label.is_empty() {
            x = self.text(x, r.y + r.h / 2. + size * 0.36, label, size, 600., fg) + gap;
        }
        if let (Some(name), true) = (ic, trailing) {
            icon::draw(self.c, name, Rect::new(x, iy, 16., 16.), 2.2, fg);
        }
    }
    fn select(&mut self, r: Rect, ic: &str, value: &str, chevron: bool, hot: bool) {
        self.c.fill_rounded(r, 12., WHITE.with_alpha(if hot { 0.11 } else { 0.07 }));
        self.c.stroke_rounded(r, 12., 1., WHITE.with_alpha(if hot { 0.2 } else { 0.12 }));
        icon::draw(self.c, ic, Rect::new(r.x + 15., r.y + 14., 18., 18.), 2., MUTED);
        self.text(r.x + 44., r.y + 29., value, 15., 500., if chevron { TEXT } else { TEXT.with_alpha(0.85) });
        if chevron {
            icon::draw(self.c, "ChevronDown", Rect::new(r.x + r.w - 32., r.y + 15., 16., 16.), 2., MUTED);
        }
    }
    fn input(&mut self, r: Rect, ic: &str, value: &str, hint: &str, focused: bool, hot: bool) {
        self.c.fill_rounded(r, 12., WHITE.with_alpha(if focused { 0.1 } else if hot { 0.09 } else { 0.07 }));
        if focused {
            self.c.stroke_rounded(Rect::new(r.x - 2., r.y - 2., r.w + 4., r.h + 4.), 14., 3., self.accent.with_alpha(0.35));
            self.c.stroke_rounded(r, 12., 1.5, self.accent.lerp(WHITE, 0.3));
        } else {
            self.c.stroke_rounded(r, 12., 1., WHITE.with_alpha(0.12));
        }
        icon::draw(self.c, ic, Rect::new(r.x + 15., r.y + 14., 18., 18.), 2., MUTED);
        let end = if value.is_empty() {
            self.text(r.x + 44., r.y + 29., hint, 14.5, 400., MUTED.with_alpha(0.75));
            r.x + 44.
        } else {
            let v = value.to_string();
            self.text(r.x + 44., r.y + 29., &v, 14.5, 500., TEXT)
        };
        if focused {
            self.c.fill_rounded(Rect::new(end + 1., r.y + 13., 2., 20.), 1., self.accent.lerp(WHITE, 0.4));
        }
    }
    fn segmented(&mut self, r: Rect, items: &[&str], selected: usize) {
        self.c.fill_rounded(r, 12., WHITE.with_alpha(0.07));
        self.c.stroke_rounded(r, 12., 1., WHITE.with_alpha(0.1));
        let n = items.len().max(1) as f32;
        let sw = (r.w - 8.) / n;
        for (i, it) in items.iter().enumerate() {
            let s = Rect::new(r.x + 4. + i as f32 * sw, r.y + 4., sw, r.h - 8.);
            if i == selected {
                self.c.fill_rounded(s, 9., WHITE.with_alpha(0.16));
                self.c.inset_highlight(s, 9., WHITE.with_alpha(0.12));
            }
            let fg = if i == selected { TEXT } else { MUTED };
            let icon_name = match *it {
                t if t == tr("Claro") => Some("Sun"),
                t if t == tr("Oscuro") => Some("Moon"),
                _ => None,
            };
            self.label(s, it, icon_name, 13.5, fg, false);
        }
    }
    fn toggle_row(&mut self, r: Rect, ic: &str, title: &str, desc: &str, on: bool, hot: bool) {
        self.c.fill_rounded(r, 14., WHITE.with_alpha(if hot { 0.085 } else { 0.055 }));
        self.c.stroke_rounded(r, 14., 1., WHITE.with_alpha(0.11));
        self.icon_tile(Rect::new(r.x + 14., r.y + (r.h - 40.) / 2., 40., 40.), ic, false);
        self.text(r.x + 66., r.y + r.h / 2. - 3., title, 14.5, 600., TEXT);
        self.text(r.x + 66., r.y + r.h / 2. + 16., desc, 12., 400., MUTED);
        let sw = Rect::new(r.x + r.w - 62., r.y + (r.h - 28.) / 2., 48., 28.);
        self.c.fill_rounded(sw, 14., if on { self.accent } else { WHITE.with_alpha(0.16) });
        let kx = if on { sw.x + sw.w - 14. } else { sw.x + 14. };
        self.c.fill_circle(kx, sw.y + 14., 11., WHITE);
    }
    fn badge(&mut self, rx: f32, cy: f32, label: &str, ic: &str) {
        let w = self.t.measure(label, style(12., 600., TEXT)) + 40.;
        self.badge_at(Rect::new(rx - w, cy - 14., w, 28.), label, ic);
    }
    fn badge_c(&mut self, cx: f32, cy: f32, label: &str, ic: &str) {
        let w = self.t.measure(label, style(12., 600., TEXT)) + 40.;
        self.badge_at(Rect::new(cx - w / 2., cy - 15., w, 30.), label, ic);
    }
    fn badge_at(&mut self, r: Rect, label: &str, ic: &str) {
        self.c.fill_rounded(r, r.h / 2., WHITE.with_alpha(0.07));
        self.c.stroke_rounded(r, r.h / 2., 1., WHITE.with_alpha(0.15));
        icon::draw(self.c, ic, Rect::new(r.x + 12., r.y + (r.h - 13.) / 2., 13., 13.), 2.4, LAVENDER);
        self.text(r.x + 31., r.y + r.h / 2. + 4.5, label, 12., 600., TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Tablas, resúmenes de las apps y avisos del instalador: se traducen al pintarlos.
    #[test]
    fn everything_the_assistant_says_is_translated() {
        let keys = crate::i18n::keys();
        let ui = Onboarding::default();
        let mut said: Vec<String> = STEPS.iter().map(|s| s.to_string()).collect();
        said.extend(HEADERS.iter().flat_map(|h| [h.0, h.1, h.2]).filter(|t| !t.is_empty()).map(String::from));
        said.extend(CATEGORIES.iter().map(|c| c.1.to_string()));
        said.extend(ui.browsers.iter().chain(&ui.catalog).map(|c| c.summary.to_string()));
        let service = concat!(include_str!("../../cairn-installer/src/service.rs"), include_str!("../../cairn-installer/src/lib.rs"));
        for call in ["progress(", "Err(", "ok_or("] {
            for (at, _) in service.match_indices(call) {
                let rest: String = service[at + call.len()..].chars().take(40).collect();
                let Some(quote) = rest.find('"').filter(|q| !rest[..*q].contains([';', '{', '!', '|', ')'])) else { continue };
                let text = service[at + call.len()..][quote + 1..].split('"').next().unwrap();
                said.push(text.to_string());
            }
        }
        let missing: Vec<_> = said.iter().filter(|t| !keys.contains(t.as_str())).collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn incomplete_account_cannot_advance() {
        let mut ui = Onboarding::default();
        ui.step = 4;
        assert!(ui.activate(Action::Next).is_none());
        assert_eq!(ui.step, 4);
        assert!(!ui.error.is_empty());
        ui.fields[2] = "a valid password phrase".into();
        ui.fields[3] = "different phrase".into();
        ui.activate(Action::Next);
        assert_eq!(ui.step, 4);
    }
    #[test]
    fn confirmation_required_before_install_request() {
        let mut ui = Onboarding::default();
        ui.step = REVIEW;
        assert!(ui.activate(Action::Install).is_none());
        assert!(!ui.installing);
        assert!(!ui.accepted);
    }
    #[test]
    fn edited_fields_invalidate_confirmation() {
        let mut ui = Onboarding::default();
        ui.accepted = true;
        ui.widgets.push(Widget {
            rect: Rect::new(0., 0., 10., 10.),
            label: String::new(),
            action: Action::Field(1),
            enabled: true,
            field: true,
        });
        ui.focus = Some(0);
        ui.input("x");
        assert!(!ui.accepted);
    }
    #[test]
    fn keyboard_menu_sits_above_the_content_and_closes_on_choice() {
        let mut ui = Onboarding::default();
        ui.step = 1;
        ui.activate(Action::Menu(Menu::Keyboard));
        ui.paint(1280, 800, &mut crate::desktop_render::NoText);
        let us = ui.widgets.iter().find(|w| matches!(w.action, Action::Keyboard("us"))).unwrap().rect;
        let i = ui.hit((us.x + us.w / 2.) as f64, (us.y + us.h / 2.) as f64).unwrap();
        let action = ui.widgets[i].action.clone();
        assert!(matches!(action, Action::Keyboard("us")));
        ui.activate(action);
        assert_eq!(ui.account.keyboard, "us");
        assert!(ui.menu.is_none());
    }
    #[test]
    fn a_browser_is_required_and_goes_to_the_installer() {
        let mut ui = Onboarding::default();
        ui.step = 6;
        ui.reached = 6;
        assert!(ui.activate(Action::Next).is_none());
        assert_eq!(ui.step, 6);
        assert!(!ui.error.is_empty());
        ui.paint(1280, 800, &mut crate::desktop_render::NoText);
        assert!(ui.widgets.iter().any(|w| matches!(w.action, Action::Next) && !w.enabled));
        let brave = ui.browsers.iter().position(|b| b.id == "brave").unwrap();
        ui.activate(Action::Browser(brave));
        let gimp = ui.catalog.iter().position(|c| c.id == "gimp").unwrap();
        ui.activate(Action::App(gimp));
        ui.activate(Action::Next);
        assert_eq!(ui.step, 7);
        ui.fill_account_apps();
        assert_eq!(ui.account.browser, "com.brave.Browser");
        assert_eq!(ui.account.apps, ["org.gimp.GIMP"]);
        assert!(ui.account.validate_apps().is_ok());
    }
    #[test]
    fn search_and_categories_filter_the_catalog() {
        let mut ui = Onboarding::default();
        assert!(ui.browsers.len() >= 5 && ui.catalog.iter().all(|c| !BROWSERS.contains(&c.id)));
        ui.fields[4] = "musica".into();
        assert!(ui.visible_apps().iter().any(|&i| ui.catalog[i].id == "spotify"));
        ui.fields[4].clear();
        ui.activate(Action::Category(CATEGORIES.iter().position(|c| c.0 == "games").unwrap()));
        let games = ui.visible_apps();
        assert!(!games.is_empty() && games.iter().all(|&i| ui.catalog[i].category == "games"));
        // Las páginas no pasan de la última.
        ui.step = 6;
        ui.activate(Action::Category(0));
        for _ in 0..50 {
            ui.paint(1280, 800, &mut crate::desktop_render::NoText);
            ui.activate(Action::AppPage(1));
        }
        assert_eq!(ui.app_page, ui.app_pages - 1);
    }
    #[test]
    fn region_follows_the_language_and_settings_reach_the_account() {
        let mut ui = Onboarding::default();
        ui.activate(Action::Language(crate::i18n::index("pt").unwrap()));
        assert_eq!((ui.account.language.as_str(), ui.account.region.as_str()), ("pt", "pt_BR"));
        ui.activate(Action::Region("pt_PT"));
        ui.activate(Action::Language(crate::i18n::index("pt").unwrap()));
        assert_eq!(ui.account.region, "pt_PT");
        ui.activate(Action::Clock(false));
        ui.activate(Action::Mode("auto"));
        ui.activate(Action::Wallpaper(2));
        ui.activate(Action::Dock(2));
        let a = &ui.account;
        assert_eq!((a.clock_24h, a.mode.as_str(), a.wallpaper.as_str(), a.dock.as_str()), (false, "auto", "noche", "lateral"));
        assert!(a.validate("una frase privada larga").is_ok());
    }
    #[test]
    fn wifi_password_is_sent_to_the_service() {
        use cairn_wifi::{Network, Security};
        let mut ui = Onboarding::default();
        ui.wifi.known = true;
        ui.wifi.report.adapter = true;
        ui.wifi.report.enabled = true;
        ui.wifi.report.networks = vec![Network { ssid: b"Casa".to_vec(), signal: 80, security: Security::Password, saved: false, active: false }];
        ui.activate(Action::WifiChoose(b"Casa".to_vec()));
        assert!(ui.wifi_out.is_empty());
        ui.fields[5] = "clave segura".into();
        ui.activate(Action::WifiJoin);
        assert_eq!(ui.wifi_out, [crate::wifi::Command::Connect(b"Casa".to_vec(), Some("clave segura".into()))]);
        assert!(ui.fields[5].is_empty());
    }
    #[test]
    fn every_step_paints_inside_the_card() {
        let mut ui = Onboarding::default();
        for (step, (w, h)) in (0..STEPS.len()).flat_map(|s| [(s, (1280, 800)), (s, (1024, 720))]) {
            ui.step = step;
            ui.paint(w, h, &mut crate::desktop_render::NoText);
            let card = card_rect(w as f32, h as f32);
            for w in &ui.widgets {
                assert!(w.rect.x >= card.x && w.rect.y >= card.y && w.rect.x + w.rect.w <= card.x + card.w && w.rect.y + w.rect.h <= card.y + card.h, "paso {step}: {:?}", w.action);
            }
        }
    }
}
