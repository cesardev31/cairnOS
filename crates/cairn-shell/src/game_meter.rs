//! Medidor del modo juego: cuántas imágenes por segundo entrega un juego, con qué
//! regularidad y cómo va el equipo mientras tanto.
//!
//! El compositor apunta cuándo llega cada imagen nueva del juego ([`Frames`]) y pinta el
//! resultado en una esquina ([`draw`]). Al cerrarlo guarda un resumen de la partida
//! ([`Session`]) para comparar con números un núcleo, un ajuste o un equipo con otro.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::desktop_render::{TextPainter, TextStyle};
use crate::paint::{Canvas, Color, Rect};

/// Cada cuánto cambian los números: más rápido no se leen.
pub const REFRESH: Duration = Duration::from_millis(500);
/// Tiempo que resume lo que se ve en pantalla.
const RECENT: Duration = Duration::from_secs(10);
/// Más que esto sin imágenes es una pausa (cargar, minimizar), no un tirón.
const PAUSE: Duration = Duration::from_secs(2);
/// Resumen de la partida: casillas de una décima de milisegundo.
const SLOT: Duration = Duration::from_micros(100);
/// Partidas que se recuerdan.
const KEPT: usize = 200;

/// Lo que enseña el medidor ahora mismo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Live {
    pub fps: f32,
    /// Media del 1 % de imágenes más lentas: lo que se nota como tirones.
    pub low: f32,
    /// Milisegundos entre imágenes, de media.
    pub ms: f32,
}

/// Toda la partida.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Total {
    pub frames: u64,
    pub seconds: f64,
    pub fps: f64,
    pub low: f64,
    pub worst_ms: f64,
}

/// Cuándo llegó cada imagen.
pub struct Frames {
    last: Option<Instant>,
    /// Llegada y tiempo desde la anterior.
    recent: VecDeque<(Instant, Duration)>,
    slots: Vec<u32>,
    count: u64,
    time: Duration,
    worst: Duration,
}

impl Default for Frames {
    fn default() -> Self {
        let slots = (PAUSE.as_micros() / SLOT.as_micros()) as usize + 1;
        Self { last: None, recent: VecDeque::new(), slots: vec![0; slots], count: 0, time: Duration::ZERO, worst: Duration::ZERO }
    }
}

impl Frames {
    pub fn push(&mut self, now: Instant) {
        let Some(last) = self.last.replace(now) else { return };
        let gap = now.saturating_duration_since(last);
        if gap > PAUSE {
            self.recent.clear();
            return;
        }
        self.recent.push_back((now, gap));
        while self.recent.front().is_some_and(|(at, _)| now.saturating_duration_since(*at) > RECENT) {
            self.recent.pop_front();
        }
        self.slots[(gap.as_micros() / SLOT.as_micros()) as usize] += 1;
        self.count += 1;
        self.time += gap;
        self.worst = self.worst.max(gap);
    }

    /// Se dejó de mirar el juego: el hueco hasta la próxima imagen no cuenta.
    pub fn pause(&mut self) {
        self.last = None;
        self.recent.clear();
    }

    pub fn live(&self, now: Instant) -> Live {
        // El último segundo manda en los FPS; si el juego se para, bajan solos.
        let second: Vec<Duration> = self
            .recent
            .iter()
            .rev()
            .take_while(|(at, _)| now.saturating_duration_since(*at) <= Duration::from_secs(1))
            .map(|(_, gap)| *gap)
            .collect();
        let time: Duration = second.iter().sum();
        if time.is_zero() {
            return Live::default();
        }
        let waiting = self.last.map_or(Duration::ZERO, |l| now.saturating_duration_since(l));
        let mean = (time.as_secs_f32() / second.len() as f32).max(waiting.as_secs_f32());
        let mut gaps: Vec<Duration> = self.recent.iter().map(|(_, gap)| *gap).collect();
        let slow = gaps.len().div_ceil(100);
        gaps.select_nth_unstable_by(slow - 1, |a, b| b.cmp(a));
        let slowest: Duration = gaps[..slow].iter().sum();
        Live { fps: 1. / mean, low: slow as f32 / slowest.as_secs_f32(), ms: mean * 1000. }
    }

    pub fn total(&self) -> Total {
        if self.count == 0 || self.time.is_zero() {
            return Total::default();
        }
        let slow = self.count.div_ceil(100);
        let (mut left, mut time) = (slow, 0f64);
        for (slot, n) in self.slots.iter().enumerate().rev().filter(|(_, n)| **n > 0) {
            let n = u64::from(*n).min(left);
            time += n as f64 * (slot as f64 + 0.5) * SLOT.as_secs_f64();
            left -= n;
            if left == 0 {
                break;
            }
        }
        let seconds = self.time.as_secs_f64();
        Total {
            frames: self.count,
            seconds,
            fps: self.count as f64 / seconds,
            low: slow as f64 / time,
            worst_ms: self.worst.as_secs_f64() * 1000.,
        }
    }
}

/// Cómo va el equipo. Lo que no tiene sensor no se enseña.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Load {
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub gpu_mhz: Option<u32>,
    pub temp: Option<f32>,
}

/// Lee los sensores; `root` es `/` salvo en las pruebas.
pub struct Sensors {
    root: PathBuf,
    /// Archivos que hay en este equipo, buscados una vez.
    temp: Option<PathBuf>,
    /// Intel: tiempo que la GPU lleva apagada, en ms.
    rest: Option<PathBuf>,
    /// AMD: uso ya calculado.
    busy: Option<PathBuf>,
    mhz: Option<PathBuf>,
    cpu_before: Option<(u64, u64)>,
    rest_before: Option<(u64, Instant)>,
}

fn number<T: std::str::FromStr>(path: &Path) -> Option<T> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    found.sort();
    found
}

impl Sensors {
    pub fn find(root: &Path) -> Self {
        let named = |dir: &str, file: &str, names: &[&str]| {
            children(&root.join(dir)).into_iter().find(|p| fs::read_to_string(p.join(file)).is_ok_and(|n| names.contains(&n.trim())))
        };
        let temp = named("sys/class/hwmon", "name", &["coretemp", "k10temp", "zenpower"])
            .map(|p| p.join("temp1_input"))
            .or_else(|| named("sys/class/thermal", "type", &["x86_pkg_temp"]).map(|p| p.join("temp")));
        let cards = children(&root.join("sys/class/drm"));
        let first = |files: &[&str]| cards.iter().flat_map(|c| files.iter().map(|f| c.join(f))).find(|p| p.exists());
        // La frecuencia de una AMD está en su propio sensor, en Hz.
        let amd = cards.iter().flat_map(|c| children(&c.join("device/hwmon"))).map(|h| h.join("freq1_input")).find(|p| p.exists());
        Self {
            temp,
            rest: first(&["gt/gt0/rc6_residency_ms", "power/rc6_residency_ms"]),
            busy: first(&["device/gpu_busy_percent"]),
            mhz: first(&["gt/gt0/rps_act_freq_mhz", "gt_act_freq_mhz"]).or(amd),
            root: root.to_path_buf(),
            cpu_before: None,
            rest_before: None,
        }
    }

    pub fn read(&mut self, now: Instant) -> Load {
        let ticks = fs::read_to_string(self.root.join("proc/stat")).ok().and_then(|t| cpu_ticks(&t));
        let cpu = match (ticks, self.cpu_before) {
            (Some((total, idle)), Some((t, i))) if total > t => {
                Some(100. * (1. - idle.saturating_sub(i) as f32 / (total - t) as f32).clamp(0., 1.))
            }
            _ => None,
        };
        self.cpu_before = ticks;
        let rest = self.rest.as_deref().and_then(number::<u64>).map(|ms| (ms, now));
        let gpu = self.busy.as_deref().and_then(number::<f32>).or_else(|| {
            let ((ms, at), (before, then)) = (rest?, self.rest_before?);
            let passed = at.saturating_duration_since(then).as_secs_f32() * 1000.;
            (passed > 0.).then(|| 100. * (1. - ms.saturating_sub(before) as f32 / passed).clamp(0., 1.))
        });
        self.rest_before = rest;
        let mhz = self.mhz.as_deref().and_then(number::<u64>).map(|v| if v > 100_000 { v / 1_000_000 } else { v } as u32);
        Load { cpu, gpu, gpu_mhz: mhz.filter(|m| *m > 0), temp: self.temp.as_deref().and_then(number::<f32>).map(|t| t / 1000.) }
    }

    /// Lo leído antes ya no sirve para comparar.
    pub fn forget(&mut self) {
        self.cpu_before = None;
        self.rest_before = None;
    }
}

/// Tiempo total y parado de todos los procesadores.
fn cpu_ticks(stat: &str) -> Option<(u64, u64)> {
    let f: Vec<u64> = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().take(8).filter_map(|v| v.parse().ok()).collect();
    Some((f.iter().sum(), f.get(3)? + f.get(4)?))
}

const WHITE: Color = Color { r: 1., g: 1., b: 1., a: 1. };
const HEIGHT: f32 = 30.;

/// Cada dato: etiqueta, valor, unidad y el valor más ancho posible, para que la píldora
/// no cambie de tamaño con cada número.
fn cells(live: Live, load: Option<Load>) -> Vec<(&'static str, String, &'static str, &'static str)> {
    let whole = |v: f32| if v > 0. { format!("{:.0}", v.min(9999.)) } else { "–".into() };
    let mut cells = vec![("", whole(live.fps), "FPS", "000")];
    if let Some(load) = load {
        cells.push(("1%", whole(live.low), "", "000"));
        cells.push(("", if live.ms > 0. { format!("{:.1}", live.ms.min(999.)) } else { "–".into() }, "ms", "00.0"));
        cells.extend(load.cpu.map(|v| ("CPU", format!("{v:.0}"), "%", "100")));
        cells.extend(load.gpu.map(|v| ("GPU", format!("{v:.0}"), "%", "100")));
        cells.extend(load.gpu_mhz.map(|v| (if load.gpu.is_some() { "" } else { "GPU" }, v.to_string(), "MHz", "0000")));
        cells.extend(load.temp.map(|v| ("", format!("{v:.0}"), "°", "00")));
    }
    cells
}

/// Píldora del medidor. Con `load`, la vista completa.
pub fn draw(live: Live, load: Option<Load>, text: &mut dyn TextPainter) -> Canvas {
    let style = |size_px, weight, alpha| TextStyle { size_px, weight, display: false, color: WHITE.with_alpha(alpha) };
    let (value, small) = (style(15., 700., 1.), style(11., 600., 0.62));
    let cells = cells(live, load);
    let (gap, inner, pad) = (14., 4., 12.);
    // Ancho de etiqueta, valor y unidad; solo ocupa sitio lo que tiene texto.
    let widths: Vec<[f32; 3]> = cells
        .iter()
        .map(|(label, now, unit, widest)| {
            let mut side = |t: &str| if t.is_empty() { 0. } else { text.measure(t, small) + inner };
            let sides = [side(label), side(unit)];
            [sides[0], text.measure(now, value).max(text.measure(widest, value)), sides[1]]
        })
        .collect();
    let width = widths.iter().flatten().sum::<f32>() + gap * (cells.len() - 1) as f32 + pad * 2.;
    let mut canvas = Canvas::new(width.ceil() as usize, HEIGHT as usize);
    let pill = Rect::new(0., 0., width.ceil(), HEIGHT);
    canvas.fill_rounded(pill, HEIGHT / 2., Color { r: 0.03, g: 0.03, b: 0.05, a: 0.66 });
    canvas.stroke_rounded(pill, HEIGHT / 2., 1., WHITE.with_alpha(0.12));
    let mut x = pad;
    for ((label, now, unit, _), [label_w, value_w, unit_w]) in cells.iter().zip(widths) {
        text.draw(&mut canvas, x, 19.5, label, small);
        x += label_w;
        // Los números se apoyan a la derecha: no bailan al cambiar de cifras.
        let own = text.measure(now, value);
        text.draw(&mut canvas, x + value_w - own, 20.5, now, value);
        x += value_w;
        text.draw(&mut canvas, x + inner, 19.5, unit, small);
        x += unit_w + gap;
    }
    canvas
}

/// Ventanas que la biblioteca de juegos conoce: `yes <app_id>` o `no <app_id>`.
pub fn windows_path(home: &Path) -> PathBuf {
    home.join(".cache/cairn/games/windows")
}

/// Ventanas de juegos de Windows: las de Steam (`steam_app_<id>`) y las de otros lanzadores.
pub fn windows_game(app: &str) -> bool {
    app.starts_with("steam_app_") || app.to_ascii_lowercase().ends_with(".exe")
}

/// ¿Es de un juego la ventana `app`? `None` si la biblioteca no la conoce.
pub fn known_window(home: &Path, app: &str) -> Option<bool> {
    let text = fs::read_to_string(windows_path(home)).ok()?;
    text.lines().filter_map(|l| l.split_once(' ')).find(|(_, name)| name.eq_ignore_ascii_case(app)).map(|(word, _)| word == "yes")
}

/// Resumen de una partida: una línea JSON.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Session {
    pub app: String,
    pub title: String,
    /// Segundos desde 1970 en que empezó.
    pub started: u64,
    pub total: Total,
    pub size: (i32, i32),
    /// Lo más caliente que estuvo el procesador, en grados.
    pub hottest: Option<f32>,
    /// Uso medio.
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
}

/// `~/.local/state/cairn/games/sessions.jsonl`.
pub fn sessions_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state/cairn/games/sessions.jsonl"))
}

impl Session {
    fn line(&self, root: &Path) -> String {
        let quoted = |text: &str| {
            let mut out = String::from("\"");
            for c in text.chars() {
                match c {
                    '"' | '\\' => out.extend(['\\', c]),
                    c if u32::from(c) < 32 => out.push(' '),
                    c => out.push(c),
                }
            }
            out + "\""
        };
        let one = |v: Option<f32>| v.map_or("null".into(), |v| format!("{v:.0}"));
        let kernel = fs::read_to_string(root.join("proc/sys/kernel/osrelease")).unwrap_or_default();
        let power = fs::read_to_string(root.join("sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference")).unwrap_or_default();
        format!(
            "{{\"app\":{},\"title\":{},\"started\":{},\"seconds\":{:.1},\"frames\":{},\"fps\":{:.1},\"low\":{:.1},\"worst_ms\":{:.1},\"width\":{},\"height\":{},\"cpu\":{},\"gpu\":{},\"hottest\":{},\"kernel\":{},\"ntsync\":{},\"power\":{}}}",
            quoted(&self.app), quoted(&self.title), self.started, self.total.seconds, self.total.frames, self.total.fps, self.total.low, self.total.worst_ms,
            self.size.0, self.size.1, one(self.cpu), one(self.gpu), one(self.hottest),
            quoted(kernel.trim()), root.join("dev/ntsync").exists(), quoted(power.trim()),
        )
    }

    /// Añade la partida a las guardadas y olvida las más viejas.
    pub fn save(&self, path: &Path, root: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let before = fs::read_to_string(path).unwrap_or_default();
        let mut lines: Vec<&str> = before.lines().collect();
        let line = self.line(root);
        lines.push(&line);
        let kept = lines[lines.len().saturating_sub(KEPT)..].join("\n") + "\n";
        let fresh = path.with_extension("jsonl.tmp");
        fs::write(&fresh, kept)?;
        fs::rename(fresh, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    fn feed(frames: &mut Frames, start: Instant, gaps: &[u64]) -> Instant {
        frames.push(start);
        gaps.iter().fold(start, |at, ms| {
            let at = at + Duration::from_millis(*ms);
            frames.push(at);
            at
        })
    }

    #[test]
    fn cuenta_las_imagenes_y_el_uno_por_ciento_mas_lento() {
        let mut frames = Frames::default();
        // 198 imágenes a 20 ms y dos tirones de 100 ms: 200 imágenes, el 1 % son esos dos.
        let mut gaps = vec![20; 200];
        (gaps[50], gaps[60]) = (100, 100);
        let end = feed(&mut frames, Instant::now(), &gaps);
        let live = frames.live(end);
        assert!((live.fps - 50.).abs() < 0.5 && (live.ms - 20.).abs() < 0.1, "{live:?}");
        assert!((live.low - 10.).abs() < 0.1, "{live:?}");
        let total = frames.total();
        assert_eq!(total.frames, 200);
        assert!((total.fps - 200. / 4.16).abs() < 0.1 && (total.low - 10.).abs() < 0.1, "{total:?}");
        assert!((total.worst_ms - 100.).abs() < 0.1);
    }

    #[test]
    fn una_pausa_no_es_un_tiron_y_parado_baja() {
        let mut frames = Frames::default();
        let end = feed(&mut frames, Instant::now(), &[10; 100]);
        assert!((frames.live(end + Duration::from_millis(500)).fps - 2.).abs() < 0.1, "medio segundo sin imágenes");
        assert_eq!(frames.live(end + Duration::from_secs(3)), Live::default());
        frames.push(end + Duration::from_secs(5));
        frames.pause();
        frames.push(end + Duration::from_secs(6));
        assert_eq!(frames.total().frames, 100);
        assert!(frames.total().worst_ms < 11.);
        assert_eq!(Frames::default().total(), Total::default());
    }

    #[test]
    fn lee_los_sensores_que_haya() {
        let root = std::env::temp_dir().join(format!("cairn-meter-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let now = Instant::now();
        assert_eq!(Sensors::find(&root).read(now), Load::default(), "sin sensores no se inventa nada");
        write("proc/stat", "cpu  100 0 100 700 100 0 0 0 0 0\n");
        write("sys/class/hwmon/hwmon0/name", "nvme\n");
        write("sys/class/hwmon/hwmon1/name", "coretemp\n");
        write("sys/class/hwmon/hwmon1/temp1_input", "81000\n");
        write("sys/class/drm/card0/gt/gt0/rc6_residency_ms", "5000\n");
        write("sys/class/drm/card0/gt/gt0/rps_act_freq_mhz", "1250\n");
        let mut sensors = Sensors::find(&root);
        let first = sensors.read(now);
        assert_eq!((first.cpu, first.gpu, first.gpu_mhz, first.temp), (None, None, Some(1250), Some(81.)));
        write("proc/stat", "cpu  150 0 125 720 105 0 0 0 0 0\n");
        write("sys/class/drm/card0/gt/gt0/rc6_residency_ms", "5100\n");
        let next = sensors.read(now + Duration::from_secs(1));
        assert!((next.cpu.unwrap() - 75.).abs() < 0.1 && (next.gpu.unwrap() - 90.).abs() < 0.1, "{next:?}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn la_pildora_no_cambia_de_tamano_con_los_numeros() {
        let live = |fps: f32| Live { fps, low: fps * 0.7, ms: 1000. / fps };
        let load = |v| Some(Load { cpu: Some(v), gpu: Some(v), gpu_mhz: Some(1300), temp: Some(80.) });
        let width = |fps, l| draw(live(fps), l, &mut NoText).width;
        assert_eq!(width(9.6, None), width(144., None));
        assert_eq!(width(30., load(3.)), width(144., load(100.)));
        assert!(width(60., load(50.)) > width(60., None));
        assert!(draw(Live::default(), None, &mut NoText).width > 0);
    }

    #[test]
    fn guarda_la_partida_y_olvida_las_viejas() {
        let root = std::env::temp_dir().join(format!("cairn-sessions-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let path = root.join("state/games/sessions.jsonl");
        let mut session = Session { app: "Crash \"4\".exe".into(), started: 7, size: (1920, 1080), hottest: Some(81.4), ..Default::default() };
        for n in 0..KEPT as u64 + 5 {
            session.started = n;
            session.save(&path, &root).unwrap();
        }
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), KEPT);
        assert!(text.starts_with("{\"app\":\"Crash \\\"4\\\".exe\",\"title\":\"\",\"started\":5,"), "{}", text.lines().next().unwrap());
        assert!(text.contains("\"hottest\":81,") && text.contains("\"gpu\":null") && text.contains("\"ntsync\":false"));
        fs::remove_dir_all(root).unwrap();
    }
}
