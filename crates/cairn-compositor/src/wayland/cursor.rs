//! Cursores con nombre del compositor: los suyos (fondo, marcos) y los que las
//! aplicaciones piden con `cursor-shape-v1`. Usa el tema Cairn de
//! `cairn_shell::cursor_theme`, el mismo que se instala para GTK, dibujado una
//! vez por nombre y guardado como búfer de memoria.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use cairn_shell::cursor_theme;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::delegate_cursor_shape;
use smithay::utils::Transform;
use smithay::wayland::tablet_manager::TabletSeatHandler;

use super::CairnState;

/// Un cuadro del cursor: búfer, punto activo y duración.
struct Frame {
    buffer: MemoryRenderBuffer,
    hotspot: (i32, i32),
    delay_ms: u64,
}

pub struct Cursors {
    size: u32,
    started: Instant,
    frames: RefCell<HashMap<&'static str, Vec<Frame>>>,
}

impl Cursors {
    /// Tamaño de `XCURSOR_SIZE`, como las aplicaciones que cargan el tema.
    pub fn from_env() -> Self {
        let size = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|&s: &u32| (8..=256).contains(&s))
            .unwrap_or(cursor_theme::DEFAULT_SIZE);
        Self {
            size,
            started: Instant::now(),
            frames: RefCell::default(),
        }
    }

    /// Búfer y punto activo del cursor `name` en este instante. Los nombres
    /// desconocidos usan la flecha.
    pub fn image(&self, name: &str) -> Option<(MemoryRenderBuffer, (i32, i32))> {
        let name = cursor_theme::canonical(name).unwrap_or("default");
        let mut cache = self.frames.borrow_mut();
        let frames = cache.entry(name).or_insert_with(|| load(name, self.size));
        let total: u64 = frames.iter().map(|f| f.delay_ms).sum();
        let mut at = if total == 0 {
            0
        } else {
            self.started.elapsed().as_millis() as u64 % total
        };
        let frame = frames.iter().find(|f| {
            if at < f.delay_ms.max(1) {
                return true;
            }
            at -= f.delay_ms;
            false
        })?;
        Some((frame.buffer.clone(), frame.hotspot))
    }
}

fn load(name: &str, size: u32) -> Vec<Frame> {
    cursor_theme::render(name, size)
        .unwrap_or_default()
        .into_iter()
        .map(|image| {
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
            Frame {
                buffer: MemoryRenderBuffer::from_slice(
                    &bytes,
                    Fourcc::Argb8888,
                    (image.width as i32, image.height as i32),
                    1,
                    Transform::Normal,
                    None,
                ),
                hotspot: (image.xhot as i32, image.yhot as i32),
                delay_ms: image.delay_ms as u64,
            }
        })
        .collect()
}

impl TabletSeatHandler for CairnState {}
delegate_cursor_shape!(CairnState);
