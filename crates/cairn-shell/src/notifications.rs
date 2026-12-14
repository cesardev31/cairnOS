//! Modelo de notificaciones y banners (`NotificationBanners.jsx`).

use cairn_theme::motion::{MotionSpec, SpringIntegrator};

/// Tiempo de vida de un banner antes de ocultarse automáticamente (5.5 s).
pub const BANNER_TTL_MS: u32 = 5_500;
/// Desplazamiento horizontal inicial de entrada del banner (`x: 420`).
pub const BANNER_ENTER_X: f32 = 420.0;
/// Ancho del carril de banners (`364 px` en `NotificationBanners.jsx`).
pub const BANNER_WIDTH_PX: f32 = 364.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct ActiveBanner {
    pub notification: Notification,
    pub remaining_ms: u32,
    pub hovered: bool,
    pub offset_x: SpringIntegrator,
}

/// Centro de notificaciones: gestiona banners activos (TTL + pausa en hover + arrastre) e historial.
#[derive(Debug, Default, Clone)]
pub struct NotificationCenter {
    next_id: u64,
    pub banners: Vec<ActiveBanner>,
    pub history: Vec<Notification>,
}

impl NotificationCenter {
    pub fn push(
        &mut self,
        app_id: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
        reduced_motion: bool,
    ) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        let notification = Notification {
            id,
            app_id: app_id.into(),
            title: title.into(),
            body: body.into(),
        };
        self.history.insert(0, notification.clone());

        let mut offset_x = SpringIntegrator::new(BANNER_ENTER_X, MotionSpec::NOTIFICATION_BANNER);
        offset_x.set_target(0.0, reduced_motion);

        self.banners.push(ActiveBanner {
            notification,
            remaining_ms: BANNER_TTL_MS,
            hovered: false,
            offset_x,
        });
        id
    }

    pub fn set_hovered(&mut self, id: u64, hovered: bool) {
        if let Some(banner) = self.banners.iter_mut().find(|b| b.notification.id == id) {
            banner.hovered = hovered;
        }
    }

    /// Descarta el banner si el gesto de arrastre supera los umbrales del prototipo
    /// (`offset_x > 80` o `velocity_x > 500`).
    pub fn on_drag_end(&mut self, id: u64, offset_x: f32, velocity_x: f32) -> bool {
        if offset_x > 80.0 || velocity_x > 500.0 {
            return self.dismiss_banner(id);
        }
        false
    }

    pub fn dismiss_banner(&mut self, id: u64) -> bool {
        let before = self.banners.len();
        self.banners.retain(|b| b.notification.id != id);
        self.banners.len() != before
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.banners.clear();
    }

    /// Avanza `dt_ms` milisegundos: descuenta TTL en banners sin hover y actualiza resortes.
    pub fn tick(&mut self, dt_ms: u32, reduced_motion: bool) {
        let dt_secs = dt_ms as f32 / 1000.0;
        for banner in &mut self.banners {
            banner.offset_x.step(dt_secs, reduced_motion);
            if !banner.hovered {
                banner.remaining_ms = banner.remaining_ms.saturating_sub(dt_ms);
            }
        }
        self.banners.retain(|b| b.remaining_ms > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banners_auto_dismiss_pause_on_hover_and_support_swipe() {
        let mut center = NotificationCenter::default();
        let id1 = center.push("system", "Red conectada", "Ethernet activa", true);
        assert_eq!(center.banners.len(), 1);
        assert_eq!(center.banners[0].offset_x.value, 0.0);

        // Con hover activo no expira aunque pasen 6 segundos.
        center.set_hovered(id1, true);
        center.tick(6_000, true);
        assert_eq!(center.banners.len(), 1);

        // Al retirar hover, expira tras BANNER_TTL_MS.
        center.set_hovered(id1, false);
        center.tick(BANNER_TTL_MS, true);
        assert!(center.banners.is_empty());
        assert_eq!(center.history.len(), 1);

        // Gesto de arrastre horizontal descarta el banner.
        let id2 = center.push("files", "Copia terminada", "12 archivos", false);
        assert!(!center.on_drag_end(id2, 40.0, 100.0));
        assert!(center.on_drag_end(id2, 85.0, 100.0));
        assert!(center.banners.is_empty());
    }
}
