//! Credenciales transitorias, separadas de las preferencias del escritorio.
use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
    thread::JoinHandle,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Photo,
    RemovePhoto,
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
        let changed = self.portrait.poll();
        if !self
            .account
            .pending
            .as_ref()
            .is_some_and(|h| h.is_finished())
        {
            return changed;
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
        match press {
            Press::Photo => {
                self.portrait.choose();
                return;
            }
            Press::RemovePhoto => {
                self.portrait.remove();
                return;
            }
            _ => {}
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
            let cx = x + w / 2.;
            let cy = y + 57.;
            let busy = self.account.pending.is_some() || self.portrait.busy();
            let has_photo = self.portrait.present();
            let photo = Rect::new(cx - 56., cy - 56., 112., 112.);
            let hot = self
                .hover
                .and_then(|i| self.widgets.get(i))
                .is_some_and(|(_, a)| *a == Action::Account(Press::Photo));
            p.c.radial_glow(cx, cy, 110., k.accent, &[(0., 0.23), (1., 0.)]);
            p.c.stroke_rounded(
                photo,
                56.,
                if hot { 2. } else { 1. },
                if hot { k.accent } else { k.line },
            );
            avatar(p, &self.prefs, &self.portrait, cx, cy, 52.);
            p.c.fill_circle(cx + 39., cy + 37., 16., k.card_solid);
            crate::icon::draw(
                p.c,
                "Image",
                Rect::new(cx + 30., cy + 28., 18., 18.),
                2.,
                k.fg,
            );
            if !busy {
                self.widgets.push((photo, Action::Account(Press::Photo)))
            }
            let name_r = Rect::new(cx - 140., y + 118., 280., 36.);
            if self.focus == Some(Field::Name) {
                field(p, name_r, "User", &self.prefs.name, tr("Tu nombre"), true);
            } else {
                let name = if self.prefs.name.trim().is_empty() {
                    &self.sys.user
                } else {
                    self.prefs.name.trim()
                };
                let title = ellipsis(p.t, name, 242., 21., 700.);
                let tw = p.t.measure(&title, style(21., 700., k.fg));
                p.text_c(cx, y + 143., &title, 21., 700., k.fg);
                crate::icon::draw(
                    p.c,
                    "Pencil",
                    Rect::new(cx + tw / 2. + 9., y + 130., 14., 14.),
                    2.,
                    k.muted,
                );
            }
            self.widgets.push((name_r, Action::Focus(Field::Name)));
            let role = if self.sys.admin {
                tr("Administrador")
            } else {
                tr("Cuenta estándar")
            };
            let detail = ellipsis(
                p.t,
                &format!("@{} · {role}", self.sys.user),
                w - 18.,
                13.,
                500.,
            );
            p.text_c(cx, y + 166., &detail, 13., 500., k.muted);
            let label = if self.portrait.busy() {
                tr("Guardando…")
            } else if has_photo {
                tr("Cambiar foto")
            } else {
                tr("Elegir foto")
            };
            let dx = if has_photo { 74. } else { 0. };
            p.text_c(cx - dx, y + 193., label, 13., 600., k.accent_text);
            if !busy {
                self.widgets.push((
                    Rect::new(cx - dx - 70., y + 174., 140., 28.),
                    Action::Account(Press::Photo),
                ))
            }
            if has_photo {
                p.c.fill_rect(Rect::new(cx, y + 181., 1., 14.), k.line);
                p.text_c(cx + dx, y + 193., tr("Quitar foto"), 13., 500., k.muted);
                if !busy {
                    self.widgets.push((
                        Rect::new(cx + dx - 70., y + 174., 140., 28.),
                        Action::Account(Press::RemovePhoto),
                    ))
                }
            }
            y += 206.;
            if !has_photo {
                for (i, a) in Accent::ALL.iter().enumerate() {
                    let sx = cx - 70. + i as f32 * 28.;
                    let color: Color = a.rgb().into();
                    p.c.fill_circle(sx, y + 12., 8., color);
                    if self.prefs.avatar == a.id() {
                        p.c.stroke_rounded(Rect::new(sx - 11., y + 1., 22., 22.), 11., 1.5, color);
                    }
                    self.widgets
                        .push((Rect::new(sx - 13., y, 26., 26.), Action::Avatar(a.id())));
                }
                y += 26.;
            }
            if self.portrait.error {
                y = p.wrap(
                    x,
                    y + 15.,
                    w,
                    tr("No se pudo cargar la imagen"),
                    13.,
                    k.muted,
                    18.,
                );
            }
            let w = w.min(520.);
            let x = cx - w / 2.;
            let right = x + w;
            y += 24.;
            p.c.fill_rounded(Rect::new(x, y, w, 108.), RADIUS, k.card);
            p.c.fill_rect(Rect::new(x + 48., y + 54., w - 64., 1.), k.line);
            let on = self.automatic();
            for (index, (icon, title, press)) in [
                ("KeyRound", "Contraseña", Press::Password),
                ("User", "Inicio automático", Press::Automatic),
            ]
            .into_iter()
            .enumerate()
            {
                let r = Rect::new(x, y, w, 54.);
                crate::icon::draw(
                    p.c,
                    icon,
                    Rect::new(x + 16., y + 18., 18., 18.),
                    1.9,
                    k.muted,
                );
                p.text(x + 48., y + 32., tr(title), 14., 500., k.fg);
                if index == 0 {
                    p.text(right - 102., y + 32., tr("Cambiar"), 13., 500., k.muted);
                    crate::icon::draw(
                        p.c,
                        "ChevronRight",
                        Rect::new(right - 32., y + 19., 16., 16.),
                        2.,
                        k.muted,
                    );
                } else {
                    toggle(p.c, Rect::new(right - 56., y + 16., 40., 22.), on, k)
                }
                if !busy {
                    self.widgets.push((r, Action::Account(press)))
                }
                y += 54.;
            }
            y += 8.;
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
