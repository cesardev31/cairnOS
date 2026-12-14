//! Servicio de ajustes de CairnOS (`cairn-settingsd`).
//!
//! Expone una API local versionada (`v1`) sobre socket Unix con autorización explícita
//! por usuario/grupo (sin requerir `root` en sesiones normales) y backends reales detrás
//! de traits para red, audio, Bluetooth, energía y almacenamiento.

pub mod auth;
pub mod backends;
pub mod client;
pub mod protocol;
pub mod server;
