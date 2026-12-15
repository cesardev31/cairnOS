//! Onboarding de instalación: estado de la interfaz y composición Cairn.
use crate::{
    desktop_render::{TextPainter, TextStyle},
    icon,
    paint::{Canvas, Color, Rect},
};
use cairn_installer::{Account, Disk, GIB, Plan, Reply, Request};
use cairn_theme::colors::{Accent, Rgba, ThemeMode, theme_vars};
const STEPS: [&str; 9] = [
    "Bienvenida",
    "Idioma y región",
    "Apariencia",
    "Disco de destino",
    "Tu cuenta",
    "Conexión",
    "Aplicaciones",
    "Privacidad",
    "Revisar e instalar",
];
#[derive(Clone)]
pub enum Action {
    Next,
    Back,
    Step(usize),
    Dark(bool),
    Accent(usize),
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
        self.widgets.iter().position(|w| {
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
    fn button(&mut self, r: Rect, label: impl Into<String>, action: Action, enabled: bool) {
        self.widgets.push(Widget {
            rect: r,
            label: label.into(),
            action,
            enabled,
            field: false,
        })
    }
    pub fn paint(&mut self, width: u32, height: u32, text: &mut dyn TextPainter) -> Canvas {
        self.widgets.clear();
        let mut c = Canvas::new(width as usize, height as usize);
        let w = width as f32;
        let h = height as f32;
        let side = 218.0;
        let left = side + 36.0;
        let body = w - left - 36.0;
        let accent = Accent::ALL
            .into_iter()
            .find(|a| a.id() == self.account.accent)
            .unwrap_or(Accent::Indigo);
        // El asistente usa siempre el tema oscuro, con superficies opacas. Así
        // no se mezcla con el fondo del escritorio ni con el dock y los colores
        // no cambian según la preferencia de apariencia elegida.
        let theme = theme_vars(ThemeMode::Dark, accent, 0, true);
        let base = solid(Color::hex(0x101226), theme.surface);
        c.fill_rounded(Rect::new(0., 0., w, h), 0., base);
        c.fill_rounded(Rect::new(0., 0., side, h), 0., solid(base, theme.side));
        draw_text(
            text,
            &mut c,
            24.,
            44.,
            "CAIRN OS",
            18.,
            true,
            theme.text.into(),
        );
        draw_text(
            text,
            &mut c,
            24.,
            73.,
            "Tu sistema. Tus reglas.",
            12.,
            false,
            solid(base, theme.muted),
        );
        for (i, label) in STEPS.iter().enumerate() {
            let y = 103. + i as f32 * 39.;
            let r = Rect::new(14., y, side - 28., 34.);
            if i == self.step {
                c.fill_rounded(r, 10., solid(base, theme.accent_soft))
            }
            draw_text(
                text,
                &mut c,
                25.,
                y + 22.,
                &format!("{}  {label}", i + 1),
                12.,
                false,
                if i == self.step {
                    theme.text.into()
                } else {
                    solid(base, theme.muted)
                },
            );
            self.button(
                r,
                "",
                Action::Step(i),
                i <= self.reached && !self.installing && !self.done,
            );
        }
        draw_text(
            text,
            &mut c,
            24.,
            h - 48.,
            "Instalación UEFI",
            12.,
            false,
            solid(base, theme.muted),
        );
        draw_text(
            text,
            &mut c,
            24.,
            h - 28.,
            "Linux · Wayland · Cairn",
            11.,
            false,
            solid(base, theme.muted),
        );
        let title = if self.done {
            "CairnOS está instalado"
        } else if self.installing {
            "Instalando CairnOS"
        } else {
            STEPS[self.step]
        };
        draw_text(text, &mut c, left, 52., title, 27., true, theme.text.into());
        if self.done {
            icon::draw(
                &mut c,
                "Check",
                Rect::new(left, 100., 68., 68.),
                2.,
                theme.accent_text.into(),
            );
            paragraph(
                text,
                &mut c,
                left,
                203.,
                body,
                "Tu cuenta y tus preferencias están guardadas. Apaga el equipo, retira el medio de instalación y arranca desde el disco elegido.",
                theme.text.into(),
            );
            self.button(
                Rect::new(w - 200., h - 62., 164., 40.),
                "Finalizar",
                Action::Finish,
                true,
            );
        } else if self.installing {
            paragraph(
                text,
                &mut c,
                left,
                115.,
                body,
                &self.message,
                theme.text.into(),
            );
            c.fill_rounded(Rect::new(left, 205., body, 12.), 6., solid(base, theme.track));
            c.fill_rounded(
                Rect::new(left, 205., body * self.progress as f32 / 100., 12.),
                6.,
                theme.accent.into(),
            );
            draw_text(
                text,
                &mut c,
                left,
                250.,
                &format!("{} %", self.progress),
                20.,
                true,
                theme.text.into(),
            );
            paragraph(
                text,
                &mut c,
                left,
                298.,
                body,
                "Mantén el equipo encendido hasta que termine la instalación.",
                solid(base, theme.muted),
            );
        } else {
            match self.step {
                0 => {
                    icon::draw(
                        &mut c,
                        "Sparkles",
                        Rect::new(left + body / 2. - 32., 98., 64., 64.),
                        1.6,
                        theme.accent_text.into(),
                    );
                    draw_text(
                        text,
                        &mut c,
                        left,
                        211.,
                        "Bienvenido a Cairn",
                        32.,
                        true,
                        theme.text.into(),
                    );
                    paragraph(
                        text,
                        &mut c,
                        left,
                        250.,
                        body,
                        "Un escritorio propio, construido sobre Linux. Te ayudaremos a elegir el disco, crear tu cuenta y preparar tu sistema.",
                        solid(base, theme.muted),
                    );
                    paragraph(
                        text,
                        &mut c,
                        left,
                        339.,
                        body,
                        "Puedes explorar los pasos sin cambiar ningún disco. La instalación solo comienza después de revisar y confirmar el destino.",
                        theme.text.into(),
                    );
                }
                1 => {
                    paragraph(
                        text,
                        &mut c,
                        left,
                        112.,
                        body,
                        "Español · Colombia · UTF-8. La imagen incluye este idioma. Elige la distribución que tiene tu teclado.",
                        solid(base, theme.muted),
                    );
                    for (i, (k, label)) in [
                        ("latam", "Latinoamericano"),
                        ("es", "Español"),
                        ("us", "Inglés de EE. UU."),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        self.button(
                            Rect::new(left, 202. + i as f32 * 52., body.min(380.), 42.),
                            format!(
                                "{} {label}",
                                if self.account.keyboard == k { "" } else { "" }
                            ),
                            Action::Keyboard(k),
                            true,
                        )
                    }
                }
                2 => {
                    paragraph(
                        text,
                        &mut c,
                        left,
                        107.,
                        body,
                        "Estas preferencias se aplicarán a tu escritorio instalado.",
                        solid(base, theme.muted),
                    );
                    self.button(
                        Rect::new(left, 153., 180., 42.),
                        if self.account.dark {
                            "Oscuro"
                        } else {
                            "Oscuro"
                        },
                        Action::Dark(true),
                        true,
                    );
                    self.button(
                        Rect::new(left + 194., 153., 180., 42.),
                        if !self.account.dark { "Claro" } else { "Claro" },
                        Action::Dark(false),
                        true,
                    );
                    for (i, a) in Accent::ALL.into_iter().enumerate() {
                        self.button(
                            Rect::new(
                                left + (i % 3) as f32 * 145.,
                                218. + (i / 3) as f32 * 51.,
                                135.,
                                40.,
                            ),
                            format!(
                                "{} {}",
                                if self.account.accent == a.id() {
                                    ""
                                } else {
                                    ""
                                },
                                a.id()
                            ),
                            Action::Accent(i),
                            true,
                        )
                    }
                    self.button(
                        Rect::new(left, 339., body.min(420.), 42.),
                        format!(
                            "{} Reducir movimiento",
                            if self.account.reduced_motion { "" } else { "" }
                        ),
                        Action::Motion,
                        true,
                    );
                }
                3 => {
                    paragraph(
                        text,
                        &mut c,
                        left,
                        100.,
                        body,
                        "Elige dónde instalar CairnOS. Se borrarán todas las particiones de ese disco. El disco que estás usando aparece bloqueado.",
                        solid(base, theme.muted),
                    );
                    for row in 0..2 {
                        let i = self.disk_page * 2 + row;
                        if i >= self.disks.len() {
                            break;
                        }
                        let d = self.disks[i].clone();
                        let label = format!(
                            "{} {} · {:.1} GiB{}",
                            if self.selected == Some(i) { "" } else { "" },
                            d.name,
                            d.bytes as f64 / GIB as f64,
                            if d.blocked.is_some() {
                                " · en uso"
                            } else {
                                ""
                            }
                        );
                        self.button(
                            Rect::new(left, 171. + row as f32 * 48., body, 41.),
                            label,
                            Action::Disk(i),
                            d.blocked.is_none(),
                        );
                    }
                    if self.disks.len() > 2 {
                        self.button(
                            Rect::new(left, 274., 110., 30.),
                            "Anterior",
                            Action::DiskPage(-1),
                            self.disk_page > 0,
                        );
                        self.button(
                            Rect::new(left + 122., 274., 110., 30.),
                            "Más discos",
                            Action::DiskPage(1),
                            (self.disk_page + 1) * 2 < self.disks.len(),
                        );
                    }
                    self.button(
                        Rect::new(left, 325., (body - 12.) / 2., 38.),
                        if !self.advanced {
                            "Sencillo"
                        } else {
                            "Sencillo"
                        },
                        Action::Advanced(false),
                        true,
                    );
                    self.button(
                        Rect::new(left + (body + 12.) / 2., 325., (body - 12.) / 2., 38.),
                        if self.advanced {
                            "Avanzado"
                        } else {
                            "Avanzado"
                        },
                        Action::Advanced(true),
                        true,
                    );
                    if self.advanced {
                        self.button(
                            Rect::new(left, 378., 148., 36.),
                            format!("EFI: {} MiB", self.esp),
                            Action::Esp,
                            true,
                        );
                        self.button(
                            Rect::new(left + 160., 378., 44., 36.),
                            "−",
                            Action::Root(-1),
                            true,
                        );
                        self.button(
                            Rect::new(left + 310., 378., 44., 36.),
                            "+",
                            Action::Root(1),
                            true,
                        );
                        draw_text(
                            text,
                            &mut c,
                            left + 216.,
                            401.,
                            &if self.root == 0 {
                                "Todo el resto".into()
                            } else {
                                format!("/ {} GiB", self.root)
                            },
                            12.,
                            false,
                            theme.text.into(),
                        );
                        paragraph(
                            text,
                            &mut c,
                            left,
                            444.,
                            body,
                            "GPT nuevo · EFI FAT32 · / ext4 · sin swap. Cambia tamaños; 0 usa el espacio restante. No se conservan particiones anteriores.",
                            solid(base, theme.muted),
                        );
                    } else {
                        paragraph(
                            text,
                            &mut c,
                            left,
                            391.,
                            body,
                            "Usar el disco completo: EFI de 512 MiB y el espacio restante para CairnOS (ext4). Mínimo: 8 GiB para el sistema.",
                            theme.text.into(),
                        );
                    }
                    self.button(
                        Rect::new(w - 151., 63., 115., 30.),
                        "Actualizar",
                        Action::Refresh,
                        true,
                    );
                }
                4 => {
                    paragraph(
                        text,
                        &mut c,
                        left,
                        103.,
                        body,
                        "Crea tu cuenta personal. Root quedará bloqueado. La contraseña necesita al menos 12 caracteres.",
                        solid(base, theme.muted),
                    );
                    for (i, label) in [
                        "Tu nombre",
                        "Nombre de usuario",
                        "Contraseña",
                        "Repite la contraseña",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let y = 177. + i as f32 * 76.;
                        draw_text(text, &mut c, left, y, label, 12., false, solid(base, theme.muted));
                        let value = if i >= 2 {
                            "•".repeat(self.fields[i].chars().count())
                        } else {
                            self.fields[i].clone()
                        };
                        self.widgets.push(Widget {
                            rect: Rect::new(left, y + 10., body.min(500.), 42.),
                            label: value,
                            action: Action::Field(i),
                            enabled: true,
                            field: true,
                        });
                    }
                }
                5 => {
                    paragraph(
                        text,
                        &mut c,
                        left,
                        112.,
                        body,
                        "Puedes instalar sin conexión. El sistema y las aplicaciones incluidas ya están en este medio.",
                        theme.text.into(),
                    );
                    let mut y = 198.;
                    if let Ok(net) = std::fs::read_dir("/sys/class/net") {
                        for entry in net.flatten() {
                            let name = entry.file_name().to_string_lossy().to_string();
                            if name == "lo" {
                                continue;
                            }
                            let state = std::fs::read_to_string(entry.path().join("operstate"))
                                .unwrap_or_default();
                            draw_text(
                                text,
                                &mut c,
                                left,
                                y,
                                &format!(
                                    "{} · {}",
                                    name,
                                    if state.trim() == "up" {
                                        "conectada"
                                    } else {
                                        "sin conexión"
                                    }
                                ),
                                16.,
                                false,
                                theme.text.into(),
                            );
                            y += 44.;
                        }
                    }
                    paragraph(
                        text,
                        &mut c,
                        left,
                        337.,
                        body,
                        "La selección de redes Wi-Fi desde este asistente todavía no está disponible. Puedes continuar sin conexión.",
                        solid(base, theme.muted),
                    );
                }
                6 => {
                    paragraph(
                        text,
                        &mut c,
                        left,
                        112.,
                        body,
                        "Se instalarán las aplicaciones incluidas en la imagen. No necesitas descargarlas ahora.",
                        solid(base, theme.muted),
                    );
                    for (i, (icon_name, label)) in [
                        ("Folder", "Archivos · Thunar"),
                        ("Terminal", "Terminal · foot"),
                        ("Globe", "Navegador · Brave"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let y = 198. + i as f32 * 68.;
                        icon::draw(
                            &mut c,
                            icon_name,
                            Rect::new(left, y - 22., 28., 28.),
                            1.7,
                            theme.accent_text.into(),
                        );
                        draw_text(
                            text,
                            &mut c,
                            left + 48.,
                            y,
                            label,
                            17.,
                            false,
                            theme.text.into(),
                        );
                    }
                    paragraph(
                        text,
                        &mut c,
                        left,
                        434.,
                        body,
                        "El resto de aplicaciones del escritorio se integrará en próximas actualizaciones.",
                        solid(base, theme.muted),
                    );
                }
                7 => {
                    paragraph(
                        text,
                        &mut c,
                        left,
                        112.,
                        body,
                        "Tu cuenta se usará sin privilegios de administrador. Root queda bloqueado y el navegador utiliza su aislamiento de procesos.",
                        theme.text.into(),
                    );
                    paragraph(
                        text,
                        &mut c,
                        left,
                        232.,
                        body,
                        "El asistente no envía tus preferencias ni tu contraseña a Internet. La contraseña se guarda como un hash con sal; nunca como texto.",
                        solid(base, theme.muted),
                    );
                    paragraph(
                        text,
                        &mut c,
                        left,
                        352.,
                        body,
                        "Las aplicaciones mantienen sus propios ajustes de privacidad. Puedes revisarlos después de instalar.",
                        solid(base, theme.muted),
                    );
                }
                8 => {
                    if let Some(p) = &self.plan {
                        let lines = [
                            format!(
                                "Destino: {} · {:.1} GiB",
                                p.path,
                                p.disk_bytes as f64 / GIB as f64
                            ),
                            format!("EFI /boot: {} MiB · FAT32", p.esp_mib),
                            format!(
                                "Sistema /: {:.2} GiB · ext4",
                                p.root_sectors as f64 * 512. / GIB as f64
                            ),
                            format!(
                                "Cuenta: {} · teclado {}",
                                self.account.username, self.account.keyboard
                            ),
                            format!(
                                "Aspecto: {} · {}",
                                if self.account.dark { "oscuro" } else { "claro" },
                                self.account.accent
                            ),
                        ];
                        for (i, line) in lines.iter().enumerate() {
                            draw_text(
                                text,
                                &mut c,
                                left,
                                116. + i as f32 * 44.,
                                line,
                                15.,
                                false,
                                theme.text.into(),
                            );
                        }
                        let free = p.disk_bytes - (p.root_start + p.root_sectors) * 512;
                        if free > 2 * 1024 * 1024 {
                            draw_text(
                                text,
                                &mut c,
                                left,
                                349.,
                                &format!("Sin asignar: {:.2} GiB", free as f64 / GIB as f64),
                                13.,
                                false,
                                solid(base, theme.muted),
                            )
                        }
                    }
                    paragraph(
                        text,
                        &mut c,
                        left,
                        382.,
                        body,
                        "Se eliminarán todos los datos y particiones del disco de destino. Esta acción no se puede deshacer.",
                        Color::hex(0xf6aa8b),
                    );
                    self.button(
                        Rect::new(left, 462., body, 42.),
                        format!(
                            "{} Confirmo que se borrará el disco elegido",
                            if self.accepted { "" } else { "" }
                        ),
                        Action::Confirm,
                        true,
                    );
                }
                _ => {}
            }
            if self.step > 0 {
                self.button(
                    Rect::new(left, h - 62., 116., 40.),
                    "Atrás",
                    Action::Back,
                    true,
                )
            }
            self.button(
                Rect::new(w - 228., h - 62., 192., 40.),
                if self.step == 8 {
                    "Instalar CairnOS"
                } else if self.step == 0 {
                    "Comenzar →"
                } else {
                    "Continuar →"
                },
                if self.step == 8 {
                    Action::Install
                } else {
                    Action::Next
                },
                (self.step != 8 || self.accepted) && (self.step != 3 || self.selected.is_some()),
            );
        }
        if !self.error.is_empty() {
            paragraph(
                text,
                &mut c,
                left,
                h - 111.,
                body,
                &self.error,
                Color::hex(0xf4a68a),
            );
        }
        for (i, widget) in self.widgets.iter().enumerate() {
            if widget.label.is_empty() {
                continue;
            }
            let r = widget.rect;
            let selected = match widget.action {
                Action::Dark(v) => self.account.dark == v,
                Action::Advanced(v) => self.advanced == v,
                Action::Accent(n) => self.account.accent == Accent::ALL[n].id(),
                Action::Keyboard(k) => self.account.keyboard == k,
                Action::Motion => self.account.reduced_motion,
                Action::Disk(n) => self.selected == Some(n),
                Action::Confirm => self.accepted,
                _ => false,
            };
            c.fill_rounded(
                r,
                9.,
                if !widget.enabled {
                    solid(base, theme.track)
                } else if widget.field {
                    solid(base, theme.card)
                } else if matches!(
                    widget.action,
                    Action::Next | Action::Install | Action::Finish
                ) {
                    theme.accent.into()
                } else if selected {
                    solid(base, theme.accent_soft)
                } else if self.hover == Some(i) {
                    solid(base, theme.card_hover)
                } else {
                    solid(base, theme.card)
                },
            );
            c.stroke_rounded(
                r,
                9.,
                if self.focus == Some(i) || selected {
                    2.
                } else {
                    1.
                },
                if self.focus == Some(i) || selected {
                    theme.accent_text.into()
                } else {
                    solid(base, theme.edge)
                },
            );
            let color = if widget.enabled
                && matches!(
                    widget.action,
                    Action::Next | Action::Install | Action::Finish
                ) {
                Color::WHITE
            } else if widget.enabled {
                theme.text.into()
            } else {
                solid(base, theme.muted)
            };
            let style = TextStyle {
                size_px: 13.,
                weight: 500.,
                display: false,
                color,
            };
            let mut label = widget.label.clone();
            while text.measure(&label, style) > r.w - 22. && !label.is_empty() {
                label.pop();
            }
            text.draw(&mut c, r.x + 11., r.y + r.h / 2. + 5., &label, style);
            if selected {
                icon::draw(
                    &mut c,
                    "Check",
                    Rect::new(r.x + r.w - 27., r.y + (r.h - 18.) / 2., 18., 18.),
                    2.,
                    theme.accent_text.into(),
                );
            }
        }
        c
    }
}
/// Mezcla un token translúcido sobre una base opaca y devuelve un color
/// sólido: el asistente no muestra el fondo a través de sus superficies.
fn solid(base: Color, tint: Rgba) -> Color {
    let a = tint.a.clamp(0.0, 1.0);
    let channel = |t: u8, b: f32| (t as f32 / 255.0) * a + b * (1.0 - a);
    Color::new(
        channel(tint.r, base.r),
        channel(tint.g, base.g),
        channel(tint.b, base.b),
        1.0,
    )
}
fn draw_text(
    text: &mut dyn TextPainter,
    c: &mut Canvas,
    x: f32,
    y: f32,
    s: &str,
    size: f32,
    display: bool,
    color: Color,
) {
    text.draw(
        c,
        x,
        y,
        s,
        TextStyle {
            size_px: size,
            weight: if display { 700. } else { 400. },
            display,
            color,
        },
    );
}
fn paragraph(
    text: &mut dyn TextPainter,
    c: &mut Canvas,
    x: f32,
    mut y: f32,
    width: f32,
    s: &str,
    color: Color,
) {
    let style = TextStyle {
        size_px: 14.,
        weight: 400.,
        display: false,
        color,
    };
    let mut line = String::new();
    for word in s.split_whitespace() {
        let next = if line.is_empty() {
            word.into()
        } else {
            format!("{line} {word}")
        };
        if text.measure(&next, style) > width && !line.is_empty() {
            text.draw(c, x, y, &line, style);
            y += 23.;
            line = word.into()
        } else {
            line = next
        }
    }
    text.draw(c, x, y, &line, style);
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
}
