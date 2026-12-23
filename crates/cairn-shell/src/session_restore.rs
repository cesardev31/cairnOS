//! Estado acotado de ventanas y cola de arranque. Nunca guarda comandos,
//! contraseñas, títulos ni contenido de documentos.
use std::{
    collections::{BTreeMap, VecDeque},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_WINDOWS: usize = 32;
const BUSY_LIMIT: Duration = Duration::from_secs(5);
/// Con menos uso que este se abren dos apps a la vez.
const CALM: u8 = 50;
/// Desde este uso no se abre otra hasta que baje.
const BUSY: u8 = 75;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub app: String,
    pub workspace: usize,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub minimized: bool,
}

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    Some(base.join("cairn/session.windows"))
}
pub fn valid_app(app: &str) -> bool {
    !app.is_empty()
        && app.len() <= 240
        && app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
pub fn encode(windows: &[Window]) -> String {
    let mut out = String::from("cairn-session-v1\n");
    for w in windows
        .iter()
        .filter(|w| valid_app(&w.app))
        .take(MAX_WINDOWS)
    {
        out += &format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            w.app,
            w.workspace,
            w.x,
            w.y,
            w.width,
            w.height,
            u8::from(w.maximized),
            u8::from(w.minimized)
        );
    }
    out
}
pub fn decode(text: &str) -> Vec<Window> {
    if text.len() > 16384 {
        return Vec::new();
    }
    let mut lines = text.lines();
    if lines.next() != Some("cairn-session-v1") {
        return Vec::new();
    }
    lines
        .filter_map(|line| {
            let f: Vec<_> = line.split('\t').collect();
            if f.len() != 8 || !valid_app(f[0]) {
                return None;
            }
            let w = Window {
                app: f[0].into(),
                workspace: f[1].parse().ok()?,
                x: f[2].parse().ok()?,
                y: f[3].parse().ok()?,
                width: f[4].parse().ok()?,
                height: f[5].parse().ok()?,
                maximized: f[6] == "1",
                minimized: f[7] == "1",
            };
            (w.workspace < 16
                && w.x.abs_diff(0) <= 100000
                && w.y.abs_diff(0) <= 100000
                && (1..=16384).contains(&w.width)
                && (1..=16384).contains(&w.height))
            .then_some(w)
        })
        .take(MAX_WINDOWS)
        .collect()
}
pub fn load(path: &Path) -> Vec<Window> {
    let mut text = String::new();
    if std::fs::File::open(path)
        .and_then(|f| f.take(16385).read_to_string(&mut text))
        .is_err()
    {
        return Vec::new();
    }
    decode(&text)
}
pub fn save(path: &Path, windows: &[Window]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("estado sin directorio"))?;
    std::fs::create_dir_all(parent)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = path.with_extension(format!("{}.{stamp}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(encode(windows).as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temp, path)?;
        std::fs::File::open(parent)?.sync_all()
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

/// Reabre las apps por orden sin saturar el equipo. Una cada vez, o dos si más
/// de la mitad de la CPU está libre; con la CPU casi llena, espera.
/// Las apps que recuperan varias ventanas por su cuenta no se lanzan otra vez.
pub struct Queue {
    pending: VecDeque<(String, usize)>,
    /// Lanzadas sin ventana todavía: app, ventanas que ya tenía y hasta cuándo esperar.
    opening: Vec<(String, usize, Instant)>,
    next: Instant,
}
impl Queue {
    pub fn new(apps: impl IntoIterator<Item = String>, now: Instant) -> Self {
        let mut counts = BTreeMap::new();
        let pending = apps
            .into_iter()
            .take(MAX_WINDOWS)
            .map(|app| {
                let count = counts.entry(app.clone()).or_insert(0);
                *count += 1;
                (app, *count)
            })
            .collect();
        Self {
            pending,
            opening: Vec::new(),
            next: now + Duration::from_secs(1),
        }
    }
    pub fn done(&self) -> bool {
        self.pending.is_empty() && self.opening.is_empty()
    }
    /// `load`: porcentaje de CPU en uso.
    pub fn tick(&mut self, now: Instant, observed: &[String], load: u8) -> Option<String> {
        let windows = |app: &str| observed.iter().filter(|id| *id == app).count();
        self.opening.retain(|(app, before, end)| windows(app) <= *before && now < *end);
        let slots = if load < CALM { 2 } else { 1 };
        // Con la CPU ocupada se espera, pero nunca para siempre.
        if self.opening.len() >= slots || now < self.next || (load >= BUSY && now < self.next + BUSY_LIMIT) {
            return None;
        }
        while let Some((app, ordinal)) = self.pending.front() {
            // Otra ventana de una app que aún abre: puede que la traiga ella sola.
            if self.opening.iter().any(|(id, ..)| id == app) {
                return None;
            }
            let (before, ordinal) = (windows(app), *ordinal);
            let (app, _) = self.pending.pop_front()?;
            if before >= ordinal {
                continue;
            }
            self.opening.push((app.clone(), before, now + Duration::from_secs(8)));
            self.next = now + Duration::from_millis(400);
            return Some(app);
        }
        None
    }
}

/// Uso de la CPU. Lee solo una línea de /proc/stat, como mucho tres veces por segundo.
#[derive(Default)]
pub struct Load {
    last: Option<(u64, u64)>,
    next: Option<Instant>,
    percent: u8,
}
impl Load {
    pub fn percent(&mut self, now: Instant) -> u8 {
        if self.next.is_some_and(|next| now < next) {
            return self.percent;
        }
        self.next = Some(now + Duration::from_millis(300));
        if let Ok(text) = std::fs::read_to_string("/proc/stat") {
            let values: Vec<u64> = text
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .skip(1)
                .take(8)
                .filter_map(|v| v.parse().ok())
                .collect();
            let total: u64 = values.iter().sum();
            let idle = values.get(3).copied().unwrap_or(0) + values.get(4).copied().unwrap_or(0);
            if let Some((previous, idle_previous)) = self.last {
                let elapsed = total.saturating_sub(previous);
                let sleeping = idle.saturating_sub(idle_previous).min(elapsed);
                self.percent = ((elapsed - sleeping) * 100).checked_div(elapsed).unwrap_or(0) as u8;
            }
            self.last = Some((total, idle));
        }
        self.percent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window() -> Window {
        Window {
            app: "org.mozilla.firefox".into(),
            workspace: 1,
            x: -1200,
            y: 34,
            width: 1000,
            height: 700,
            maximized: true,
            minimized: false,
        }
    }
    #[test]
    fn acota_estado_y_rechaza_comandos_y_geometrias_invalidas() {
        let w = window();
        assert_eq!(decode(&encode(&[w.clone()])), vec![w]);
        assert!(decode("cairn-session-v1\nsh -c bad\t0\t0\t0\t2\t2\t0\t0\n").is_empty());
        assert!(decode("cairn-session-v1\nfoot\t0\t0\t0\t999999\t2\t0\t0\n").is_empty());
        assert!(decode(&"x".repeat(17000)).is_empty());
        assert_eq!(decode(&encode(&vec![window(); 100])).len(), MAX_WINDOWS);
    }
    #[test]
    fn arranque_secuencial_sin_duplicados_y_con_presion_de_cpu() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut q = Queue::new(["browser", "browser", "foot"].map(String::from), now);
        assert_eq!(q.tick(now, &[], 10), None);
        assert_eq!(q.tick(at(1000), &[], 90), None);
        assert_eq!(q.tick(at(2000), &[], 60), Some("browser".into()));
        // La segunda ventana del navegador espera a la primera, aun con la CPU libre.
        assert_eq!(q.tick(at(3000), &[], 10), None);
        let observed = vec!["browser".into(), "browser".into()];
        assert_eq!(q.tick(at(3000), &observed, 60), Some("foot".into()));
        assert_eq!(q.tick(at(4000), &observed, 60), None);
        assert!(!q.done());
        let observed = vec!["browser".into(), "browser".into(), "foot".into()];
        assert_eq!(q.tick(at(4000), &observed, 60), None);
        assert!(q.done());
    }
    #[test]
    fn la_cpu_ocupada_retrasa_pero_no_detiene_la_cola() {
        let now = Instant::now();
        let mut q = Queue::new(["foot".to_string()], now);
        assert_eq!(q.tick(now + Duration::from_secs(5), &[], 100), None);
        assert_eq!(q.tick(now + Duration::from_secs(7), &[], 100), Some("foot".into()));
        // Una app que no llega a abrir ventana no bloquea el final.
        assert_eq!(q.tick(now + Duration::from_secs(16), &[], 0), None);
        assert!(q.done());
    }
    #[test]
    fn con_la_cpu_libre_abre_dos_y_nunca_mas() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut q = Queue::new(["a", "b", "c"].map(String::from), now);
        assert_eq!(q.tick(at(1000), &[], 10), Some("a".into()));
        assert_eq!(q.tick(at(1100), &[], 10), None);
        assert_eq!(q.tick(at(1400), &[], 60), None, "con la mitad de la CPU en uso, de una en una");
        assert_eq!(q.tick(at(1500), &[], 10), Some("b".into()));
        assert_eq!(q.tick(at(3000), &[], 0), None);
        assert_eq!(q.tick(at(3000), &["b".into()], 0), Some("c".into()));
    }
}
