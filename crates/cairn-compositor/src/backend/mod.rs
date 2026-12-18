#[cfg(any(feature = "backend-drm", feature = "backend-winit"))]
mod blur;
#[cfg(any(feature = "backend-drm", feature = "backend-winit"))]
mod clip;
#[cfg(any(feature = "backend-drm", feature = "backend-winit"))]
mod render;
// Selección de backend gráfico en Linux según configuración y features habilitadas.

#[cfg(feature = "backend-drm")]
pub mod drm;
#[cfg(feature = "backend-winit")]
pub mod winit;

use crate::config::{BackendKind, Config};

pub fn run(config: Config) -> Result<(), String> {
    let selected = match config.backend {
        BackendKind::Auto => {
            if std::env::var_os("WAYLAND_DISPLAY").is_some()
                || std::env::var_os("DISPLAY").is_some()
            {
                BackendKind::Winit
            } else {
                BackendKind::Drm
            }
        }
        explicit => explicit,
    };

    match selected {
        BackendKind::Winit => {
            #[cfg(feature = "backend-winit")]
            {
                winit::run(config)
            }
            #[cfg(not(feature = "backend-winit"))]
            {
                Err(String::from(
                    "el binario se compiló sin la feature `backend-winit`",
                ))
            }
        }
        BackendKind::Drm => {
            #[cfg(feature = "backend-drm")]
            {
                drm::run(config)
            }
            #[cfg(not(feature = "backend-drm"))]
            {
                Err(String::from(
                    "el binario se compiló sin la feature `backend-drm`",
                ))
            }
        }
        BackendKind::Auto => unreachable!(),
    }
}

#[cfg(any(feature = "backend-drm", feature = "backend-winit"))]
pub(crate) mod frame;
