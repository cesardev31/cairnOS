//! Medición de tiempos de cuadro y cálculo de percentiles p50/p95/p99.
//!
//! Referencia del contrato visual (`docs/design/visual-contract.md`):
//! objetivo inicial de 60 FPS (16.67 ms por cuadro) a 1080p.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Presupuesto de cuadro para 60 FPS en milisegundos.
pub const TARGET_FRAME_MS: f64 = 1000.0 / 60.0;

/// Resumen estadístico de tiempos de cuadro sobre la ventana activa.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameStats {
    pub samples: usize,
    pub total_frames: u64,
    pub dropped_frames: u64,
    pub min_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub mean_ms: f64,
}

impl FrameStats {
    /// Serializa la muestra como una línea JSON (JSONL) sin dependencias externas.
    pub fn to_jsonl(&self, backend: &str, timestamp_ms: u128) -> String {
        format!(
            "{{\"ts_ms\":{timestamp_ms},\"backend\":\"{backend}\",\"samples\":{},\"total_frames\":{},\"dropped_frames\":{},\"min_ms\":{:.3},\"p50_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},\"max_ms\":{:.3},\"mean_ms\":{:.3}}}",
            self.samples,
            self.total_frames,
            self.dropped_frames,
            self.min_ms,
            self.p50_ms,
            self.p95_ms,
            self.p99_ms,
            self.max_ms,
            self.mean_ms,
        )
    }
}

/// Acumulador de tiempos de cuadro con ventana móvil acotada.
#[derive(Debug)]
pub struct FrameMetrics {
    window: usize,
    budget_ms: f64,
    samples_ms: VecDeque<f64>,
    total_frames: u64,
    dropped_frames: u64,
    frame_start: Option<Instant>,
}

impl FrameMetrics {
    pub fn new(window: usize, budget_ms: f64) -> Self {
        let capacity = window.max(1);
        Self {
            window: capacity,
            budget_ms,
            samples_ms: VecDeque::with_capacity(capacity),
            total_frames: 0,
            dropped_frames: 0,
            frame_start: None,
        }
    }

    /// Marca el inicio de renderizado de un cuadro.
    pub fn begin_frame(&mut self) {
        self.frame_start = Some(Instant::now());
    }

    /// Finaliza el cuadro iniciado con `begin_frame` y registra su duración.
    pub fn end_frame(&mut self) -> Option<Duration> {
        let start = self.frame_start.take()?;
        let elapsed = start.elapsed();
        self.record_duration(elapsed);
        Some(elapsed)
    }

    /// Registra una duración explícita de cuadro.
    pub fn record_duration(&mut self, duration: Duration) {
        self.record_ms(duration.as_secs_f64() * 1000.0);
    }

    /// Registra un tiempo de cuadro en milisegundos.
    pub fn record_ms(&mut self, frame_ms: f64) {
        if self.samples_ms.len() == self.window {
            self.samples_ms.pop_front();
        }
        self.samples_ms.push_back(frame_ms);
        self.total_frames += 1;
        if frame_ms > self.budget_ms {
            self.dropped_frames += 1;
        }
    }

    pub fn total_frames(&self) -> u64 {
        self.total_frames
    }

    /// Calcula los percentiles p50, p95, p99 y estadísticas básicas de la ventana.
    pub fn snapshot(&self) -> Option<FrameStats> {
        if self.samples_ms.is_empty() {
            return None;
        }
        let mut sorted: Vec<f64> = self.samples_ms.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);

        let sum: f64 = sorted.iter().sum();
        let mean_ms = sum / (sorted.len() as f64);

        Some(FrameStats {
            samples: sorted.len(),
            total_frames: self.total_frames,
            dropped_frames: self.dropped_frames,
            min_ms: sorted[0],
            p50_ms: percentile(&sorted, 50.0),
            p95_ms: percentile(&sorted, 95.0),
            p99_ms: percentile(&sorted, 99.0),
            max_ms: *sorted.last().unwrap(),
            mean_ms,
        })
    }
}

/// Percentil por interpolación lineal sobre una lista ya ordenada y no vacía.
fn percentile(sorted: &[f64], p: f64) -> f64 {
    debug_assert!(!sorted.is_empty());
    if sorted.len() == 1 {
        return sorted[0];
    }
    let rank = (p / 100.0) * ((sorted.len() - 1) as f64);
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    if lower == upper {
        sorted[lower]
    } else {
        let weight = rank - (lower as f64);
        sorted[lower] + (sorted[upper] - sorted[lower]) * weight
    }
}

/// Registrador periódico de tiempos de cuadro hacia archivo JSONL o `stderr`.
pub struct FrameMetricsLogger {
    backend: String,
    log_every: usize,
    frames_since_flush: usize,
    metrics: FrameMetrics,
    file: Option<File>,
}

impl FrameMetricsLogger {
    pub fn new(
        backend: impl Into<String>,
        window: usize,
        log_every: usize,
        budget_ms: f64,
        log_path: Option<&Path>,
    ) -> io::Result<Self> {
        let file = match log_path {
            Some(path) => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent)?;
                }
                Some(OpenOptions::new().create(true).append(true).open(path)?)
            }
            None => None,
        };

        Ok(Self {
            backend: backend.into(),
            log_every: log_every.max(1),
            frames_since_flush: 0,
            metrics: FrameMetrics::new(window, budget_ms),
            file,
        })
    }

    pub fn begin_frame(&mut self) {
        self.metrics.begin_frame();
    }

    pub fn end_frame_and_maybe_log(&mut self) -> io::Result<Option<FrameStats>> {
        if self.metrics.end_frame().is_some() {
            self.frames_since_flush += 1;
            if self.frames_since_flush >= self.log_every {
                self.frames_since_flush = 0;
                return self.flush();
            }
        }
        Ok(None)
    }

    pub fn record_duration_and_maybe_log(
        &mut self,
        duration: Duration,
    ) -> io::Result<Option<FrameStats>> {
        self.metrics.record_duration(duration);
        self.frames_since_flush += 1;
        if self.frames_since_flush >= self.log_every {
            self.frames_since_flush = 0;
            return self.flush();
        }
        Ok(None)
    }

    pub fn flush(&mut self) -> io::Result<Option<FrameStats>> {
        let Some(stats) = self.metrics.snapshot() else {
            return Ok(None);
        };
        let ts_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let line = stats.to_jsonl(&self.backend, ts_ms);

        match self.file.as_mut() {
            Some(file) => {
                writeln!(file, "{line}")?;
                file.flush()?;
            }
            None => {
                let mut stderr = io::stderr().lock();
                writeln!(stderr, "[cairn-compositor] {line}")?;
            }
        }
        Ok(Some(stats))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_exact_percentiles_and_dropped_frames() {
        let mut metrics = FrameMetrics::new(100, TARGET_FRAME_MS);
        for i in 1..=100 {
            // 1.0 ms hasta 20.0 ms en pasos de ~0.19 ms (para 1..=100 -> 0.2 * i)
            metrics.record_ms(i as f64 * 0.2);
        }
        let stats = metrics.snapshot().expect("debe haber muestra");
        assert_eq!(stats.samples, 100);
        assert_eq!(stats.total_frames, 100);
        // > 16.6667 ms corresponde a i >= 84 -> 17 cuadros perdidos
        assert_eq!(stats.dropped_frames, 17);
        assert!((stats.min_ms - 0.2).abs() < 1e-6);
        assert!((stats.max_ms - 20.0).abs() < 1e-6);
        // Con 100 elementos (índices 0..=99):
        // p50 -> rank 49.5 -> promedio de 50*0.2=10.0 y 51*0.2=10.2 => 10.1
        assert!((stats.p50_ms - 10.1).abs() < 1e-6);
        // p95 -> rank 94.05 -> 95*0.2 + 0.05*(0.2) = 19.01
        assert!((stats.p95_ms - 19.01).abs() < 1e-6);
        // p99 -> rank 98.01 -> 99*0.2 + 0.01*(0.2) = 19.802
        assert!((stats.p99_ms - 19.802).abs() < 1e-6);
    }

    #[test]
    fn evicts_old_samples_from_rolling_window() {
        let mut metrics = FrameMetrics::new(3, TARGET_FRAME_MS);
        metrics.record_ms(50.0);
        metrics.record_ms(8.0);
        metrics.record_ms(10.0);
        metrics.record_ms(12.0);
        let stats = metrics.snapshot().unwrap();
        assert_eq!(stats.samples, 3);
        assert_eq!(stats.total_frames, 4);
        assert_eq!(stats.dropped_frames, 1);
        assert!((stats.p50_ms - 10.0).abs() < 1e-6);
        assert!((stats.max_ms - 12.0).abs() < 1e-6);
    }

    #[test]
    fn writes_jsonl_to_log_file() {
        let path = std::env::temp_dir().join(format!(
            "cairn-compositor-metrics-test-{}.jsonl",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        let mut logger = FrameMetricsLogger::new("test", 10, 2, TARGET_FRAME_MS, Some(&path))
            .expect("debe abrir archivo de log");
        assert!(
            logger
                .record_duration_and_maybe_log(Duration::from_millis(8))
                .unwrap()
                .is_none()
        );
        let flushed = logger
            .record_duration_and_maybe_log(Duration::from_millis(12))
            .unwrap()
            .expect("debe volcar cada 2 cuadros");
        assert!((flushed.p50_ms - 10.0).abs() < 1e-3);

        let content = std::fs::read_to_string(&path).expect("debe existir el log");
        assert!(content.contains("\"backend\":\"test\""));
        assert!(content.contains("\"p50_ms\":10.000"));
        assert!(content.contains("\"p95_ms\":"));
        assert!(content.contains("\"p99_ms\":"));
        let _ = std::fs::remove_file(&path);
    }
}
