//! Estado acotado de ventanas y cola de arranque. Nunca guarda comandos,
//! contraseñas, títulos ni contenido de documentos.
use std::{
    collections::{BTreeMap, VecDeque},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_WINDOWS: usize = 32;
const BUSY_LIMIT: Duration = Duration::from_secs(10);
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

/// Un proceso cada vez; espera su ventana o, como máximo, ocho segundos.
/// Las apps que recuperan varias ventanas por su cuenta no se lanzan otra vez.
pub struct Queue {
    pending: VecDeque<(String, usize)>,
    waiting: Option<(String, usize, Instant)>,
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
            waiting: None,
            next: now + Duration::from_secs(1),
        }
    }
    pub fn done(&self) -> bool {
        self.pending.is_empty() && self.waiting.is_none()
    }
    pub fn tick(&mut self, now: Instant, observed: &[String], busy: bool) -> Option<String> {
        if let Some((app, before, end)) = &self.waiting {
            if observed.iter().filter(|id| *id == app).count() <= *before && now < *end {
                return None;
            }
            self.waiting = None;
        }
        // Con la CPU ocupada se espera, pero no más de diez segundos por app.
        if now < self.next || (busy && now < self.next + BUSY_LIMIT) {
            return None;
        }
        while let Some((app, ordinal)) = self.pending.pop_front() {
            let before = observed.iter().filter(|id| **id == app).count();
            if before >= ordinal {
                continue;
            }
            self.waiting = Some((app.clone(), before, now + Duration::from_secs(8)));
            self.next = now + Duration::from_millis(750);
            return Some(app);
        }
        None
    }
}

/// Lee solo una línea de /proc/stat, como máximo una vez por segundo.
#[derive(Default)]
pub struct Load {
    last: Option<(u64, u64)>,
    next: Option<Instant>,
    busy: bool,
}
impl Load {
    pub fn busy(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|next| now < next) {
            return self.busy;
        }
        self.next = Some(now + Duration::from_secs(1));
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
                let sleeping = idle.saturating_sub(idle_previous);
                self.busy = elapsed > 0 && sleeping * 100 < elapsed * 25;
            }
            self.last = Some((total, idle));
        }
        self.busy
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
        let mut q = Queue::new(["browser", "browser", "foot"].map(String::from), now);
        assert_eq!(q.tick(now, &[], false), None);
        assert_eq!(q.tick(now + Duration::from_secs(1), &[], true), None);
        assert_eq!(
            q.tick(now + Duration::from_secs(2), &[], false),
            Some("browser".into())
        );
        assert_eq!(q.tick(now + Duration::from_secs(3), &[], false), None);
        let observed = vec!["browser".into(), "browser".into()];
        assert_eq!(
            q.tick(now + Duration::from_secs(3), &observed, false),
            Some("foot".into())
        );
        assert_eq!(q.tick(now + Duration::from_secs(4), &observed, false), None);
        let observed = vec!["browser".into(), "browser".into(), "foot".into()];
        assert_eq!(q.tick(now + Duration::from_secs(4), &observed, false), None);
        assert!(q.done());
    }
    #[test]
    fn la_cpu_ocupada_retrasa_pero_no_detiene_la_cola() {
        let now = Instant::now();
        let mut q = Queue::new(["foot".to_string()], now);
        assert_eq!(q.tick(now + Duration::from_secs(5), &[], true), None);
        assert_eq!(q.tick(now + Duration::from_secs(12), &[], true), Some("foot".into()));
    }
}
