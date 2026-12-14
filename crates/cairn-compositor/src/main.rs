use std::process::ExitCode;
use std::time::Duration;

use cairn_compositor::config::Config;
use cairn_compositor::metrics::{FrameMetricsLogger, TARGET_FRAME_MS};

fn main() -> ExitCode {
    let config = match Config::from_args(std::env::args()) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("cairn-compositor: {err}\n\n{}", Config::usage());
            return ExitCode::from(2);
        }
    };

    if config.show_help {
        print!("{}", Config::usage());
        return ExitCode::SUCCESS;
    }

    if config.self_test {
        return run_portable_self_test(&config);
    }

    #[cfg(target_os = "linux")]
    {
        if let Err(err) = cairn_compositor::backend::run(config) {
            eprintln!("cairn-compositor: {err}");
            return ExitCode::FAILURE;
        }
        ExitCode::SUCCESS
    }

    #[cfg(not(target_os = "linux"))]
    {
        eprintln!(
            "cairn-compositor: los backends Wayland de Smithay (winit y DRM/KMS+libinput) \
             solo compilan y ejecutan en Linux (target_os = \"linux\")."
        );
        eprintln!(
            "En este host ({}) puedes verificar el núcleo portable con --self-test o `cargo test -p cairn-compositor`.",
            std::env::consts::OS
        );
        ExitCode::from(1)
    }
}

fn run_portable_self_test(config: &Config) -> ExitCode {
    let mut logger = match FrameMetricsLogger::new(
        format!("self-test({})", config.backend),
        config.metrics_window,
        config.frame_log_every.min(30),
        TARGET_FRAME_MS,
        config.frame_log_path.as_deref(),
    ) {
        Ok(logger) => logger,
        Err(err) => {
            eprintln!("cairn-compositor: no se pudo abrir el registro de métricas: {err}");
            return ExitCode::FAILURE;
        }
    };

    for i in 0..30u64 {
        let sample_us = 7_500 + (i * 350);
        if let Err(err) = logger.record_duration_and_maybe_log(Duration::from_micros(sample_us)) {
            eprintln!("cairn-compositor: error escribiendo métricas: {err}");
            return ExitCode::FAILURE;
        }
    }
    if let Err(err) = logger.flush() {
        eprintln!("cairn-compositor: error al volcar métricas: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
