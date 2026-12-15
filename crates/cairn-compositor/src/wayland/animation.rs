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
use cairn_shell::decoration::TITLEBAR_H;

pub const MINIMIZE_MS: u64 = 300;
pub const RESTORE_MS: u64 = 280;
pub const RESIZE_MS: u64 = 220;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationKind {
    /// La ventana ya no está en el espacio: se dibuja encogiendo hacia el dock.
    Minimize,
    /// Vuelve del dock a su sitio.
    Restore,
    /// Maximizar o restaurar el tamaño.
    Resize,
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

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Marco visible (cabecera de servidor incluida) de un contenido.
pub fn frame_of(content: Rectangle<i32, Logical>) -> Rectangle<f64, Logical> {
    Rectangle::new(
        (content.loc.x as f64, (content.loc.y - TITLEBAR_H) as f64).into(),
        (content.size.w as f64, (content.size.h + TITLEBAR_H) as f64).into(),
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
    };
    let rect = Rectangle::new(
        (lerp(from.loc.x, to.loc.x, eased), lerp(from.loc.y, to.loc.y, eased)).into(),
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
    fn animations_enabled(&self) -> bool {
        !cairn_shell::preferences::load().is_some_and(|p| p.reduced_motion)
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
        if !self.animations_enabled() || from == to {
            return;
        }
        let ms = match kind {
            AnimationKind::Minimize => MINIMIZE_MS,
            AnimationKind::Restore => RESTORE_MS,
            AnimationKind::Resize => RESIZE_MS,
        };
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
        self.animations
            .iter()
            .filter(move |a| a.kind == AnimationKind::Minimize && !a.finished(now) && a.window.alive())
    }

    pub fn prune_animations(&mut self) {
        let now = Instant::now();
        self.animations.retain(|a| a.window.alive() && !a.finished(now));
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
        assert_eq!(interpolate(AnimationKind::Resize, window, full, 2.0).rect, full);
    }

    #[test]
    fn marco_incluye_la_cabecera() {
        let content = Rectangle::new((10, 100).into(), (300, 200).into());
        let frame = frame_of(content);
        assert_eq!(frame.loc.y, (100 - TITLEBAR_H) as f64);
        assert_eq!(frame.size.h, (200 + TITLEBAR_H) as f64);
    }
}
