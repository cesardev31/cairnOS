//! Núcleo de `cairn-compositor`.
//!
//! - Los módulos `config`, `metrics` y `scene` son portables y compilan/prueban en macOS y Linux.
//! - Los módulos `wayland` y `backend` usan Smithay y se habilitan únicamente en Linux
//!   (`#[cfg(target_os = "linux")]`).

pub mod config;
pub mod metrics;
pub mod scene;

#[cfg(target_os = "linux")]
pub mod backend;
#[cfg(target_os = "linux")]
pub mod wayland;
