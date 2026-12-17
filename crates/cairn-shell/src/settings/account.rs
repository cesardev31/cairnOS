//! Credenciales transitorias, separadas de las preferencias del escritorio.
use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
    thread::JoinHandle,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Password,
    Automatic,
    Disable,
    Save,
    Cancel,
}

#[derive(Default)]
pub(super) struct Panel {
    form: Option<Press>,
    values: [String; 3],
    pending: Option<JoinHandle<Result<(), String>>>,
    status: String,
}
impl Panel {
    fn clear(&mut self) {
        for value in &mut self.values {
            unsafe { value.as_bytes_mut().fill(0) }
            value.clear();
        }
    }
    pub(super) fn close(&mut self) {
        self.clear();
        self.form = None;
        self.status.clear();
    }
    pub(super) fn edit(&mut self, i: usize, text: Option<&str>) {
        let value = &mut self.values[i];
        match text {
            Some(t) => value.push_str(t),
            None => {
                value.pop();
            }
        }
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.clear();
    }
}

fn apply(option: &str, mut data: Panel) -> Result<(), String> {
    let mut child = Command::new("/usr/bin/passwd")
        .env_clear()
        .arg(option)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "No se pudo iniciar passwd en este equipo.")?;
    if let Some(mut pipe) = child.stdin.take() {
        for value in data
            .values
            .iter()
            .take(if option == "--change" { 3 } else { 1 })
        {
            if writeln!(pipe, "{value}").is_err() {
                break;
            }
        }
    }
    data.clear();
    let output = child
        .wait_with_output()
        .map_err(|_| "No se pudo confirmar el cambio.")?;
    if output.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if msg.is_empty() {
            "No se pudo guardar el cambio.".into()
        } else {
            msg
        })
    }
}

impl Settings {
    fn automatic(&self) -> bool {
        read("/etc/cairn-autologin")
            .split_once(':')
            .is_some_and(|(_, name)| name == self.sys.user)
    }
    pub fn poll_account(&mut self) -> bool {
        if !self
            .account
            .pending
            .as_ref()
            .is_some_and(|h| h.is_finished())
        {
            return false;
        }
        let result = self.account.pending.take().unwrap().join();
        self.account.status = match result {
            Ok(Ok(())) => "Cambio guardado.".into(),
            Ok(Err(e)) => e,
            Err(_) => "No se pudo confirmar el cambio.".into(),
        };
        true
    }
    pub(super) fn account_press(&mut self, press: Press) {
        if self.account.pending.is_some() {
            return;
        }
        if press == Press::Save {
            let Some(form) = self.account.form else {
                return;
            };
            let values = &self.account.values;
            let change = form == Press::Password;
            let issue = if values[0].is_empty() {
                Some((0, "Escribe tu contraseña actual."))
            } else if change && values[1].chars().count() < 12 {
                Some((1, "Usa al menos 12 caracteres."))
            } else if change && values[1] != values[2] {
                Some((2, "Las contraseñas nuevas no coinciden."))
            } else if let Some(i) = values.iter().position(|v| v.len() > 128) {
                Some((i, "La contraseña supera los 128 bytes."))
            } else {
                None
            };
            if let Some((i, msg)) = issue {
                self.account.status = msg.into();
                self.focus = Some(Field::Secret(i));
                return;
            }
            let option = match form {
                Press::Password => "--change",
                Press::Automatic => "--enable",
                _ => "--disable",
            };
            let data = std::mem::take(&mut self.account);
            self.account.pending = Some(std::thread::spawn(move || apply(option, data)));
            self.focus = None;
        } else {
            self.account.close();
            if press != Press::Cancel {
                self.account.form = Some(if press == Press::Automatic && self.automatic() {
                    Press::Disable
                } else {
                    press
                });
                self.focus = Some(Field::Secret(0));
            } else {
                self.focus = None
            }
        }
        self.scroll = 0.;
    }
    pub fn account_tab(&mut self) -> bool {
        let Some(form) = self.account.form else {
            return false;
        };
        let next = match self.focus {
            Some(Field::Secret(i)) if form == Press::Password => (i + 1) % 3,
            _ => 0,
        };
        self.focus = Some(Field::Secret(next));
        true
    }
    pub(super) fn account_enter(&mut self, i: usize) {
        if self.account.form == Some(Press::Password) && i < 2 {
            self.focus = Some(Field::Secret(i + 1))
        } else {
            self.account_press(Press::Save)
        }
    }
    pub(super) fn account_escape(&mut self) -> bool {
        if self.account.form.is_none() {
            return false;
        }
        self.account_press(Press::Cancel);
        true
    }
    pub(super) fn paint_account(&mut self, p: &mut P, x: f32, mut y: f32, w: f32) -> f32 {
        let k = p.k;
        let right = x + w;
        if let Some(form) = self.account.form {
            let (title, hint, save) = match form {
                Press::Password => (
                    "Cambiar contraseña",
                    "Usa al menos 12 caracteres. La nueva clave servirá para iniciar sesión y autorizar cambios.",
                    "Guardar",
                ),
                Press::Automatic => (
                    "Activar inicio automático",
                    "Al encender el equipo, cualquier persona podrá entrar a tu cuenta y ver tus archivos. Al cerrar sesión se volverá a pedir la contraseña.",
                    "Activar",
                ),
                _ => (
                    "Desactivar inicio automático",
                    "La próxima vez que enciendas el equipo tendrás que escribir tu contraseña.",
                    "Desactivar",
                ),
            };
            y = p.wrap_bold(x, y + 20., w, tr(title));
            y = p.wrap(x, y + 6., w, tr(hint), 13., k.muted, 18.) + 12.;
            for (i, label) in [
                "Contraseña actual",
                "Nueva contraseña",
                "Repite la nueva contraseña",
            ]
            .iter()
            .enumerate()
            {
                if i > 0 && form != Press::Password {
                    break;
                }
                p.label(x, y + 12., tr(label));
                let r = Rect::new(x, y + 22., w, 42.);
                let dots = "•".repeat(self.account.values[i].chars().count());
                field(
                    p,
                    r,
                    "KeyRound",
                    &dots,
                    "",
                    self.focus == Some(Field::Secret(i)),
                );
                self.widgets.push((r, Action::Focus(Field::Secret(i))));
                y += 80.;
            }
            let bw = 110f32.min((w - 8.) / 2.);
            let back = Rect::new(right - 2. * bw - 8., y, bw, 38.);
            let ok = Rect::new(right - bw, y, bw, 38.);
            button(p, back, tr("Cancelar"), true);
            p.c.fill_rounded(ok, 10., k.accent);
            p.text_c(ok.x + bw / 2., y + 24., tr(save), 13., 600., k.accent_text);
            self.widgets.push((back, Action::Account(Press::Cancel)));
            self.widgets.push((ok, Action::Account(Press::Save)));
            y += 52.;
        } else {
            let wide = w >= 390.;
            let h = if wide { 152. } else { 194. };
            p.c.fill_rounded(Rect::new(x, y, w, h), RADIUS, k.card);
            p.c.fill_circle(x + 54., y + 52., 39., k.accent_soft);
            avatar(p, &self.prefs, x + 54., y + 52., 34.);
            let name = if self.prefs.name.trim().is_empty() {
                &self.sys.user
            } else {
                self.prefs.name.trim()
            };
            let title = ellipsis(p.t, name, w - 122., 20., 700.);
            p.text(x + 108., y + 42., &title, 20., 700., k.fg);
            let role = if self.sys.admin {
                tr("Administrador")
            } else {
                tr("Cuenta estándar")
            };
            let detail = ellipsis(
                p.t,
                &format!("@{} · {role}", self.sys.user),
                w - 122.,
                13.,
                500.,
            );
            p.text(x + 108., y + 67., &detail, 13., 500., k.muted);
            let r = Rect::new(x + 16., y + 96., if wide { w - 228. } else { w - 32. }, 40.);
            field(
                p,
                r,
                "User",
                &self.prefs.name,
                tr("Tu nombre"),
                self.focus == Some(Field::Name),
            );
            self.widgets.push((r, Action::Focus(Field::Name)));
            for (i, a) in Accent::ALL.iter().enumerate() {
                let sx = if wide { right - 190. } else { x + w / 2. - 80. } + i as f32 * 32.;
                let sy = y + h - 36.;
                let color: Color = a.rgb().into();
                p.c.fill_circle(sx, sy, 11., color);
                if self.prefs.avatar == a.id() {
                    crate::icon::draw(
                        p.c,
                        "Check",
                        Rect::new(sx - 7., sy - 7., 14., 14.),
                        3.,
                        Color::hex(0xffffff),
                    );
                }
                self.widgets.push((
                    Rect::new(sx - 14., sy - 14., 28., 28.),
                    Action::Avatar(a.id()),
                ));
            }
            y += h + 28.;
            p.label(x, y, tr("Inicio de sesión"));
            y += 12.;
            let on = self.automatic();
            let busy = self.account.pending.is_some();
            for (index, (icon, title, press)) in [
                ("KeyRound", "Contraseña", Press::Password),
                ("User", "Inicio automático", Press::Automatic),
            ]
            .iter()
            .enumerate()
            {
                let r = Rect::new(x, y, w, 64.);
                p.c.fill_rounded(r, RADIUS, k.card);
                p.c.fill_circle(x + 32., y + 32., 18., k.accent_soft);
                crate::icon::draw(
                    p.c,
                    icon,
                    Rect::new(x + 23., y + 23., 18., 18.),
                    2.,
                    k.accent,
                );
                let label = ellipsis(
                    p.t,
                    tr(title),
                    w - if index == 0 { 158. } else { 124. },
                    14.,
                    600.,
                );
                p.text(x + 60., y + 37., &label, 14., 600., k.fg);
                if index == 0 {
                    button(
                        p,
                        Rect::new(right - 96., y + 15., 82., 34.),
                        tr("Cambiar"),
                        !busy,
                    )
                } else {
                    toggle(p.c, Rect::new(right - 56., y + 21., 40., 22.), on, k)
                }
                if !busy {
                    self.widgets.push((r, Action::Account(*press)))
                }
                y += 70.;
            }
            y=p.wrap(x+6.,y+13.,w-12.,tr(if on{"Al encender, cualquiera podrá entrar a tu cuenta. Cerrar sesión vuelve a pedir la contraseña."}else{"El equipo te pedirá la contraseña al encender."}),12.,k.muted,17.)+8.;
        }
        let msg = if self.account.pending.is_some() {
            "Guardando…"
        } else {
            &self.account.status
        };
        if !msg.is_empty() {
            y = p.wrap(x, y + 12., w, tr(msg), 13., k.fg, 18.)
        }
        y + 16.
    }
}
