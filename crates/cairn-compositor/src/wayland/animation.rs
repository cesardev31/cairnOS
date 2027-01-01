//! Animaciones de ventana: minimizar hacia el icono del dock, restaurar desde
//! él y pasar entre tamaño normal y maximizado.
//!
//! La ventana se dibuja con su contenido real, escalado y desplazado para que
//! su marco ocupe el rectángulo interpolado en cada cuadro. No hace falta pedir
//! cuadros: el backend compone a ritmo de refresco y el seguimiento de daños
//! presenta solo mientras la geometría cambia.
use std::time::{Duration, Instant};

use smithay::desktop::Window;
use smithay::utils::{IsAlive, Logical, Rectangle};

use super::CairnState;
#[cfg(test)]
use cairn_shell::decoration::TITLEBAR_H;
use cairn_theme::motion::MotionSpec;

pub const MINIMIZE_MS: u64 = 300;
pub const RESTORE_MS: u64 = 280;
pub const RESIZE_MS: u64 = 220;
pub const SPACE_MS: u64 = 320;
pub const STAGE_IN_MS: u64 = 260;
pub const STAGE_OUT_MS: u64 = 220;

/// Velocidad elegida en Ajustes: cuántas veces más rápido van las animaciones.
pub fn pace() -> f64 {
    cairn_shell::preferences::cached().1.map_or(1.0, |p| p.pace() as f64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationKind {
    /// La ventana ya no está en el espacio: se dibuja encogiendo hacia el dock.
    Minimize,
    /// Vuelve del dock a su sitio.
    Restore,
    /// Maximizar o restaurar el tamaño.
    Resize,
    /// Ventana entrante al cambiar de escritorio.
    Workspace,
    /// Ventana saliente: abandona visualmente el escritorio anterior.
    WorkspaceOut,
    /// En el modo consola: aparece acercándose y se va alejándose.
    StageIn,
    StageOut,
}

#[derive(Debug, Clone)]
pub struct WindowAnimation {
    pub window: Window,
    pub kind: AnimationKind,
    /// Marco (cabecera incluida) al empezar y al terminar, en la salida.
    pub from: Rectangle<f64, Logical>,
    pub to: Rectangle<f64, Logical>,
    /// Contenido de la ventana donde se dibuja sin animar (solo al minimizar,
    /// porque la ventana ya no tiene sitio en el espacio).
    pub content: Rectangle<i32, Logical>,
    pub start: Instant,
    pub duration: Duration,
}

/// Fotograma de una animación: marco de destino y opacidad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub rect: Rectangle<f64, Logical>,
    pub alpha: f32,
}

fn ease_out_cubic(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(3)
}

fn ease_in_out_cubic(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

pub fn spring_progress(t: f64) -> f64 {
    let spec = MotionSpec::WINDOW_ENTER;
    let mass = spec.mass.max(0.01) as f64;
    let stiffness = spec.stiffness.max(0.01) as f64;
    let damping = spec.damping.max(0.0) as f64;
    let omega = (stiffness / mass).sqrt();
    let ratio = damping / (2.0 * (stiffness * mass).sqrt());
    let damped = omega * (1.0 - ratio * ratio).max(0.001).sqrt();
    let response = |time: f64| {
        let elapsed = time.clamp(0.0, 1.0) * 0.32;
        let decay = (-ratio * omega * elapsed).exp();
        1.0 - decay * ((damped * elapsed).cos() + ratio * omega / damped * (damped * elapsed).sin())
    };
    response(t) / response(1.0).max(0.001)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Marco visible (cabecera de servidor incluida) de un contenido.
pub fn frame_of(content: Rectangle<i32, Logical>, header: i32) -> Rectangle<f64, Logical> {
    Rectangle::new(
        (content.loc.x as f64, (content.loc.y - header) as f64).into(),
        (content.size.w as f64, (content.size.h + header) as f64).into(),
    )
}

impl WindowAnimation {
    pub fn progress(&self, now: Instant) -> f64 {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f64();
        (elapsed / self.duration.as_secs_f64().max(1e-3)).clamp(0.0, 1.0)
    }

    pub fn finished(&self, now: Instant) -> bool {
        self.progress(now) >= 1.0
    }

    pub fn frame(&self, now: Instant) -> Frame {
        interpolate(self.kind, self.from, self.to, self.progress(now))
    }
}

/// Marco y opacidad de una animación `kind` en el instante `t` (0 a 1).
pub fn interpolate(
    kind: AnimationKind,
    from: Rectangle<f64, Logical>,
    to: Rectangle<f64, Logical>,
    t: f64,
) -> Frame {
    let t = t.clamp(0.0, 1.0);
    let (eased, alpha) = match kind {
        // Acelera hacia el dock y se desvanece al llegar.
        AnimationKind::Minimize => (ease_in_out_cubic(t), (1.0 - t * t) as f32),
        AnimationKind::Restore => (ease_out_cubic(t), (0.25 + 0.75 * ease_out_cubic(t)) as f32),
        AnimationKind::Resize => (ease_out_cubic(t), 1.0),
        AnimationKind::Workspace => {
            let progress = spring_progress(t);
            (progress, (0.22 + 0.78 * progress) as f32)
        }
        AnimationKind::WorkspaceOut => {
            let progress = spring_progress(t);
            (progress, (1.0 - progress).clamp(0.0, 1.0) as f32)
        }
        AnimationKind::StageIn => (ease_out_cubic(t), ease_out_cubic((t * 1.6).min(1.0)) as f32),
        AnimationKind::StageOut => (ease_out_cubic(t), (1.0 - ease_out_cubic(t)) as f32),
    };
    let rect = Rectangle::new(
        (
            lerp(from.loc.x, to.loc.x, eased),
            lerp(from.loc.y, to.loc.y, eased),
        )
            .into(),
        (
            lerp(from.size.w, to.size.w, eased).max(1.0),
            lerp(from.size.h, to.size.h, eased).max(1.0),
        )
            .into(),
    );
    Frame { rect, alpha }
}

impl CairnState {
    /// Con «movimiento reducido» en las preferencias no hay animaciones.
    pub(super) fn animations_enabled(&self) -> bool {
        !cairn_shell::preferences::cached().1.is_some_and(|p| p.reduced_motion)
    }

    /// Destino al minimizar: el icono que el dock publicó con `set_rectangle`
    /// o, si no lo hizo, el centro inferior de la salida.
    pub fn dock_target(&self, window: &Window) -> Rectangle<f64, Logical> {
        if let Some(rect) = self.toplevels.icon_rect(window) {
            return rect.to_f64();
        }
        let size = self.output_size;
        Rectangle::new(
            ((size.w / 2 - 24) as f64, (size.h - 72) as f64).into(),
            (48.0, 48.0).into(),
        )
    }

    pub fn start_animation(
        &mut self,
        window: &Window,
        kind: AnimationKind,
        from: Rectangle<f64, Logical>,
        to: Rectangle<f64, Logical>,
        content: Rectangle<i32, Logical>,
    ) {
        let now = Instant::now();
        self.animations
            .retain(|a| a.window != *window && a.window.alive() && !a.finished(now));
        let reduced = !self.animations_enabled();
        let workspace_motion =
            matches!(kind, AnimationKind::Workspace | AnimationKind::WorkspaceOut);
        if (reduced && !workspace_motion) || (from == to && !workspace_motion) {
            return;
        }
        let ms = match kind {
            AnimationKind::Minimize => MINIMIZE_MS,
            AnimationKind::Restore => RESTORE_MS,
            AnimationKind::Resize => RESIZE_MS,
            AnimationKind::StageIn => STAGE_IN_MS,
            AnimationKind::StageOut => STAGE_OUT_MS,
            AnimationKind::Workspace | AnimationKind::WorkspaceOut => {
                if reduced {
                    110
                } else {
                    SPACE_MS
                }
            }
        };
        let ms = if reduced { ms } else { (ms as f64 / pace()).round() as u64 };
        eprintln!("{{\"window\":\"animate\",\"kind\":\"{kind:?}\",\"ms\":{ms}}}");
        self.animations.push(WindowAnimation {
            window: window.clone(),
            kind,
            from,
            to,
            content,
            start: now,
            duration: Duration::from_millis(ms),
        });
    }

    /// Animación en curso de `window`, si la hay.
    pub fn animation_for(&self, window: &Window, now: Instant) -> Option<&WindowAnimation> {
        self.animations
            .iter()
            .find(|a| a.window == *window && !a.finished(now))
    }

    /// Ventanas que se están minimizando (ya fuera del espacio).
    pub fn minimizing(&self, now: Instant) -> impl Iterator<Item = &WindowAnimation> {
        self.animations.iter().filter(move |a| {
            matches!(a.kind, AnimationKind::Minimize | AnimationKind::StageOut) && !a.finished(now) && a.window.alive()
        })
    }

    /// Ventanas retiradas del mapa visible que terminan el deslizamiento de salida.
    pub fn workspace_leaving(&self, now: Instant) -> impl Iterator<Item = &WindowAnimation> {
        self.animations.iter().filter(move |animation| {
            animation.kind == AnimationKind::WorkspaceOut && !animation.finished(now)
        })
    }

    pub fn prune_animations(&mut self) {
        let now = Instant::now();
        self.animations
            .retain(|a| a.window.alive() && !a.finished(now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects() -> (Rectangle<f64, Logical>, Rectangle<f64, Logical>) {
        (
            Rectangle::new((100.0, 100.0).into(), (800.0, 600.0).into()),
            Rectangle::new((600.0, 740.0).into(), (48.0, 48.0).into()),
        )
    }

    #[test]
    fn minimizar_va_del_marco_al_icono_y_se_desvanece() {
        let (window, icon) = rects();
        let start = interpolate(AnimationKind::Minimize, window, icon, 0.0);
        let end = interpolate(AnimationKind::Minimize, window, icon, 1.0);
        assert_eq!((start.rect, start.alpha), (window, 1.0));
        assert_eq!((end.rect, end.alpha), (icon, 0.0));
        let mid = interpolate(AnimationKind::Minimize, window, icon, 0.5);
        assert!(mid.rect.size.w < window.size.w && mid.rect.size.w > icon.size.w);
        assert!(mid.alpha > 0.0 && mid.alpha < 1.0);
    }

    #[test]
    fn restaurar_y_maximizar_terminan_opacos_en_su_sitio() {
        let (window, icon) = rects();
        let restore = interpolate(AnimationKind::Restore, icon, window, 1.0);
        assert_eq!((restore.rect, restore.alpha), (window, 1.0));
        let full = Rectangle::new((0.0, 48.0).into(), (1280.0, 708.0).into());
        let half = interpolate(AnimationKind::Resize, window, full, 0.5);
        assert_eq!(half.alpha, 1.0);
        // Con aceleración de salida, a mitad de tiempo ya se recorrió más de la mitad.
        assert!(half.rect.size.w > (window.size.w + full.size.w) / 2.0);
        assert_eq!(
            interpolate(AnimationKind::Resize, window, full, 2.0).rect,
            full
        );
    }

    #[test]
    fn el_escenario_termina_en_su_sitio_y_se_va_del_todo() {
        let (whole, far) = rects();
        let shown = interpolate(AnimationKind::StageIn, far, whole, 1.0);
        assert_eq!((shown.rect, shown.alpha), (whole, 1.0));
        assert_eq!(interpolate(AnimationKind::StageIn, far, whole, 0.0).alpha, 0.0);
        assert_eq!(interpolate(AnimationKind::StageOut, whole, far, 1.0).alpha, 0.0);
    }

    #[test]
    fn marco_incluye_la_cabecera() {
        let content = Rectangle::new((10, 100).into(), (300, 200).into());
        let frame = frame_of(content, TITLEBAR_H);
        assert_eq!(frame.loc.y, (100 - TITLEBAR_H) as f64);
        assert_eq!(frame.size.h, (200 + TITLEBAR_H) as f64);
    }

    #[test]
    fn cambio_de_espacio_usa_resorte_y_funde_la_ventana_saliente() {
        let (from, to) = rects();
        let start = interpolate(AnimationKind::Workspace, from, to, 0.0);
        let end = interpolate(AnimationKind::Workspace, from, to, 1.0);
        let outgoing = interpolate(AnimationKind::WorkspaceOut, from, to, 0.0);
        let outgoing_end = interpolate(AnimationKind::WorkspaceOut, from, to, 1.0);
        assert_eq!(start.rect, from);
        assert!(end.alpha > 0.99);
        assert_eq!(outgoing.alpha, 1.0);
        assert_eq!(outgoing_end.alpha, 0.0);
    }
}
