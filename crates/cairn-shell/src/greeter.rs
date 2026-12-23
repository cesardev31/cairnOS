//! Pantalla de inicio de sesión: estado, disposición y dibujo en CPU.
//!
//! No conoce Wayland ni credenciales: recibe teclas y clics, y entrega la
//! petición de autenticación a quien la aloja (`greeter_wayland`), que la pasa
//! al proceso privilegiado `cairn-login`. Las animaciones dependen solo del
//! tiempo transcurrido, así que la misma escena se puede componer en una
//! captura de referencia.
use crate::i18n::{tr, trf};
use crate::desktop_render::{self, TextPainter, TextStyle};
use crate::paint::{Canvas, Color, Rect, Shadow};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub display: String,
}

/// Cuentas que pueden entrar: uid 1000-59999 con un shell de `/etc/shells`.
pub fn users(passwd: &str, shells: &str) -> Vec<User> {
    let shells: Vec<&str> = shells.lines().map(str::trim).filter(|l| l.starts_with('/')).collect();
    passwd
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(':').collect();
            let uid: u32 = f.get(2)?.parse().ok()?;
            if f.len() != 7 || !(1000..60000).contains(&uid) || !shells.contains(&f[6]) {
                return None;
            }
            let display = f[4].split(',').next().unwrap_or("").trim();
            Some(User {
                name: f[0].to_owned(),
                display: if display.is_empty() { f[0].to_owned() } else { display.to_owned() },
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Idle,
    Checking { since: f32 },
    Failed { at: f32 },
    Success { at: f32 },
    PowerOff { at: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Field,
    Submit,
    Power,
    User(usize),
}

/// Lo que el anfitrión debe hacer tras una entrada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Authenticate { user: String, password: String },
    PowerOff,
}

pub struct Layout {
    pub clock_baseline: f32,
    pub avatar: (f32, f32, f32),
    pub name_baseline: f32,
    pub field: Rect,
    pub submit: (f32, f32, f32),
    pub power: (f32, f32, f32),
    pub users: Vec<(f32, f32, f32)>,
}

pub fn layout(w: f32, h: f32, user_count: usize) -> Layout {
    let cx = w * 0.5;
    let scale = (h / 900.0).clamp(0.75, 1.6);
    let center = h * 0.56;
    let avatar_r = 46.0 * scale;
    let field_w = 300.0 * scale;
    let field_h = 46.0 * scale;
    let field_y = center + avatar_r + 62.0 * scale;
    let small = 20.0 * scale;
    let gap = 56.0 * scale;
    let others = if user_count > 1 { user_count } else { 0 };
    let row_w = gap * others.saturating_sub(1) as f32;
    Layout {
        clock_baseline: h * 0.25,
        avatar: (cx, center, avatar_r),
        name_baseline: center + avatar_r + 36.0 * scale,
        field: Rect::new(cx - field_w * 0.5, field_y, field_w, field_h),
        submit: (cx + field_w * 0.5 - field_h * 0.5, field_y + field_h * 0.5, field_h * 0.5 - 5.0 * scale),
        power: (w - 44.0 * scale, h - 44.0 * scale, 20.0 * scale),
        users: (0..others)
            .map(|i| (cx - row_w * 0.5 + gap * i as f32, field_y + field_h + 64.0 * scale, small))
            .collect(),
    }
}

pub struct Greeter {
    pub users: Vec<User>,
    pub(crate) portraits: std::collections::HashMap<String, Canvas>,
    pub selected: usize,
    pub password: String,
    /// Momento en que apareció cada punto de la contraseña.
    dots: Vec<f32>,
    pub phase: Phase,
    pub caps_lock: bool,
    pub hover: Option<Hit>,
    pub clock: (String, String),
    pub host: String,
    pub keyboard: String,
    /// Momento del último cambio de cuenta (transición del avatar).
    switched: f32,
    background: Option<Canvas>,
    /// Pantalla de bloqueo de una sesión abierta: sin apagado ni otras cuentas.
    pub locked: bool,
    /// Aviso bajo el campo (p. ej. que no se pudo comprobar la contraseña).
    pub notice: Option<String>,
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Resorte con rebote amortiguado: 0 → 1 con un leve sobrepaso.
fn spring(t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    1.0 - (-7.0 * t).exp() * (12.0 * t).cos()
}

impl Greeter {
    pub fn new(users: Vec<User>, host: String, keyboard: String) -> Self {
        Self {
            users,
            portraits: Default::default(),
            selected: 0,
            password: String::new(),
            dots: Vec::new(),
            phase: Phase::Idle,
            caps_lock: false,
            hover: None,
            clock: (String::new(), String::new()),
            host,
            keyboard,
            switched: -10.0,
            background: None,
            locked: false,
            notice: None,
        }
    }

    pub fn add_portrait(&mut self, name: String, photo: Canvas) {
        self.portraits.insert(name, photo);
    }

    /// Para quien guarda la contraseña fuera (el bloqueo del compositor):
    /// muestra `count` puntos ya asentados sin conocer el texto.
    pub fn show_typed(&mut self, count: usize) {
        self.clear();
        self.password = "•".repeat(count.min(128));
        self.dots = vec![-100.0; count.min(128)];
    }

    fn busy(&self) -> bool {
        matches!(self.phase, Phase::Checking { .. } | Phase::Success { .. } | Phase::PowerOff { .. })
    }

    pub fn input(&mut self, text: &str, now: f32) {
        if self.busy() {
            return;
        }
        if let Phase::Failed { .. } = self.phase {
            self.phase = Phase::Idle;
        }
        for ch in text.chars().filter(|c| !c.is_control()) {
            if self.password.chars().count() < 128 {
                self.password.push(ch);
                self.dots.push(now);
            }
        }
    }

    pub fn backspace(&mut self) {
        if !self.busy() {
            self.password.pop();
            self.dots.pop();
        }
    }

    pub fn clear(&mut self) {
        // Sobrescribe la contraseña antes de soltar la memoria.
        let mut bytes = std::mem::take(&mut self.password).into_bytes();
        bytes.fill(0);
        self.dots.clear();
    }

    pub fn select(&mut self, index: usize, now: f32) {
        if !self.busy() && index < self.users.len() && index != self.selected {
            self.selected = index;
            self.switched = now;
            self.clear();
            self.phase = Phase::Idle;
        }
    }

    pub fn cycle(&mut self, step: isize, now: f32) {
        let n = self.users.len() as isize;
        if n > 1 {
            self.select((self.selected as isize + step).rem_euclid(n) as usize, now);
        }
    }

    pub fn submit(&mut self, now: f32) -> Option<Request> {
        if self.busy() || self.password.is_empty() {
            return None;
        }
        let user = self.users.get(self.selected)?.name.clone();
        self.phase = Phase::Checking { since: now };
        let password = std::mem::take(&mut self.password);
        self.dots.truncate(password.chars().count());
        Some(Request::Authenticate { user, password })
    }

    pub fn power_off(&mut self, now: f32) -> Option<Request> {
        if self.busy() {
            return None;
        }
        self.clear();
        self.phase = Phase::PowerOff { at: now };
        Some(Request::PowerOff)
    }

    /// Respuesta del proceso privilegiado.
    pub fn verdict(&mut self, ok: bool, now: f32) {
        if ok {
            self.phase = Phase::Success { at: now };
        } else {
            self.phase = Phase::Failed { at: now };
            self.dots.clear();
        }
    }

    pub fn click(&mut self, hit: Option<Hit>, now: f32) -> Option<Request> {
        match hit? {
            Hit::Submit => self.submit(now),
            Hit::Power => self.power_off(now),
            Hit::User(i) => {
                self.select(i, now);
                None
            }
            Hit::Field => None,
        }
    }

    pub fn hit(&self, w: f32, h: f32, x: f32, y: f32) -> Option<Hit> {
        let l = layout(w, h, self.users.len());
        let inside = |(cx, cy, r): (f32, f32, f32)| (x - cx).hypot(y - cy) <= r + 4.0;
        if inside(l.power) {
            return Some(Hit::Power);
        }
        if inside(l.submit) {
            return Some(Hit::Submit);
        }
        if let Some(i) = l.users.iter().position(|&u| inside(u)) {
            return Some(Hit::User(i));
        }
        let f = l.field;
        (x >= f.x && x <= f.x + f.w && y >= f.y && y <= f.y + f.h).then_some(Hit::Field)
    }

    /// Hay movimiento en pantalla: el anfitrión debe pedir otro cuadro.
    pub fn animating(&self, now: f32) -> bool {
        now < 1.6
            || now - self.switched < 0.8
            || self.dots.last().is_some_and(|&t| now - t < 0.5)
            || matches!(self.phase, Phase::Checking { .. } | Phase::Success { .. } | Phase::PowerOff { .. })
            || matches!(self.phase, Phase::Failed { at } if now - at < 1.0)
    }

    /// La pantalla terminó su salida tras autenticar o pedir el apagado.
    pub fn finished(&self, now: f32) -> bool {
        matches!(self.phase, Phase::Success { at } | Phase::PowerOff { at } if now - at > 0.9)
    }

    fn background(&mut self, w: usize, h: usize) -> &Canvas {
        if self.background.as_ref().is_none_or(|b| b.width != w || b.height != h) {
            self.background = Some(blurred_wallpaper(w, h));
        }
        self.background.as_ref().unwrap()
    }

    pub fn paint(&mut self, canvas: &mut Canvas, text: &mut dyn TextPainter, now: f32) {
        let (w, h) = (canvas.width as f32, canvas.height as f32);
        let background = self.background(canvas.width, canvas.height).clone();
        canvas.data.copy_from_slice(&background.data);
        let l = layout(w, h, self.users.len());
        let scale = (h / 900.0).clamp(0.75, 1.6);
        let intro = ease_out(now / 1.1);
        let exit = match self.phase {
            Phase::Success { at } | Phase::PowerOff { at } => ease_out((now - at) / 0.8),
            _ => 0.0,
        };
        let alpha = intro * (1.0 - exit);
        // Luz fija detrás de la tarjeta: hacerla respirar cambiaba una zona
        // enorme en cada cuadro y con render por software costaba cientos de ms.
        let accent = Color::hex(0x8f93ff);
        canvas.radial_glow(l.avatar.0, l.avatar.1, 420.0 * scale, accent,
            &[(0.0, 0.185 * alpha), (0.6, 0.05 * alpha), (1.0, 0.0)]);

        // Reloj.
        let rise = (1.0 - intro) * 24.0 * scale + exit * -30.0 * scale;
        let clock = TextStyle { size_px: 104.0 * scale, weight: 250.0, display: true, color: Color::WHITE.with_alpha(0.94 * alpha) };
        let cw = text.measure(&self.clock.0, clock);
        text.draw(canvas, w * 0.5 - cw * 0.5, l.clock_baseline + rise, &self.clock.0, clock);
        let date = TextStyle { size_px: 21.0 * scale, weight: 460.0, display: false, color: Color::hex(0xdfe1ff).with_alpha(0.78 * alpha) };
        let dw = text.measure(&self.clock.1, date);
        text.draw(canvas, w * 0.5 - dw * 0.5, l.clock_baseline + 42.0 * scale + rise, &self.clock.1, date);

        // Cuenta seleccionada.
        let Some(user) = self.users.get(self.selected).cloned() else {
            let note = TextStyle { size_px: 18.0 * scale, weight: 460.0, display: false, color: Color::WHITE.with_alpha(0.8 * alpha) };
            let message = tr("No hay cuentas para iniciar sesión");
            let mw = text.measure(message, note);
            text.draw(canvas, w * 0.5 - mw * 0.5, l.avatar.1, message, note);
            return;
        };
        let card_in = ease_out((now - 0.15) / 0.9) * (1.0 - exit);
        let pop = spring((now - self.switched) * 1.4).min(1.2);
        let lift = (1.0 - card_in) * 34.0 * scale - exit * 18.0 * scale;
        let (ax, ay, ar) = (l.avatar.0, l.avatar.1 + lift, l.avatar.2 * if now - self.switched < 0.8 { 0.86 + 0.14 * pop } else { 1.0 });
        let success_glow = match self.phase {
            Phase::Success { at } => ease_out((now - at) / 0.4),
            _ => 0.0,
        };
        canvas.radial_glow(ax, ay, ar * 2.4, accent.mix(Color::hex(0x7ee0a1), 1.0 - success_glow),
            &[(0.0, 0.5 * card_in), (0.45, 0.18 * card_in), (1.0, 0.0)]);
        // Anillo que gira mientras se verifica la contraseña.
        let ring = match self.phase {
            Phase::Checking { since } => Some(now - since),
            _ => None,
        };
        canvas.fill_circle(ax, ay, ar + 6.0 * scale, Color::WHITE.with_alpha(0.10 * card_in));
        if let Some(t) = ring {
            let start = t * 5.0;
            for i in 0..48 {
                let p = i as f32 / 48.0;
                let angle = start + p * std::f32::consts::PI * 1.3;
                let r = ar + 4.0 * scale;
                canvas.fill_circle(ax + angle.cos() * r, ay + angle.sin() * r, 2.4 * scale,
                    Color::WHITE.with_alpha(p * 0.95 * card_in));
            }
        }
        draw_avatar(canvas, text, ax, ay, ar, &user, self.portraits.get(&user.name), card_in);
        let name = TextStyle { size_px: 24.0 * scale, weight: 560.0, display: true, color: Color::WHITE.with_alpha(0.96 * card_in) };
        let nw = text.measure(&user.display, name);
        text.draw(canvas, w * 0.5 - nw * 0.5, l.name_baseline + lift, &user.display, name);

        // Campo de contraseña: cápsula de vidrio que tiembla si falla.
        let shake = match self.phase {
            Phase::Failed { at } => {
                let t = now - at;
                (t * 46.0).sin() * (-t * 7.0).exp() * 16.0 * scale
            }
            _ => 0.0,
        };
        let field_in = ease_out((now - 0.3) / 0.9) * (1.0 - exit);
        let mut f = l.field;
        f.x += shake;
        f.y += lift + (1.0 - field_in) * 16.0 * scale;
        let radius = f.h * 0.5;
        canvas.drop_shadow(f, radius, Shadow { offset_x: 0.0, offset_y: 10.0 * scale, blur: 30.0 * scale, spread: 0.0, color: Color::hex(0x05061a).with_alpha(0.35 * field_in) });
        let failed = matches!(self.phase, Phase::Failed { .. });
        let focused = self.hover == Some(Hit::Field) || !self.password.is_empty();
        canvas.fill_rounded(f, radius, Color::WHITE.with_alpha((if focused { 0.17 } else { 0.12 }) * field_in));
        canvas.inset_highlight(f, radius, Color::WHITE.with_alpha(0.32 * field_in));
        let border = if failed { Color::hex(0xff8a8a).with_alpha(0.85 * field_in) } else { Color::WHITE.with_alpha((if focused { 0.34 } else { 0.18 }) * field_in) };
        canvas.stroke_rounded(f, radius, 1.2 * scale, border);
        let pad = 22.0 * scale;
        let mid = f.y + f.h * 0.5;
        let dots = self.dots.len();
        if dots == 0 && !matches!(self.phase, Phase::Checking { .. }) {
            let hint = if failed { tr("Contraseña incorrecta") } else { tr("Contraseña") };
            let style = TextStyle { size_px: 16.0 * scale, weight: 440.0, display: false,
                color: if failed { Color::hex(0xffb4b4).with_alpha(0.95 * field_in) } else { Color::WHITE.with_alpha(0.5 * field_in) } };
            text.draw(canvas, f.x + pad, mid + 5.5 * scale, hint, style);
            // Cursor que parpadea suave.
            let blink = 0.5 + 0.5 * (now * 3.4).cos();
            if !failed {
                canvas.fill_rounded(Rect::new(f.x + pad - 7.0 * scale, mid - 10.0 * scale, 2.0 * scale, 20.0 * scale), scale,
                    Color::WHITE.with_alpha(0.75 * blink * field_in));
            }
        } else {
            let step = 15.0 * scale;
            let room = f.w - pad * 2.0 - f.h;
            let visible = ((room / step) as usize).max(1);
            let first = dots.saturating_sub(visible);
            for (i, &born) in self.dots[first..].iter().enumerate() {
                let x = f.x + pad + 4.0 * scale + i as f32 * step;
                let wave = match self.phase {
                    Phase::Checking { since } => ((now - since) * 9.0 - i as f32 * 0.6).sin().max(0.0) * 5.0 * scale,
                    _ => 0.0,
                };
                let grow = spring((now - born) * 1.8).clamp(0.0, 1.25);
                canvas.fill_circle(x, mid - wave, 4.6 * scale * grow, Color::WHITE.with_alpha(0.95 * field_in));
            }
        }
        // Botón para entrar.
        let (bx, by, br) = (l.submit.0 + shake, l.submit.1 + f.y - l.field.y, l.submit.2);
        let ready = !self.password.is_empty();
        let hot = self.hover == Some(Hit::Submit);
        let fill = if ready { Color::hex(0xb8bcff).mix(Color::hex(0x8f93ff), if hot { 0.2 } else { 0.6 }) } else { Color::WHITE.with_alpha(0.14) };
        canvas.fill_circle(bx, by, br * if hot && ready { 1.06 } else { 1.0 }, fill.with_alpha(fill.a * field_in));
        crate::icon::draw(canvas, "ArrowRight", Rect::new(bx - br * 0.6, by - br * 0.6, br * 1.2, br * 1.2), 2.2 * scale,
            (if ready { Color::hex(0x14163a) } else { Color::WHITE.with_alpha(0.55) }).with_alpha(field_in));

        // Aviso de mayúsculas.
        let notice = self.notice.as_deref().or((self.caps_lock && !matches!(self.phase, Phase::Success { .. })).then_some("Bloq Mayús activado"));
        if let Some(message) = notice.map(tr) {
            let style = TextStyle { size_px: 14.0 * scale, weight: 500.0, display: false, color: Color::hex(0xffd59a).with_alpha(0.9 * field_in) };
            let mw = text.measure(message, style);
            text.draw(canvas, w * 0.5 - mw * 0.5, f.y + f.h + 26.0 * scale, message, style);
        }

        // Otras cuentas.
        for (i, &(ux, uy, ur)) in l.users.iter().enumerate() {
            let appear = ease_out((now - 0.5 - i as f32 * 0.07) / 0.7) * (1.0 - exit);
            let chosen = i == self.selected;
            let hot = self.hover == Some(Hit::User(i));
            let r = ur * if hot { 1.12 } else { 1.0 };
            if chosen {
                canvas.fill_circle(ux, uy, r + 3.0 * scale, Color::WHITE.with_alpha(0.6 * appear));
            }
            draw_avatar(canvas, text, ux, uy + (1.0 - appear) * 10.0 * scale, r, &self.users[i], self.portraits.get(&self.users[i].name), appear * if chosen || hot { 1.0 } else { 0.7 });
        }

        // Pie: equipo y teclado a la izquierda, apagado a la derecha.
        let foot = TextStyle { size_px: 14.0 * scale, weight: 480.0, display: false, color: Color::WHITE.with_alpha(0.62 * alpha) };
        let mark = Rect::new(28.0 * scale, h - 58.0 * scale, 28.0 * scale, 28.0 * scale);
        crate::topbar::draw_cairn_mark(canvas, mark, alpha);
        let label = if self.locked { trf("{}  ·  Sesión bloqueada", &[&self.host]) } else { trf("{}  ·  Teclado {}", &[&self.host, &self.keyboard]) };
        text.draw(canvas, mark.x + mark.w + 12.0 * scale, h - 39.0 * scale, &label, foot);
        if self.locked { return; }
        let (px, py, pr) = l.power;
        let hot = self.hover == Some(Hit::Power);
        canvas.fill_circle(px, py, pr * if hot { 1.08 } else { 1.0 }, Color::WHITE.with_alpha((if hot { 0.22 } else { 0.12 }) * alpha));
        draw_power(canvas, px, py, pr * 0.46, 1.9 * scale, Color::WHITE.with_alpha(0.86 * alpha));

        // Fundido final hacia el escritorio o el apagado.
        if exit > 0.0 {
            let veil = Color::hex(0x05061a).with_alpha(exit);
            canvas.fill_rect_vgradient(Rect::new(0.0, 0.0, w, h), &[(0.0, veil), (1.0, veil)]);
            if let Phase::Success { .. } = self.phase {
                let style = TextStyle { size_px: 26.0 * scale, weight: 400.0, display: true, color: Color::WHITE.with_alpha(0.9 * (exit * 2.0).min(1.0) * (1.0 - ((exit - 0.7) / 0.3).clamp(0.0, 1.0))) };
                let message = trf("Hola, {}", &[&user.display]);
                let mw = text.measure(&message, style);
                text.draw(canvas, w * 0.5 - mw * 0.5, h * 0.5, &message, style);
            }
        }
    }
}

fn draw_avatar(canvas: &mut Canvas, text: &mut dyn TextPainter, cx: f32, cy: f32, r: f32, user: &User, portrait: Option<&Canvas>, alpha: f32) {
    let hue = desktop_render::app_hue(&user.name);
    let top = Color::hex(0xd9dbff).mix(hue, 0.35);
    let bottom = Color::hex(0x4b4fc9).mix(hue, 0.45);
    let disc = Rect::new(cx - r, cy - r, r * 2.0, r * 2.0);
    canvas.fill_rounded_with(disc, r, |t| top.mix(bottom, 1.0 - t * t).with_alpha(alpha));
    if let Some(photo) = portrait {
        canvas.draw_canvas_scaled(photo, disc, alpha);
        canvas.stroke_rounded(disc, r, (r * 0.025).max(1.), Color::WHITE.with_alpha(0.38 * alpha));
        return;
    }
    // Brillo especular arriba y aro de vidrio.
    canvas.radial_glow(cx - r * 0.3, cy - r * 0.55, r * 0.8, Color::WHITE, &[(0.0, 0.28 * alpha), (1.0, 0.0)]);
    canvas.stroke_rounded(disc, r, (r * 0.04).max(1.0), Color::WHITE.with_alpha(0.38 * alpha));
    let initial: String = user.display.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let style = TextStyle { size_px: r * 0.95, weight: 560.0, display: true, color: Color::WHITE.with_alpha(0.97 * alpha) };
    let iw = text.measure(&initial, style);
    text.draw(canvas, cx - iw * 0.5, cy + r * 0.34, &initial, style);
}

/// Símbolo de apagado: arco abierto arriba y trazo vertical.
fn draw_power(canvas: &mut Canvas, cx: f32, cy: f32, r: f32, stroke: f32, color: Color) {
    use crate::icon::{Point, stroke_lines};
    let gap = 0.75f32;
    let arc: Vec<Point> = (0..=40)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + gap + (std::f32::consts::TAU - 2.0 * gap) * i as f32 / 40.0;
            (cx + a.cos() * r, cy + a.sin() * r)
        })
        .collect();
    let bar = vec![(cx, cy - r * 1.15), (cx, cy - r * 0.15)];
    stroke_lines(canvas, &[arc, bar], stroke, color);
}

/// Fondo Lago alpino desenfocado y oscurecido: se calcula una vez por tamaño.
pub fn blurred_wallpaper(w: usize, h: usize) -> Canvas {
    let (sw, sh) = ((w / 10).max(8), (h / 10).max(8));
    let mut small = Canvas::new(sw, sh);
    desktop_render::draw_wallpaper(&mut small, &desktop_render::LAGO_ALPINO);
    for _ in 0..3 {
        box_blur(&mut small, 3);
    }
    let mut out = Canvas::new(w, h);
    out.draw_canvas_scaled(&small, Rect::new(0.0, 0.0, w as f32, h as f32), 1.0);
    let (fw, fh) = (w as f32, h as f32);
    out.fill_rect_vgradient(Rect::new(0.0, 0.0, fw, fh), &[
        (0.0, Color::hex(0x080a24).with_alpha(0.28)),
        (0.55, Color::hex(0x080a24).with_alpha(0.42)),
        (1.0, Color::hex(0x04050f).with_alpha(0.72)),
    ]);
    out
}

fn box_blur(canvas: &mut Canvas, radius: usize) {
    let (w, h) = (canvas.width, canvas.height);
    let mut tmp = canvas.data.clone();
    for pass in 0..2 {
        let (outer, inner) = if pass == 0 { (h, w) } else { (w, h) };
        for o in 0..outer {
            for i in 0..inner {
                let mut sum = [0.0f32; 4];
                let mut n = 0.0;
                for k in i.saturating_sub(radius)..(i + radius + 1).min(inner) {
                    let index = if pass == 0 { o * w + k } else { k * w + o };
                    let s = canvas.data[index];
                    for c in 0..4 {
                        sum[c] += s[c];
                    }
                    n += 1.0;
                }
                let index = if pass == 0 { o * w + i } else { i * w + o };
                tmp[index] = sum.map(|v| v / n);
            }
        }
        std::mem::swap(&mut canvas.data, &mut tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn greeter() -> Greeter {
        let users = vec![
            User { name: "ana".into(), display: "Ana".into() },
            User { name: "luis".into(), display: "Luis".into() },
        ];
        Greeter::new(users, "cairn".into(), "es".into())
    }

    #[test]
    fn lists_only_people_with_a_login_shell() {
        let passwd = "root:x:0:0:Root:/root:/bin/sh\nalpm:x:946:946:x:/var/lib/pacman:/bin/false\n\
                      cairn-greeter:x:960:960:Inicio:/var/lib/cairn-greeter:/bin/false\n\
                      ana:x:1000:1000:Ana María,,,:/home/ana:/usr/bin/zsh\nbob:x:1001:1001::/home/bob:/bin/sh\n";
        let found = users(passwd, "/bin/sh\n/usr/bin/zsh\n");
        assert_eq!(found, vec![
            User { name: "ana".into(), display: "Ana María".into() },
            User { name: "bob".into(), display: "bob".into() },
        ]);
    }

    #[test]
    fn submits_and_handles_verdicts() {
        let mut g = greeter();
        assert_eq!(g.submit(0.0), None, "sin contraseña no se envía nada");
        g.input("se", 1.0);
        g.input("c\u{8}", 1.1);
        assert_eq!(g.submit(2.0), Some(Request::Authenticate { user: "ana".into(), password: "sec".into() }));
        assert!(g.password.is_empty());
        g.input("x", 2.1);
        assert!(g.password.is_empty(), "no se escribe mientras se verifica");
        g.verdict(false, 3.0);
        assert!(matches!(g.phase, Phase::Failed { .. }));
        g.input("y", 3.2);
        assert_eq!(g.phase, Phase::Idle);
        g.cycle(1, 4.0);
        assert_eq!((g.selected, g.password.as_str()), (1, ""));
        g.input("z", 4.1);
        assert!(matches!(g.submit(4.2), Some(Request::Authenticate { user, .. }) if user == "luis"));
        g.verdict(true, 5.0);
        assert!(!g.finished(5.5) && g.finished(6.0));
    }

    #[test]
    fn hits_follow_the_layout() {
        let g = greeter();
        let l = layout(1280.0, 800.0, 2);
        assert_eq!(g.hit(1280.0, 800.0, l.submit.0, l.submit.1), Some(Hit::Submit));
        assert_eq!(g.hit(1280.0, 800.0, l.power.0, l.power.1), Some(Hit::Power));
        assert_eq!(g.hit(1280.0, 800.0, l.users[1].0, l.users[1].1), Some(Hit::User(1)));
        assert_eq!(g.hit(1280.0, 800.0, l.field.x + 10.0, l.field.y + 10.0), Some(Hit::Field));
        assert_eq!(g.hit(1280.0, 800.0, 5.0, 5.0), None);
    }
}
