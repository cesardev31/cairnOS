//! Onboarding de instalación: estado de la interfaz y composición Cairn.
use crate::{
    desktop_render::{self, TextPainter, TextStyle},
    icon,
    paint::{Canvas, Color, Rect, Shadow},
    topbar::draw_cairn_mark,
};
use cairn_installer::{Account, Disk, GIB, Plan, Reply, Request};
use cairn_theme::colors::Accent;
const STEPS: [&str; 9] = [
    "Bienvenida",
    "Idioma y región",
    "Apariencia",
    "Disco de destino",
    "Tu cuenta",
    "Conexión",
    "Aplicaciones",
    "Privacidad y seguridad",
    "Revisar e instalar",
];
#[derive(Clone, Debug)]
pub enum Action {
    Next,
    Back,
    Step(usize),
    Dark(bool),
    Accent(usize),
    Motion,
    Keyboard(&'static str),
    KeyboardMenu,
    Disk(usize),
    Advanced(bool),
    Esp,
    Root(i32),
    Field(usize),
    Confirm,
    Install,
    Finish,
    Refresh,
    /// Abre Ajustes para elegir una red Wi-Fi.
    Wifi,
    /// Cierra el asistente y abre el escritorio del medio live, sin instalar.
    Try,
    DiskPage(i32),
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
    pub fields: [String; 4],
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
    /// Menú de distribuciones de teclado abierto.
    pub menu: bool,
    /// Hora y fecha locales para la muestra de formato.
    pub clock: (String, String),
    backdrop: Option<Canvas>,
    preview: Option<Canvas>,
}
impl Default for Onboarding {
    fn default() -> Self {
        Self {
            step: 0,
            reached: 0,
            disk_page: 0,
            account: Account::default(),
            fields: [String::new(), "cairn".into(), String::new(), String::new()],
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
            menu: false,
            clock: (String::new(), String::new()),
            backdrop: None,
            preview: None,
        }
    }
}
impl Onboarding {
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
            _ => self.error = result.err().unwrap_or("No se encontraron discos".into()),
        }
    }
    fn get_plan(&mut self) -> bool {
        let Some(d) = self.selected.and_then(|i| self.disks.get(i)) else {
            self.error = "Selecciona un disco disponible".into();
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
                self.error = result.err().unwrap_or("No se pudo revisar el disco".into());
                false
            }
        }
    }
    pub fn activate(&mut self, action: Action) -> Option<Request> {
        if self.installing {
            return None;
        }
        self.error.clear();
        if !matches!(action, Action::KeyboardMenu) {
            self.menu = false;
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
                        self.error = "Las contraseñas no coinciden".into();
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
                if self.step < 8 {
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
                    if i == 8 {
                        self.account.display_name = self.fields[0].clone();
                        self.account.username = self.fields[1].clone();
                        if self.fields[2] != self.fields[3] {
                            self.error = "Las contraseñas no coinciden".into();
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
            Action::Dark(d) => self.account.dark = d,
            Action::Accent(i) => self.account.accent = Accent::ALL[i].id().into(),
            Action::Motion => self.account.reduced_motion = !self.account.reduced_motion,
            Action::Keyboard(k) => self.account.keyboard = k.into(),
            Action::KeyboardMenu => self.menu = !self.menu,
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
            Action::Wifi => {
                crate::settings::request_section("red");
                if let Err(e) = crate::launch::launch("ajustes") {
                    self.error = e;
                }
            }
            Action::DiskPage(d) => {
                let max = self.disks.len().saturating_sub(1) / 2;
                self.disk_page = if d < 0 {
                    self.disk_page.saturating_sub(1)
                } else {
                    (self.disk_page + 1).min(max)
                };
            }
            Action::Confirm => self.accepted = !self.accepted,
            Action::Install => {
                if !self.accepted {
                    self.error = "Confirma que se borrará el disco seleccionado".into();
                    return None;
                }
                let reviewed = self.plan.clone();
                if !self.get_plan() {
                    return None;
                }
                if reviewed != self.plan {
                    self.accepted = false;
                    self.error = "El diseño cambió. Revisa el resumen y vuelve a confirmar".into();
                    return None;
                }
                self.account.display_name = self.fields[0].clone();
                self.account.username = self.fields[1].clone();
                if let Err(e) = self.account.validate(&self.fields[2]) {
                    self.error = e;
                    return None;
                }
                if self.fields[2] != self.fields[3] {
                    self.error = "Las contraseñas no coinciden".into();
                    return None;
                }
                let plan = self.plan.clone().unwrap();
                self.installing = true;
                self.message = "Preparando la instalación".into();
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
                    _ => self.error = "No se pudo abrir el escritorio".into(),
                }
            }
        }
        None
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
                self.accepted = false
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
            self.accepted = false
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
            v.push("tu nombre")
        }
        let mut a = self.account.clone();
        a.username = self.fields[1].clone();
        if a.validate("una contraseña válida larga").is_err() {
            v.push("un usuario válido")
        }
        if self.fields[2].chars().count() < 12 {
            v.push("una contraseña de 12 caracteres")
        } else if self.fields[2] != self.fields[3] {
            v.push("repetir la misma contraseña")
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
        let pending = |s: &str| if s.trim().is_empty() { "Pendiente".to_string() } else { s.to_string() };
        match self.step {
            1 => ("Idioma y región", vec![
                ("Idioma".into(), "Español".into()),
                ("Región".into(), "Colombia".into()),
                ("Teclado".into(), kb),
            ]),
            2 => ("Apariencia", vec![
                ("Modo".into(), if self.account.dark { "Oscuro" } else { "Claro" }.into()),
                ("Acento".into(), accent_label(self.accent()).into()),
                ("Movimiento".into(), if self.account.reduced_motion { "Reducido" } else { "Completo" }.into()),
            ]),
            3 => ("Disco de destino", vec![
                ("Disco".into(), self.selected.and_then(|i| self.disks.get(i)).map(|d| d.name.clone()).unwrap_or("Sin elegir".into())),
                ("Tamaño".into(), self.selected.and_then(|i| self.disks.get(i)).map(|d| format!("{:.1} GiB", d.bytes as f64 / GIB as f64)).unwrap_or("—".into())),
                ("Modo".into(), if self.advanced { "Avanzado" } else { "Sencillo" }.into()),
            ]),
            4 => ("Tu cuenta", vec![
                ("Nombre".into(), pending(&self.fields[0])),
                ("Usuario".into(), pending(&self.fields[1])),
                ("Contraseña".into(), if self.fields[2].chars().count() >= 12 && self.fields[2] == self.fields[3] { "Lista" } else { "Pendiente" }.into()),
            ]),
            5 => ("Red", vec![("Conexión".into(), if network().iter().any(|n| n.up) { "Conectado" } else { "Sin conexión" }.into())]),
            6 => ("Aplicaciones", vec![("Incluidas".into(), "3".into()), ("Descargas".into(), "Ninguna".into())]),
            7 => ("Privacidad", vec![
                ("Telemetría".into(), "Nunca".into()),
                ("Root".into(), "Bloqueado".into()),
                ("Contraseña".into(), "Hash con sal".into()),
            ]),
            _ => ("Instalación", vec![
                ("Sistema".into(), "CairnOS".into()),
                ("Arranque".into(), "UEFI".into()),
                ("Internet".into(), "Opcional".into()),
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
        p.spaced(x + 20., y + 111., &format!("PASO {} DE {}", current + 1, total), 10.5, 700., MUTED, 1.6);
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
            p.text(row.x + 46., row.y + 24., label, 13.5, if i == current { 600. } else { 400. }, if i == current || done { TEXT } else { MUTED });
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
            let headed = !matches!(self.step, 0 | 8);
            let mut top = y + 160.;
            if headed {
                let (eyebrow, heading, sub) = HEADERS[self.step];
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
                5 => self.paint_network(&mut p, mx, mw, top),
                6 => self.paint_apps(&mut p, mx, mw, top),
                7 => self.paint_privacy(&mut p, mx, mw, top),
                _ => self.paint_review(&mut p, mx, mw, y, foot),
            }
            let back = Rect::new(mx, foot + 14., 104., 44.);
            let id = self.push(back, Action::Back, self.step > 0, false);
            p.secondary(back, "Atrás", Some("ArrowLeft"), self.step > 0, self.hot(id));
            if !matches!(self.step, 0 | 8) {
                let next = next_rect(card);
                let ok = self.step != 3 || self.selected.is_some();
                let id = self.push(next, Action::Next, ok, false);
                p.primary(next, "Continuar", Some("ArrowRight"), ok, self.hot(id));
            }
        }
        if !self.error.is_empty() {
            let r = Rect::new(mx, foot - 52., mw, 40.);
            p.c.fill_rounded(r, 11., Color::hex(0xf4a68a).with_alpha(0.12));
            p.c.stroke_rounded(r, 11., 1., Color::hex(0xf4a68a).with_alpha(0.35));
            icon::draw(p.c, "Info", Rect::new(r.x + 13., r.y + 11., 18., 18.), 2., CORAL);
            let fitted = ellipsis(p.t, &self.error, r.w - 60., 13., 500.);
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
        p.text_c(cx, mid - 76., "Bienvenido a Cairn", 44., 700., TEXT);
        p.text_c(cx, mid - 36., "Tu sistema. Tus reglas.", 20., 600., LAVENDER);
        p.wrap(cx, mid + 6., 520., "CairnOS es un sistema operativo propio construido desde fuentes verificadas sobre Linux, con un escritorio hecho desde cero. En unos minutos tendrás un equipo a tu medida.", 15., MUTED, 22., true);
        let chips = [("Box", "Desde fuentes"), ("ShieldCheck", "Firmado y verificado"), ("Palette", "A tu manera")];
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
        let r = Rect::new(cx - 180., mid + 152., 170., 50.);
        let id = self.push(r, Action::Next, true, false);
        p.primary(r, "Instalar", Some("ArrowRight"), true, self.hot(id));
        // Desde el USB se puede usar CairnOS tal cual, sin tocar los discos.
        let r = Rect::new(cx + 10., mid + 152., 170., 50.);
        let id = self.push(r, Action::Try, true, false);
        p.secondary(r, "Probar sin instalar", None, true, self.hot(id));
    }
    fn paint_region(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let col = (mw - 20.) / 2.;
        p.text(mx, top + 4., "Idioma del sistema", 12.5, 600., MUTED);
        p.select(Rect::new(mx, top + 16., col, 46.), "Languages", "Español", false, false);
        p.text(mx + col + 20., top + 4., "Región", 12.5, 600., MUTED);
        p.select(Rect::new(mx + col + 20., top + 16., col, 46.), "MapPin", "Colombia", false, false);
        p.text(mx, top + 92., "Distribución de teclado", 12.5, 600., MUTED);
        let r = Rect::new(mx, top + 104., col, 46.);
        let id = self.push(r, Action::KeyboardMenu, true, false);
        let kb = keyboard_label(&self.account.keyboard);
        p.select(r, "Keyboard", kb, true, self.hot(id) || self.menu);
        p.text(mx + col + 20., top + 92., "Formato horario", 12.5, 600., MUTED);
        p.segmented(Rect::new(mx + col + 20., top + 104., 170., 46.), &["24 horas"], 0);
        let card = Rect::new(mx, top + 174., mw, 78.);
        p.panel(card, 14.);
        let ic = Rect::new(card.x + 17., card.y + 17., 44., 44.);
        p.c.fill_rounded(ic, 12., p.accent.with_alpha(0.28));
        icon::draw(p.c, "Clock", Rect::new(ic.x + 11., ic.y + 11., 22., 22.), 2., TEXT);
        p.text(card.x + 77., card.y + 31., "Así verás la fecha y la hora", 12., 500., MUTED);
        let (time, date) = &self.clock;
        let when = if time.is_empty() { "Hora del equipo".to_string() } else { format!("{date} · {time}") };
        p.text(card.x + 77., card.y + 57., &when, 18., 700., TEXT);
        p.wrap(mx, top + 284., mw, "CairnOS incluye español de Colombia con UTF-8. Elige la distribución que coincide con las teclas de tu equipo; se usará en la consola, la pantalla de inicio y el escritorio.", 12.5, MUTED, 19., false);
        if self.menu {
            let opts = [("latam", "Latinoamericano"), ("es", "Español"), ("us", "Inglés de EE. UU.")];
            let m = Rect::new(r.x, r.y + r.h + 6., r.w, 10. + opts.len() as f32 * 40.);
            p.c.drop_shadow(m, 14., Shadow { offset_x: 0., offset_y: 14., blur: 30., spread: 0., color: Color::hex(0x05061a).with_alpha(0.5) });
            p.c.fill_rounded(m, 14., Color::hex(0x2c3070));
            p.c.stroke_rounded(m, 14., 1., WHITE.with_alpha(0.14));
            for (i, (k, l)) in opts.into_iter().enumerate() {
                let o = Rect::new(m.x + 5., m.y + 5. + i as f32 * 40., m.w - 10., 40.);
                let id = self.push(o, Action::Keyboard(k), true, false);
                let sel = self.account.keyboard == k;
                if sel || self.hot(id) {
                    p.c.fill_rounded(o, 10., if sel { p.accent.with_alpha(0.45) } else { WHITE.with_alpha(0.07) });
                }
                p.text(o.x + 14., o.y + 25., l, 14., 500., TEXT);
                if sel {
                    icon::draw(p.c, "Check", Rect::new(o.x + o.w - 30., o.y + 12., 16., 16.), 2.5, TEXT);
                }
            }
        }
    }
    fn paint_appearance(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let col = (mw - 30.) * 0.52;
        p.text(mx, top + 4., "Modo", 13., 600., TEXT);
        let seg = Rect::new(mx, top + 16., 230., 44.);
        p.segmented(seg, &["Claro", "Oscuro"], self.account.dark as usize);
        let half = (seg.w - 8.) / 2.;
        self.push(Rect::new(seg.x + 4., seg.y + 4., half, seg.h - 8.), Action::Dark(false), true, false);
        self.push(Rect::new(seg.x + 4. + half, seg.y + 4., half, seg.h - 8.), Action::Dark(true), true, false);
        p.text(mx, top + 98., "Color de acento", 13., 600., TEXT);
        p.text_r(mx + col, top + 98., accent_label(self.accent()), 12.5, 400., MUTED);
        for (i, a) in Accent::ALL.into_iter().enumerate() {
            let cx = mx + 18. + i as f32 * 46.;
            let cy = top + 130.;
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
        let row = Rect::new(mx, top + 182., col, 72.);
        let id = self.push(row, Action::Motion, true, false);
        p.toggle_row(row, "Sparkles", "Reducir movimiento", "Animaciones más suaves y breves.", self.account.reduced_motion, self.hot(id));
        p.wrap(mx, top + 286., col, "Los cambios se ven al instante en la vista previa y se aplicarán al escritorio instalado.", 12.5, MUTED, 19., false);
        // Vista previa del escritorio con el modo y el acento elegidos.
        let px = mx + col + 30.;
        let pw = mw - col - 30.;
        p.text(px, top + 4., "Vista previa", 13., 600., TEXT);
        let pr = Rect::new(px, top + 16., pw, pw * 0.62);
        if self.preview.as_ref().is_none_or(|b| b.width != pr.w as usize || b.height != pr.h as usize) {
            let mut b = Canvas::new(pr.w as usize, pr.h as usize);
            desktop_render::draw_wallpaper(&mut b, &desktop_render::LAGO_ALPINO);
            b.mask_rounded(Rect::new(0., 0., pr.w, pr.h), 14., 1.);
            self.preview = Some(b);
        }
        p.c.draw_canvas(self.preview.as_ref().unwrap(), pr.x as i32, pr.y as i32);
        p.c.stroke_rounded(pr, 14., 1., WHITE.with_alpha(0.18));
        let dark = self.account.dark;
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
        let dock = Rect::new(pr.x + pr.w / 2. - 50., pr.y + pr.h - 24., 100., 16.);
        p.c.fill_rounded(dock, 8., if dark { Color::hex(0x141633).with_alpha(0.65) } else { WHITE.with_alpha(0.65) });
        for (i, a) in Accent::ALL.into_iter().enumerate() {
            p.c.fill_rounded(Rect::new(dock.x + 9. + i as f32 * 14.5, dock.y + 4., 9., 9.), 3., Color::from(a.rgb()));
        }
        let caption = format!("{} · {}{}", if dark { "Oscuro" } else { "Claro" }, accent_label(self.accent()), if self.account.reduced_motion { " · Movimiento reducido" } else { "" });
        p.text(px, pr.y + pr.h + 24., &caption, 12.5, 400., MUTED);
    }
    fn paint_disk(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let r = Rect::new(mx + mw - 124., top - 102., 124., 38.);
        let id = self.push(r, Action::Refresh, true, false);
        p.secondary(r, "Actualizar", Some("RefreshCw"), true, self.hot(id));
        if self.disks.is_empty() {
            let e = Rect::new(mx, top, mw, 120.);
            p.panel(e, 16.);
            icon::draw(p.c, "HardDrive", Rect::new(e.x + mw / 2. - 16., e.y + 22., 32., 32.), 1.8, MUTED);
            p.text_c(e.x + mw / 2., e.y + 88., "No se encontraron discos. Conecta uno y pulsa Actualizar.", 14., 500., TEXT);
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
            p.text(r.x + 68., r.y + 49., &format!("{:.1} GiB{}", d.bytes as f64 / GIB as f64, if d.blocked.is_some() { " · Es el medio que estás usando" } else { "" }), 12.5, 400., MUTED);
            if sel {
                p.c.fill_circle(r.x + r.w - 30., r.y + 33., 12., p.accent);
                icon::draw(p.c, "Check", Rect::new(r.x + r.w - 37., r.y + 26., 14., 14.), 3., WHITE);
            } else if d.blocked.is_some() {
                p.badge(r.x + r.w - 16., r.y + 33., "En uso", "Lock");
            } else {
                p.c.fill_circle(r.x + r.w - 30., r.y + 33., 12., WHITE.with_alpha(0.25));
                p.c.fill_circle(r.x + r.w - 30., r.y + 33., 10.5, Color::hex(0x24275c));
            }
        }
        let mut yy = top + 2. * 76.;
        if self.disks.len() > 2 {
            let a = Rect::new(mx, yy, 110., 34.);
            let id = self.push(a, Action::DiskPage(-1), self.disk_page > 0, false);
            p.secondary(a, "Anterior", Some("ChevronLeft"), self.disk_page > 0, self.hot(id));
            let more = (self.disk_page + 1) * 2 < self.disks.len();
            let b = Rect::new(mx + 120., yy, 130., 34.);
            let id = self.push(b, Action::DiskPage(1), more, false);
            p.secondary(b, "Más discos", Some("ChevronRight"), more, self.hot(id));
            yy += 48.;
        } else {
            yy += 4.;
        }
        p.text(mx, yy + 14., "Particiones", 13., 600., TEXT);
        let seg = Rect::new(mx, yy + 26., 260., 44.);
        p.segmented(seg, &["Sencillo", "Avanzado"], self.advanced as usize);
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
            let label = if self.root == 0 { "Sistema: todo el resto".to_string() } else { format!("Sistema: {} GiB", self.root) };
            let lw = p.t.measure(&label, style(13.5, 600., TEXT));
            p.text(mx + 240., ny + 26., &label, 13.5, 600., TEXT);
            let pl = Rect::new(mx + 254. + lw, ny, 40., 40.);
            let id = self.push(pl, Action::Root(1), true, false);
            p.secondary(pl, "", Some("Plus"), true, self.hot(id));
            p.wrap(mx, ny + 66., mw, "GPT nuevo · EFI FAT32 · / ext4 · sin swap. Un sistema de 0 GiB usa todo el espacio restante. No se conservan las particiones anteriores.", 12.5, MUTED, 19., false);
        } else {
            p.wrap(mx, ny + 8., mw, "Se usa el disco completo: 512 MiB para el arranque EFI y el resto para CairnOS (ext4). Se borrarán todas sus particiones. Mínimo 8 GiB.", 12.5, MUTED, 19., false);
        }
    }
    fn paint_account(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let fw = mw - 250.;
        let labels = [("Nombre", "User", "Cómo quieres que te llamemos"), ("Nombre de usuario", "KeyRound", "usuario"), ("Contraseña", "Lock", "Mínimo 12 caracteres"), ("Repetir contraseña", "Lock", "Escríbela de nuevo")];
        for (i, (label, ic, hint)) in labels.into_iter().enumerate() {
            let fy = top + i as f32 * 80. + if i >= 2 { 22. } else { 0. };
            p.text(mx, fy, label, 12.5, 600., MUTED);
            let r = Rect::new(mx, fy + 12., fw, 46.);
            let id = self.push(r, Action::Field(i), true, true);
            let value = if i >= 2 { "•".repeat(self.fields[i].chars().count()) } else { self.fields[i].clone() };
            p.input(r, ic, &value, hint, self.focus == Some(id), self.hot(id));
            if i == 1 {
                p.text(mx, fy + 75., "Con él iniciarás sesión. Minúsculas, números, - o _.", 12., 400., MUTED);
            }
        }
        let missing = self.account_missing();
        let msg = if missing.is_empty() { "Todo listo. Root quedará bloqueado; tu cuenta es la única para entrar.".to_string() } else { format!("Para continuar falta: {}.", missing.join(", ")) };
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
        let fitted = ellipsis(p.t, if name.is_empty() { "Tu nombre" } else { name }, card.w - 30., 18., 700.);
        p.text_c(cx, cy + 82., &fitted, 18., 700., TEXT);
        let user = if self.fields[1].is_empty() { "usuario" } else { &self.fields[1] };
        let fitted = ellipsis(p.t, &format!("@{user}"), card.w - 30., 13., 400.);
        p.text_c(cx, cy + 104., &fitted, 13., 400., MUTED);
        p.badge_c(cx, cy + 138., "Cuenta personal", "ShieldCheck");
    }
    fn paint_network(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let nets = network();
        let any = nets.iter().any(|n| n.up);
        let r = Rect::new(mx, top, mw, 74.);
        p.panel(r, 14.);
        p.icon_tile(Rect::new(r.x + 16., r.y + 16., 42., 42.), if any { "Globe" } else { "WifiOff" }, any);
        p.text(r.x + 72., r.y + 33., if any { "Conectado a internet" } else { "Sin conexión a internet" }, 15., 600., TEXT);
        p.text(r.x + 72., r.y + 54., if any { "Podrás actualizar el sistema con pacman desde el primer arranque." } else { "Puedes instalar igual: todo lo necesario ya está en este medio." }, 12.5, 400., MUTED);
        let mut yy = top + 92.;
        if nets.is_empty() {
            p.text(mx, yy + 20., "No se detectaron interfaces de red.", 13.5, 400., MUTED);
        }
        for n in nets.iter().take(4) {
            let r = Rect::new(mx, yy, mw, 60.);
            p.panel(r, 14.);
            p.icon_tile(Rect::new(r.x + 14., r.y + 12., 36., 36.), if n.wireless { "Wifi" } else { "Network" }, n.up);
            p.text(r.x + 64., r.y + 27., &format!("{} · {}", if n.wireless { "Wi-Fi" } else { "Cable" }, n.name), 14., 600., TEXT);
            p.text(r.x + 64., r.y + 45., if n.up { "Conectada y con dirección asignada por DHCP" } else { "Sin cable o sin señal" }, 12., 400., MUTED);
            p.badge(r.x + r.w - 16., r.y + 30., if n.up { "Conectada" } else { "Desconectada" }, if n.up { "Check" } else { "X" });
            yy += 70.;
        }
        if nets.iter().any(|n| n.wireless) {
            let b = Rect::new(mx, yy + 6., 220., 44.);
            let id = self.push(b, Action::Wifi, true, false);
            p.secondary(b, "Elegir red Wi-Fi", Some("Wifi"), true, self.hot(id));
            yy += 56.;
        }
        p.wrap(mx, yy + 18., mw, "Las conexiones por cable se configuran solas.", 12.5, MUTED, 19., false);
    }
    fn paint_apps(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let apps = [("Folder", "Archivos", "Explora y organiza tus documentos."), ("Terminal", "Terminal", "Rápida, con pestañas y temas."), ("Globe", "Brave", "Navegador con bloqueo de rastreadores.")];
        let tw = (mw - 32.) / 3.;
        for (i, (ic, name, desc)) in apps.into_iter().enumerate() {
            let r = Rect::new(mx + i as f32 * (tw + 16.), top, tw, 168.);
            p.panel(r, 16.);
            let t = Rect::new(r.x + 18., r.y + 18., 52., 52.);
            p.c.fill_rounded_with(t, 14., |k| p.accent.lerp(WHITE, 0.2 * (1. - k)));
            icon::draw(p.c, ic, Rect::new(t.x + 14., t.y + 14., 24., 24.), 2., WHITE);
            p.text(r.x + 18., r.y + 100., name, 16., 700., TEXT);
            p.wrap(r.x + 18., r.y + 124., tw - 36., desc, 12.5, MUTED, 18., false);
            p.badge(r.x + r.w - 14., r.y + 32., "Incluida", "Check");
        }
        let r = Rect::new(mx, top + 190., mw, 70.);
        p.panel(r, 14.);
        p.icon_tile(Rect::new(r.x + 16., r.y + 14., 42., 42.), "Download", false);
        p.text(r.x + 72., r.y + 31., "Más aplicaciones con pacman", 14.5, 600., TEXT);
        p.text(r.x + 72., r.y + 51., "Después de instalar, el repositorio firmado de Cairn ofrece más programas.", 12.5, 400., MUTED);
    }
    fn paint_privacy(&mut self, p: &mut Painter, mx: f32, mw: f32, top: f32) {
        let rows = [
            ("Activity", "Sin telemetría", "Cairn no envía datos de uso. El asistente no se conecta a ningún servicio.", "Nunca"),
            ("Lock", "Administrador bloqueado", "La cuenta root no puede iniciar sesión; tu cuenta no tiene privilegios.", "Activado"),
            ("KeyRound", "Contraseña protegida", "Se guarda como hash SHA-512 con sal, nunca como texto.", "Activado"),
            ("ShieldCheck", "Aislamiento del navegador", "Cada sitio web se ejecuta en su propio proceso aislado.", "Activado"),
            ("RefreshCw", "Actualizaciones firmadas", "pacman verifica la firma de cada paquete antes de instalarlo.", "Activado"),
        ];
        for (i, (ic, t, d, state)) in rows.into_iter().enumerate() {
            let r = Rect::new(mx, top + i as f32 * 78., mw, 68.);
            p.panel(r, 14.);
            p.icon_tile(Rect::new(r.x + 16., r.y + 14., 40., 40.), ic, true);
            p.text(r.x + 70., r.y + 29., t, 14.5, 600., TEXT);
            p.text(r.x + 70., r.y + 49., d, 12.5, 400., MUTED);
            p.badge(r.x + r.w - 16., r.y + 34., state, "Check");
        }
    }
    fn paint_review(&mut self, p: &mut Painter, mx: f32, mw: f32, y: f32, foot: f32) {
        let cx = mx + mw / 2.;
        let top = y + 52.;
        p.c.fill_circle(cx, top + 40., 46., p.accent.with_alpha(0.25));
        p.c.fill_circle(cx, top + 40., 36., p.accent);
        icon::draw(p.c, "HardDrive", Rect::new(cx - 16., top + 24., 32., 32.), 2.2, WHITE);
        p.text_c(cx, top + 124., "Todo listo para instalar", 34., 700., TEXT);
        p.text_c(cx, top + 152., "Revisa el resumen antes de borrar el disco.", 15., 400., MUTED);
        let disk = self.plan.as_ref().map(|pl| format!("{} · {:.1} GiB", pl.path, pl.disk_bytes as f64 / GIB as f64)).unwrap_or("—".into());
        let efi = self.plan.as_ref().map(|pl| format!("{} MiB · FAT32", pl.esp_mib)).unwrap_or("—".into());
        let root = self.plan.as_ref().map(|pl| format!("{:.1} GiB · ext4", pl.root_sectors as f64 * 512. / GIB as f64)).unwrap_or("—".into());
        let cells = [
            ("Idioma", "Español".to_string()), ("Teclado", keyboard_label(&self.account.keyboard).to_string()),
            ("Apariencia", format!("{} · {}", if self.account.dark { "Oscuro" } else { "Claro" }, accent_label(self.accent()))), ("Usuario", self.fields[1].clone()),
            ("Disco", disk), ("Arranque", efi),
            ("Sistema", root), ("Privacidad", "Sin telemetría".to_string()),
        ];
        let tw = mw.min(680.);
        let t = Rect::new(cx - tw / 2., top + 176., tw, 4. * 38. + 12.);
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
        p.text(warn.x + 52., warn.y + 23., "Entiendo que se borrarán todos los datos del disco elegido", 13.5, 600., TEXT);
        p.text(warn.x + 52., warn.y + 41., "Esta acción no se puede deshacer.", 12., 400., CORAL);
        let b = Rect::new(cx - 105., (warn.y + warn.h + foot) / 2. - 25., 210., 50.);
        let id = self.push(b, Action::Install, self.accepted, false);
        p.primary(b, "Instalar CairnOS", Some("ArrowRight"), self.accepted, self.hot(id));
    }
    fn paint_installing(&mut self, p: &mut Painter, mx: f32, mw: f32, y: f32, foot: f32) {
        let cx = mx + mw / 2.;
        let mid = (y + foot) / 2.;
        p.c.fill_circle(cx, mid - 120., 46., p.accent.with_alpha(0.22));
        p.c.fill_circle(cx, mid - 120., 36., p.accent);
        icon::draw(p.c, "Download", Rect::new(cx - 16., mid - 136., 32., 32.), 2.2, WHITE);
        p.text_c(cx, mid - 30., "Instalando CairnOS", 34., 700., TEXT);
        let fitted = ellipsis(p.t, &self.message, mw - 40., 15., 400.);
        p.text_c(cx, mid + 2., &fitted, 15., 400., MUTED);
        let bw = mw.min(560.);
        let bar = Rect::new(cx - bw / 2., mid + 34., bw, 10.);
        p.c.fill_rounded(bar, 5., WHITE.with_alpha(0.1));
        let fill = Rect::new(bar.x, bar.y, (bw * self.progress as f32 / 100.).max(10.), 10.);
        let a = p.accent;
        p.c.fill_rounded_with(fill, 5., |_| a);
        p.c.radial_glow(fill.x + fill.w, bar.y + 5., 26., a.lerp(WHITE, 0.4).with_alpha(0.5), &[(0.0, 1.0), (1.0, 0.0)]);
        p.text_c(cx, mid + 82., &format!("{} %", self.progress), 22., 700., TEXT);
        p.text_c(cx, mid + 112., "Mantén el equipo encendido hasta que termine.", 13., 400., MUTED);
    }
    fn paint_done(&mut self, p: &mut Painter, mx: f32, mw: f32, y: f32, foot: f32) {
        let cx = mx + mw / 2.;
        let mid = (y + foot) / 2.;
        p.c.fill_circle(cx, mid - 110., 50., p.accent.with_alpha(0.25));
        p.c.fill_circle(cx, mid - 110., 40., p.accent);
        icon::draw(p.c, "Check", Rect::new(cx - 18., mid - 128., 36., 36.), 3., WHITE);
        p.text_c(cx, mid - 20., "Todo está listo", 40., 700., TEXT);
        p.wrap(cx, mid + 18., 480., "CairnOS quedó instalado con tu cuenta y tus preferencias. Apaga el equipo, retira el medio de instalación y arranca desde el disco elegido.", 15., MUTED, 22., true);
        let b = Rect::new(cx - 90., mid + 100., 180., 50.);
        let id = self.push(b, Action::Finish, true, false);
        p.primary(b, "Finalizar", Some("ArrowRight"), true, self.hot(id));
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
const HEADERS: [(&str, &str, &str); 9] = [
    ("", "", ""),
    ("Idioma y región", "Elige cómo te habla Cairn", "Estos ajustes definen el idioma del sistema, el teclado y cómo se muestran las fechas y horas."),
    ("Apariencia", "Dale tu estilo al escritorio", "Cada cambio se aplica al instante en la vista previa."),
    ("Disco de destino", "Elige dónde instalar", "Se borrará el disco que elijas. El medio que estás usando aparece bloqueado."),
    ("Tu cuenta", "Crea tu usuario", "Estos datos identifican tu cuenta cada vez que inicias sesión en Cairn."),
    ("Red", "Conéctate a internet", "Con conexión podrás actualizar el sistema. Sin ella puedes seguir y conectarte más tarde."),
    ("Aplicaciones", "Lo que viene incluido", "Estas aplicaciones se instalan con el sistema, sin descargas."),
    ("Privacidad y seguridad", "Tú decides qué comparte tu sistema", "Cairn parte de valores prudentes desde la primera sesión."),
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
fn keyboard_label(k: &str) -> &'static str {
    match k {
        "es" => "Español",
        "us" => "Inglés de EE. UU.",
        _ => "Latinoamericano",
    }
}
fn accent_label(a: Accent) -> &'static str {
    match a {
        Accent::Indigo => "Índigo",
        Accent::Violeta => "Violeta",
        Accent::Azul => "Azul",
        Accent::Turquesa => "Turquesa",
        Accent::Rosa => "Rosa",
        Accent::Cobre => "Cobre",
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
        let tw = if label.is_empty() { 0. } else { self.t.measure(label, style(size, 600., fg)) };
        let iw = if ic.is_some() { 16. } else { 0. };
        let gap = if ic.is_some() && !label.is_empty() { 9. } else { 0. };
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
                "Claro" => Some("Sun"),
                "Oscuro" => Some("Moon"),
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
        ui.step = 8;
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
        ui.activate(Action::KeyboardMenu);
        ui.paint(1280, 800, &mut crate::desktop_render::NoText);
        let us = ui.widgets.iter().find(|w| matches!(w.action, Action::Keyboard("us"))).unwrap().rect;
        let i = ui.hit((us.x + us.w / 2.) as f64, (us.y + us.h / 2.) as f64).unwrap();
        let action = ui.widgets[i].action.clone();
        assert!(matches!(action, Action::Keyboard("us")));
        ui.activate(action);
        assert_eq!(ui.account.keyboard, "us");
        assert!(!ui.menu);
    }
    #[test]
    fn every_step_paints_inside_the_card() {
        let mut ui = Onboarding::default();
        for step in 0..STEPS.len() {
            ui.step = step;
            ui.paint(1280, 800, &mut crate::desktop_render::NoText);
            let card = card_rect(1280., 800.);
            for w in &ui.widgets {
                assert!(w.rect.x >= card.x && w.rect.y >= card.y && w.rect.x + w.rect.w <= card.x + card.w && w.rect.y + w.rect.h <= card.y + card.h, "paso {step}: {:?}", w.action);
            }
        }
    }
}
