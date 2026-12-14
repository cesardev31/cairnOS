//! Configuración de línea de comandos y ejecución de `cairn-compositor`.

use std::fmt;
use std::path::PathBuf;

/// Backend gráfico seleccionado para ejecutar el compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    /// Elige automáticamente `winit` si hay sesión gráfica o `drm` en TTY Linux.
    Auto,
    /// Backend anidado con `winit` para desarrollo.
    Winit,
    /// Backend directo DRM/KMS + libinput + seatd.
    Drm,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Winit => "winit",
            Self::Drm => "drm",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "auto" => Ok(Self::Auto),
            "winit" => Ok(Self::Winit),
            "drm" => Ok(Self::Drm),
            other => Err(format!(
                "backend desconocido '{other}' (valores válidos: auto, winit, drm)"
            )),
        }
    }
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Parámetros de arranque del compositor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub backend: BackendKind,
    pub socket_name: Option<String>,
    pub frame_log_path: Option<PathBuf>,
    pub frame_log_every: usize,
    pub metrics_window: usize,
    pub output_width: i32,
    pub output_height: i32,
    pub refresh_mhz: i32,
    pub xkb_layout: String,
    pub self_test: bool,
    pub frame_limit: Option<u64>,
    /// Captura PPM del framebuffer presentado en el cuadro indicado.
    /// Capturas pedidas (`--screenshot` se puede repetir).
    pub screenshot: Vec<(PathBuf, u64)>,
    pub show_help: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            backend: BackendKind::Auto,
            socket_name: Some(String::from("cairn-0")),
            frame_log_path: None,
            frame_log_every: 120,
            metrics_window: 600,
            output_width: 1920,
            output_height: 1080,
            refresh_mhz: 60_000,
            xkb_layout: String::from("es"),
            self_test: false,
            frame_limit: None,
            screenshot: Vec::new(),
            show_help: false,
        }
    }
}

impl Config {
    pub fn usage() -> &'static str {
        "Uso: cairn-compositor [OPCIONES]\n\
         \n\
         Opciones:\n\
           --backend <auto|winit|drm>   Backend gráfico (por defecto: auto)\n\
           --socket <nombre>            Nombre del socket Wayland (por defecto: cairn-0)\n\
           --frame-log <ruta>           Archivo JSONL donde registrar percentiles p50/p95/p99\n\
           --log-every <cuadros>        Frecuencia de escritura de métricas (por defecto: 120)\n\
           --metrics-window <cuadros>   Ventana móvil para percentiles (por defecto: 600)\n\
           --size <ANCHO>x<ALTO>        Resolución inicial (por defecto: 1920x1080)\n\
           --refresh-hz <hz>            Frecuencia objetivo en Hz (por defecto: 60)\n\
           --xkb-layout <layout>        Distribución de teclado XKB (por defecto: es)\n\
           --frames <n>                Termina tras n cuadros presentados\n\
           --self-test                  Ejecuta una autocomprobación portable de métricas y sale\n\
           --screenshot RUTA[@N]        Guarda un PPM del cuadro N presentado (por defecto 120; repetible)\n\
           -h, --help                   Muestra esta ayuda\n"
    }

    pub fn from_args<I, S>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut config = Self::default();
        let mut iter = args.into_iter();
        // Saltar argv[0] si se pasa desde std::env::args()
        let _ = iter.next();

        while let Some(arg) = iter.next() {
            match arg.as_ref() {
                "-h" | "--help" => {
                    config.show_help = true;
                    return Ok(config);
                }
                "--self-test" => {
                    config.self_test = true;
                }
                "--backend" => {
                    let value = next_value(&mut iter, "--backend")?;
                    config.backend = BackendKind::parse(&value)?;
                }
                "--socket" => {
                    let value = next_value(&mut iter, "--socket")?;
                    config.socket_name = if value.is_empty() { None } else { Some(value) };
                }
                "--frame-log" => {
                    let value = next_value(&mut iter, "--frame-log")?;
                    config.frame_log_path = Some(PathBuf::from(value));
                }
                "--log-every" => {
                    let value = next_value(&mut iter, "--log-every")?;
                    let parsed: usize = value
                        .parse()
                        .map_err(|_| format!("--log-every inválido: '{value}'"))?;
                    if parsed == 0 {
                        return Err(String::from("--log-every debe ser mayor que 0"));
                    }
                    config.frame_log_every = parsed;
                }
                "--metrics-window" => {
                    let value = next_value(&mut iter, "--metrics-window")?;
                    let parsed: usize = value
                        .parse()
                        .map_err(|_| format!("--metrics-window inválido: '{value}'"))?;
                    if parsed == 0 {
                        return Err(String::from("--metrics-window debe ser mayor que 0"));
                    }
                    config.metrics_window = parsed;
                }
                "--size" => {
                    let value = next_value(&mut iter, "--size")?;
                    let (w, h) = parse_size(&value)?;
                    config.output_width = w;
                    config.output_height = h;
                }
                "--refresh-hz" => {
                    let value = next_value(&mut iter, "--refresh-hz")?;
                    let hz: i32 = value
                        .parse()
                        .map_err(|_| format!("--refresh-hz inválido: '{value}'"))?;
                    if hz <= 0 {
                        return Err(String::from("--refresh-hz debe ser positivo"));
                    }
                    config.refresh_mhz = hz * 1000;
                }
                "--frames" => {
                    let raw = next_value(&mut iter, "--frames")?;
                    let count: u64 = raw
                        .parse()
                        .map_err(|_| "--frames requiere un entero positivo")?;
                    if count == 0 {
                        return Err("--frames requiere un entero positivo".into());
                    }
                    config.frame_limit = Some(count);
                }
                "--screenshot" => {
                    let value = next_value(&mut iter, "--screenshot")?;
                    let (path, frame) = match value.rsplit_once('@') {
                        Some((path, frame)) => (
                            path.to_owned(),
                            frame
                                .parse()
                                .map_err(|_| format!("--screenshot: cuadro inválido '{frame}'"))?,
                        ),
                        None => (value, 120),
                    };
                    config.screenshot.push((PathBuf::from(path), frame));
                }
                "--xkb-layout" => {
                    config.xkb_layout = next_value(&mut iter, "--xkb-layout")?;
                }
                other => {
                    return Err(format!("opción desconocida: '{other}'"));
                }
            }
        }

        Ok(config)
    }
}

fn next_value<I, S>(iter: &mut I, flag: &str) -> Result<String, String>
where
    I: Iterator<Item = S>,
    S: AsRef<str>,
{
    iter.next()
        .map(|s| s.as_ref().to_owned())
        .ok_or_else(|| format!("falta el valor para {flag}"))
}

fn parse_size(raw: &str) -> Result<(i32, i32), String> {
    let Some((w, h)) = raw.split_once('x').or_else(|| raw.split_once('X')) else {
        return Err(format!(
            "--size debe tener formato ANCHOxALTO, recibido '{raw}'"
        ));
    };
    let width: i32 = w
        .parse()
        .map_err(|_| format!("ancho inválido en --size: '{w}'"))?;
    let height: i32 = h
        .parse()
        .map_err(|_| format!("alto inválido en --size: '{h}'"))?;
    if width <= 0 || height <= 0 {
        return Err(String::from("--size requiere dimensiones positivas"));
    }
    Ok((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_cli_options() {
        let cfg = Config::from_args([
            "cairn-compositor",
            "--backend",
            "drm",
            "--socket",
            "wayland-cairn",
            "--frame-log",
            "/tmp/frames.jsonl",
            "--log-every",
            "60",
            "--metrics-window",
            "300",
            "--size",
            "1366x768",
            "--refresh-hz",
            "75",
            "--xkb-layout",
            "us",
        ])
        .expect("debe parsear argumentos válidos");

        assert_eq!(cfg.backend, BackendKind::Drm);
        assert_eq!(cfg.socket_name.as_deref(), Some("wayland-cairn"));
        assert_eq!(cfg.frame_log_path, Some(PathBuf::from("/tmp/frames.jsonl")));
        assert_eq!(cfg.frame_log_every, 60);
        assert_eq!(cfg.metrics_window, 300);
        assert_eq!((cfg.output_width, cfg.output_height), (1366, 768));
        assert_eq!(cfg.refresh_mhz, 75_000);
        assert_eq!(cfg.xkb_layout, "us");
    }

    #[test]
    fn rejects_invalid_backend_and_zero_window() {
        assert!(Config::from_args(["bin", "--backend", "x11"]).is_err());
        assert!(Config::from_args(["bin", "--metrics-window", "0"]).is_err());
        assert!(Config::from_args(["bin", "--size", "1920"]).is_err());
    }
}
