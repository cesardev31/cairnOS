//! Estado acotado de ventanas y cola de arranque. Nunca guarda comandos,
//! contraseñas, títulos ni contenido de documentos. De la Terminal se guardan
//! además sus pestañas y la carpeta de cada una.
use std::{
    collections::{BTreeMap, VecDeque},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_WINDOWS: usize = 32;
/// Una ruta más larga no se guarda: esa Terminal vuelve en la carpeta personal.
const MAX_DIRECTORY: usize = 1024;
const MAX_FILE: usize = 128 * 1024;
pub const TERMINAL: &str = "org.cairnos.Terminal";
const BUSY_LIMIT: Duration = Duration::from_secs(5);
/// Con menos uso que este se abren dos apps a la vez.
const CALM: u8 = 50;
/// Desde este uso no se abre otra hasta que baje.
const BUSY: u8 = 75;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Window {
    pub app: String,
    pub workspace: usize,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub minimized: bool,
    /// Ventanas con el mismo número comparten marco; 0, va sola. La primera de
    /// la lista es la pestaña que se veía.
    pub group: u32,
    /// Lugar entre las pestañas de su grupo.
    pub tab: usize,
    /// Carpeta de la Terminal.
    pub directory: Option<PathBuf>,
}

/// Shell de la Terminal `foot`. `shell` recuerda su proceso: buscarlo recorre
/// `/proc`, y solo hace falta la primera vez.
fn shell_process(foot: i32, shell: &mut Option<i32>) -> Option<i32> {
    let child_of_foot = |pid: i32| {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse::<i32>().ok())
            == Some(foot)
    };
    if !shell.is_some_and(child_of_foot) {
        // El más antiguo es el shell; los otros son atajos de foot que duran un momento.
        *shell = std::fs::read_dir("/proc")
            .ok()?
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .filter(|pid| child_of_foot(*pid))
            .min();
    }
    *shell
}

/// Carpeta en la que está el shell de la Terminal `foot`.
pub fn shell_directory(foot: i32, shell: &mut Option<i32>) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{}/cwd", shell_process(foot, shell)?)).ok().filter(|path| path.is_absolute())
}

/// Programa en marcha en la Terminal `foot`; `None` si el shell espera órdenes.
pub fn running_program(foot: i32, shell: &mut Option<i32>) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", shell_process(foot, shell)?)).ok()?;
    let program = foreground_group(&stat)?;
    let name = std::fs::read_to_string(format!("/proc/{program}/comm")).ok()?;
    Some(name.trim().to_string()).filter(|name| !name.is_empty())
}
/// Grupo que ocupa la terminal, si no es el del propio proceso de `stat`.
fn foreground_group(stat: &str) -> Option<i32> {
    let fields: Vec<i32> = stat.rsplit_once(')')?.1.split_whitespace().skip(1).take(5).filter_map(|f| f.parse().ok()).collect();
    // ppid, pgrp, session, tty_nr y tpgid.
    let [_, own, _, _, front] = fields[..] else { return None };
    (front > 0 && front != own).then_some(front)
}

/// Carpeta con la que se abrió la Terminal `foot`, según sus argumentos.
pub fn requested_directory(foot: i32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    std::fs::read(format!("/proc/{foot}/cmdline"))
        .ok()?
        .split(|b| *b == 0)
        .filter_map(|arg| arg.strip_prefix(DIRECTORY_ARGUMENT.as_bytes()))
        .next_back()
        .map(|path| std::ffi::OsStr::from_bytes(path).into())
}
const DIRECTORY_ARGUMENT: &str = "--working-directory=";
/// Argumento para abrir la Terminal en `directory`, si aún existe.
pub fn directory_argument(directory: &Path) -> Option<std::ffi::OsString> {
    directory.is_dir().then(|| {
        let mut argument = std::ffi::OsString::from(DIRECTORY_ARGUMENT);
        argument.push(directory);
        argument
    })
}

/// Una ruta en una columna: los separadores, los controles y `%` van en hexadecimal.
fn encode_directory(directory: Option<&Path>) -> String {
    use std::os::unix::ffi::OsStrExt;
    let bytes = directory.map_or(&b""[..], |d| d.as_os_str().as_bytes());
    if bytes.len() > MAX_DIRECTORY {
        return String::new();
    }
    bytes
        .iter()
        .map(|b| if (b' '..=b'~').contains(b) && *b != b'%' { char::from(*b).to_string() } else { format!("%{b:02x}") })
        .collect()
}
fn decode_directory(text: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, tail)) = rest.split_first() {
        rest = tail;
        if *first == b'%' {
            bytes.push(u8::from_str_radix(std::str::from_utf8(rest.get(..2)?).ok()?, 16).ok()?);
            rest = &rest[2..];
        } else {
            bytes.push(*first);
        }
    }
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    (path.is_absolute() && path.as_os_str().len() <= MAX_DIRECTORY && !path.as_os_str().as_encoded_bytes().contains(&0)).then_some(path)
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
    let mut out = String::from("cairn-session-v2\n");
    for w in windows
        .iter()
        .filter(|w| valid_app(&w.app))
        .take(MAX_WINDOWS)
    {
        out += &format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            w.app,
            w.workspace,
            w.x,
            w.y,
            w.width,
            w.height,
            u8::from(w.maximized),
            u8::from(w.minimized),
            w.group,
            w.tab,
            encode_directory(w.directory.as_deref())
        );
    }
    out
}
pub fn decode(text: &str) -> Vec<Window> {
    if text.len() > MAX_FILE {
        return Vec::new();
    }
    let mut lines = text.lines();
    // La primera versión no tenía las tres últimas columnas.
    let columns = match lines.next() {
        Some("cairn-session-v1") => 8,
        Some("cairn-session-v2") => 11,
        _ => return Vec::new(),
    };
    lines
        .filter_map(|line| {
            let f: Vec<_> = line.split('\t').collect();
            if f.len() != columns || !valid_app(f[0]) {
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
                group: f.get(8).map_or(Ok(0), |v| v.parse()).ok()?,
                tab: f.get(9).map_or(Ok(0), |v| v.parse()).ok()?,
                directory: f.get(10).and_then(|v| decode_directory(v)),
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
        .and_then(|f| f.take(MAX_FILE as u64 + 1).read_to_string(&mut text))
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

/// Lo que la cola pide abrir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub app: String,
    pub directory: Option<PathBuf>,
    /// Pestaña de una ventana anterior: no aparece sola, así que no se espera.
    pub tab: bool,
    /// Ventanas que la app tendrá al llegar a esta. Las Terminales no traen
    /// otras por su cuenta: cada una se pide siempre.
    ordinal: usize,
}
impl Launch {
    /// `ids`: la app de cada ventana en el catálogo, si está instalada.
    pub fn list<'a>(windows: impl IntoIterator<Item = (&'a Window, String)>) -> Vec<Self> {
        let mut counts = BTreeMap::new();
        let mut groups = std::collections::BTreeSet::new();
        windows
            .into_iter()
            .take(MAX_WINDOWS)
            .map(|(w, app)| {
                let count = counts.entry(app.clone()).or_insert(0);
                *count += 1;
                Self {
                    ordinal: if w.app == TERMINAL { usize::MAX } else { *count },
                    tab: w.group != 0 && !groups.insert(w.group),
                    directory: w.directory.clone(),
                    app,
                }
            })
            .collect()
    }
}

/// Reabre las apps por orden sin saturar el equipo. Una cada vez, o dos si más
/// de la mitad de la CPU está libre; con la CPU casi llena, espera.
/// Las apps que recuperan varias ventanas por su cuenta no se lanzan otra vez.
pub struct Queue {
    pending: VecDeque<Launch>,
    /// Lanzadas sin ventana todavía: app, ventanas que ya tenía y hasta cuándo esperar.
    opening: Vec<(String, usize, Instant)>,
    next: Instant,
}
impl Queue {
    pub fn new(pending: Vec<Launch>, now: Instant) -> Self {
        Self {
            pending: pending.into(),
            opening: Vec::new(),
            next: now + Duration::from_secs(1),
        }
    }
    pub fn done(&self) -> bool {
        self.pending.is_empty() && self.opening.is_empty()
    }
    /// `load`: porcentaje de CPU en uso.
    pub fn tick(&mut self, now: Instant, observed: &[String], load: u8) -> Option<Launch> {
        let windows = |app: &str| observed.iter().filter(|id| *id == app).count();
        self.opening.retain(|(app, before, end)| windows(app) <= *before && now < *end);
        let slots = if load < CALM { 2 } else { 1 };
        // Con la CPU ocupada se espera, pero nunca para siempre.
        if self.opening.len() >= slots || now < self.next || (load >= BUSY && now < self.next + BUSY_LIMIT) {
            return None;
        }
        while let Some(next) = self.pending.front() {
            // Otra ventana de una app que aún abre: puede que la traiga ella sola.
            if self.opening.iter().any(|(id, ..)| *id == next.app) {
                return None;
            }
            let launch = self.pending.pop_front()?;
            let before = windows(&launch.app);
            if before >= launch.ordinal {
                continue;
            }
            if !launch.tab {
                self.opening.push((launch.app.clone(), before, now + Duration::from_secs(8)));
            }
            self.next = now + Duration::from_millis(400);
            return Some(launch);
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
            ..Window::default()
        }
    }
    fn queue(apps: &[&str], now: Instant) -> Queue {
        let w = window();
        Queue::new(Launch::list(apps.iter().map(|a| (&w, a.to_string()))), now)
    }
    fn open(q: &mut Queue, now: Instant, observed: &[String], load: u8) -> String {
        q.tick(now, observed, load).map(|l| l.app).unwrap_or_default()
    }
    #[test]
    fn el_programa_en_marcha_es_el_que_ocupa_la_terminal() {
        assert_eq!(foreground_group("10 (mi (sh) x) S 9 10 10 34816 10 4194304"), None);
        assert_eq!(foreground_group("10 (sh) S 9 10 10 34816 25 4194304"), Some(25));
        assert_eq!(foreground_group("10 (sh) S 9 10 10 0 -1 4194304"), None);
        assert_eq!(foreground_group("roto"), None);
    }

    #[test]
    fn acota_estado_y_rechaza_comandos_y_geometrias_invalidas() {
        let w = window();
        assert_eq!(decode(&encode(&[w.clone()])), vec![w]);
        assert!(decode("cairn-session-v1\nsh -c bad\t0\t0\t0\t2\t2\t0\t0\n").is_empty());
        assert!(decode("cairn-session-v1\nfoot\t0\t0\t0\t999999\t2\t0\t0\n").is_empty());
        assert!(decode(&("cairn-session-v1\n".to_string() + &"x".repeat(MAX_FILE))).is_empty());
        assert_eq!(decode(&encode(&vec![window(); 100])).len(), MAX_WINDOWS);
    }
    #[test]
    fn arranque_secuencial_sin_duplicados_y_con_presion_de_cpu() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut q = queue(&["browser", "browser", "foot"], now);
        assert_eq!(open(&mut q, now, &[], 10), "");
        assert_eq!(open(&mut q, at(1000), &[], 90), "");
        assert_eq!(open(&mut q, at(2000), &[], 60), "browser");
        // La segunda ventana del navegador espera a la primera, aun con la CPU libre.
        assert_eq!(open(&mut q, at(3000), &[], 10), "");
        let observed = vec!["browser".into(), "browser".into()];
        assert_eq!(open(&mut q, at(3000), &observed, 60), "foot");
        assert_eq!(open(&mut q, at(4000), &observed, 60), "");
        assert!(!q.done());
        let observed = vec!["browser".into(), "browser".into(), "foot".into()];
        assert_eq!(open(&mut q, at(4000), &observed, 60), "");
        assert!(q.done());
    }
    #[test]
    fn la_cpu_ocupada_retrasa_pero_no_detiene_la_cola() {
        let now = Instant::now();
        let mut q = queue(&["foot"], now);
        assert_eq!(open(&mut q, now + Duration::from_secs(5), &[], 100), "");
        assert_eq!(open(&mut q, now + Duration::from_secs(7), &[], 100), "foot");
        // Una app que no llega a abrir ventana no bloquea el final.
        assert_eq!(open(&mut q, now + Duration::from_secs(16), &[], 0), "");
        assert!(q.done());
    }
    #[test]
    fn con_la_cpu_libre_abre_dos_y_nunca_mas() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut q = queue(&["a", "b", "c"], now);
        assert_eq!(open(&mut q, at(1000), &[], 10), "a");
        assert_eq!(open(&mut q, at(1100), &[], 10), "");
        assert_eq!(open(&mut q, at(1400), &[], 60), "", "con la mitad de la CPU en uso, de una en una");
        assert_eq!(open(&mut q, at(1500), &[], 10), "b");
        assert_eq!(open(&mut q, at(3000), &[], 0), "");
        assert_eq!(open(&mut q, at(3000), &["b".into()], 0), "c");
    }
    fn terminal(group: u32, tab: usize, directory: &str) -> Window {
        Window { app: TERMINAL.into(), group, tab, directory: Some(directory.into()), ..window() }
    }
    #[test]
    fn las_carpetas_raras_vuelven_iguales_y_las_falsas_no() {
        for directory in ["/home/a b/50% ñandú", "/tmp/uno\tdos\ntres"] {
            let w = terminal(3, 2, directory);
            assert_eq!(decode(&encode(std::slice::from_ref(&w))), vec![w]);
        }
        let long = terminal(0, 0, &format!("/{}", "x".repeat(2000)));
        assert_eq!(decode(&encode(&[long]))[0].directory, None);
        for bad in ["relativa", "/a%0", "/a%zz", "/a%00b", ""] {
            assert_eq!(decode_directory(bad), None, "{bad}");
        }
    }
    #[test]
    fn lee_el_archivo_de_la_version_anterior() {
        let old = decode("cairn-session-v1\nfoot\t0\t1\t2\t30\t40\t0\t1\n");
        assert_eq!((old[0].width, old[0].minimized, old[0].group, &old[0].directory), (30, true, 0, &None));
    }
    #[test]
    fn las_pestanas_esperan_a_su_ventana_y_no_se_esperan_a_ellas() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let windows = [terminal(1, 1, "/a"), terminal(1, 0, "/b"), terminal(0, 0, "/c")];
        let mut q = Queue::new(Launch::list(windows.iter().map(|w| (w, "terminal".to_string()))), now);
        let visible = vec!["terminal".to_string()];
        let first = q.tick(at(1000), &[], 0).unwrap();
        assert_eq!((first.directory, first.tab), (Some("/a".into()), false));
        assert_eq!(q.tick(at(2000), &[], 0), None, "la pestaña necesita el marco");
        let second = q.tick(at(2000), &visible, 0).unwrap();
        assert_eq!((second.directory, second.tab), (Some("/b".into()), true));
        // La pestaña no suma ventanas, y la siguiente se abre igual.
        assert_eq!(q.tick(at(2400), &visible, 0).unwrap().directory, Some("/c".into()));
    }
    #[test]
    fn sigue_la_carpeta_del_programa_hijo() {
        let mut child = std::process::Command::new("sleep").arg("5").current_dir("/usr").spawn().unwrap();
        let mut known = None;
        let me = std::process::id() as i32;
        // Otras pruebas también lanzan procesos: se fija el que interesa.
        assert!(shell_directory(me, &mut known).is_some());
        let mut known = Some(child.id() as i32);
        assert_eq!(shell_directory(me, &mut known), Some("/usr".into()));
        assert_eq!(known, Some(child.id() as i32));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(requested_directory(me), None);
        assert!(directory_argument(Path::new("/no/existe")).is_none());
        assert_eq!(directory_argument(Path::new("/usr")).unwrap(), "--working-directory=/usr");
    }
}
