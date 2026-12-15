//! `ext-background-effect-v1`: los clientes declaran qué parte de su superficie
//! debe mostrar el fondo desenfocado (vidrio). La región es doble buffer y se
//! aplica en el siguiente `wl_surface.commit`.

use std::sync::Mutex;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::{RectangleKind, get_region_attributes, with_states};
use wayland_protocols::ext::background_effect::v1::server::{
    ext_background_effect_manager_v1::{self, Capability, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::{self, ExtBackgroundEffectSurfaceV1},
};

use super::CairnState;

/// Región de desenfoque de una superficie, en coordenadas de la superficie.
#[derive(Default)]
pub struct BlurRegion {
    pending: Option<Vec<Rectangle<i32, Logical>>>,
    pub current: Vec<Rectangle<i32, Logical>>,
}

fn with_region<T>(surface: &WlSurface, f: impl FnOnce(&mut BlurRegion) -> T) -> T {
    with_states(surface, |states| {
        states
            .data_map
            .insert_if_missing_threadsafe(|| Mutex::new(BlurRegion::default()));
        let mut region = states
            .data_map
            .get::<Mutex<BlurRegion>>()
            .unwrap()
            .lock()
            .unwrap();
        f(&mut region)
    })
}

/// Aplica la región pendiente; se llama desde el commit de la superficie.
pub fn commit(surface: &WlSurface) {
    with_region(surface, |region| {
        if let Some(pending) = region.pending.take() {
            region.current = pending;
        }
    });
}

/// Rectángulos de vidrio vigentes de una superficie.
pub fn current(surface: &WlSurface) -> Vec<Rectangle<i32, Logical>> {
    with_states(surface, |states| {
        states
            .data_map
            .get::<Mutex<BlurRegion>>()
            .map(|region| region.lock().unwrap().current.clone())
            .unwrap_or_default()
    })
}

impl GlobalDispatch<ExtBackgroundEffectManagerV1, ()> for CairnState {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ExtBackgroundEffectManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(resource, ());
        manager.capabilities(Capability::Blur);
    }
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for CairnState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ExtBackgroundEffectManagerV1,
        request: ext_background_effect_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_background_effect_manager_v1::Request::GetBackgroundEffect { id, surface } =
            request
        {
            data_init.init(id, surface);
        }
    }
}

impl Dispatch<ExtBackgroundEffectSurfaceV1, WlSurface> for CairnState {
    fn request(
        _: &mut Self,
        _: &Client,
        resource: &ExtBackgroundEffectSurfaceV1,
        request: ext_background_effect_surface_v1::Request,
        surface: &WlSurface,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if !surface.is_alive() {
            resource.post_error(
                ext_background_effect_surface_v1::Error::SurfaceDestroyed,
                "la superficie ya no existe",
            );
            return;
        }
        let rects = match request {
            ext_background_effect_surface_v1::Request::SetBlurRegion { region } => region
                .map(|region| {
                    get_region_attributes(&region)
                        .rects
                        .into_iter()
                        .filter(|(kind, _)| matches!(kind, RectangleKind::Add))
                        .map(|(_, rect)| rect)
                        .collect()
                })
                .unwrap_or_default(),
            ext_background_effect_surface_v1::Request::Destroy => Vec::new(),
            _ => return,
        };
        with_region(surface, |region| region.pending = Some(rects));
    }
}
