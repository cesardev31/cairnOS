//! Cerrar a la fuerza un juego que no responde. Su ventana no dice de qué proceso es (las de
//! Windows y las de X11 llegan todas por el mismo servidor), así que se buscan por lo que la
//! tienda les dejó: el número de Steam, la carpeta del juego y la de Wine.
//!
//! Lo que abre un juego hereda su entorno, también el servidor X11 de la sesión si fue el
//! primero en necesitarlo: por eso no basta con el entorno para dar un proceso por suyo.
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};

/// Lo que se espera a que guarden y terminen antes de cortarlos.
const GRACE: Duration = Duration::from_secs(2);
/// De la sesión o de la tienda, nunca del juego.
const SHARED: [&str; 7] = ["xwayland-satell", "Xwayland", "steam", "steamwebhelper", "dbus-daemon", "nexus", "Nexus-x86_64.Ap"];

#[derive(Debug, Clone)]
pub struct Process {
    pid: i32,
    parent: i32,
    /// En tics desde el arranque: con el número, lo distingue de otro que lo reutilice.
    started: u64,
    name: String,
    program: PathBuf,
    order: Vec<Vec<u8>>,
    surroundings: Vec<Vec<u8>>,
}

impl Process {
    fn read(proc: &Path, pid: &str) -> Option<Self> {
        let at = proc.join(pid);
        let (parent, started, name) = stat(&std::fs::read_to_string(at.join("stat")).ok()?)?;
        let list = |file: &str| -> Vec<Vec<u8>> { std::fs::read(at.join(file)).unwrap_or_default().split(|b| *b == 0).filter(|a| !a.is_empty()).map(<[u8]>::to_vec).collect() };
        Some(Self { pid: pid.parse().ok()?, parent, started, name, program: std::fs::read_link(at.join("exe")).unwrap_or_default(), order: list("cmdline"), surroundings: list("environ") })
    }

    fn var(&self, name: &str) -> Option<&[u8]> {
        self.surroundings.iter().find_map(|v| v.strip_prefix(name.as_bytes())?.strip_prefix(b"="))
    }

    fn wine(&self) -> bool {
        self.program.file_name().is_some_and(|n| n.as_bytes().starts_with(b"wine"))
    }

    fn shared(&self) -> bool {
        SHARED.contains(&self.name.as_str()) || self.name.starts_with("cairn-")
    }

    /// La carpeta de Wine en la que trabaja.
    fn prefix(&self) -> Option<PathBuf> {
        let path = |v: &[u8]| PathBuf::from(OsStr::from_bytes(v));
        self.var("WINEPREFIX").map(path).or_else(|| Some(path(self.var("STEAM_COMPAT_DATA_PATH")?).join("pfx")))
    }
}

/// Padre, cuándo empezó y nombre. Los ya terminados no cuentan.
fn stat(text: &str) -> Option<(i32, u64, String)> {
    // El nombre va entre paréntesis y puede llevar espacios y paréntesis.
    let (head, tail) = text.rsplit_once(')')?;
    let fields: Vec<&str> = tail.split_whitespace().collect();
    if matches!(*fields.first()?, "Z" | "X") {
        return None;
    }
    Some((fields.get(1)?.parse().ok()?, fields.get(19)?.parse().ok()?, head.split_once('(')?.1.into()))
}

/// `Z:\disco\juego.exe` es `/disco/juego.exe`.
fn place(argument: &[u8]) -> PathBuf {
    let text = String::from_utf8_lossy(argument);
    let bare = text.strip_prefix(r"\\?\").unwrap_or(&text);
    match bare.strip_prefix("Z:").or(bare.strip_prefix("z:")) {
        Some(path) => path.replace('\\', "/").into(),
        None => PathBuf::from(OsStr::from_bytes(argument)),
    }
}

/// Los procesos de un juego. `ids`: los nombres de su ventana y de su ficha.
pub fn processes(proc: &Path, ids: &[&str], dir: Option<&Path>) -> Vec<Process> {
    let all: Vec<Process> = std::fs::read_dir(proc).into_iter().flatten().flatten().filter_map(|e| Process::read(proc, e.file_name().to_str().filter(|n| n.bytes().all(|b| b.is_ascii_digit()))?)).collect();
    let numbers: Vec<&[u8]> = ids.iter().filter_map(|id| id.strip_prefix("steam_app_")).filter(|n| *n != "0").map(str::as_bytes).collect();
    let steam = |p: &Process| ["SteamAppId", "SteamGameId"].iter().any(|v| p.var(v).is_some_and(|v| numbers.contains(&v)));
    let inside = |path: &Path| dir.is_some_and(|d| path.starts_with(d));
    let itself = |p: &Process| !p.shared() && (steam(p) || inside(&p.program) || (p.wine() && p.order.first().is_some_and(|a| inside(&place(a)))));
    let direct: Vec<Process> = all.iter().filter(|p| itself(p)).cloned().collect();
    if !direct.is_empty() {
        return direct;
    }
    // La tienda lo abre desde otra carpeta, pero la suya va en la orden: lo que cuelga de ahí
    // dice en qué carpeta de Wine está, y es del juego todo Wine que trabaje en ella.
    let mut related: Vec<i32> = all.iter().filter(|p| !p.shared() && p.order.iter().any(|a| inside(&place(a)))).map(|p| p.pid).collect();
    let mut at = 0;
    while let Some(pid) = related.get(at).copied() {
        related.extend(all.iter().filter(|p| p.parent == pid).map(|p| p.pid).filter(|p| !related.contains(p)).collect::<Vec<_>>());
        at += 1;
    }
    let prefixes: Vec<PathBuf> = all.iter().filter(|p| related.contains(&p.pid)).filter_map(Process::prefix).collect();
    all.iter().filter(|p| p.wine() && p.prefix().is_some_and(|own| prefixes.contains(&own))).cloned().collect()
}

/// Les pide que terminen y, a los que no hacen caso, los corta. No espera a que acabe.
pub fn force(list: Vec<Process>) {
    // Si falla es que ya terminó.
    let send = |p: &Process, signal| _ = Pid::from_raw(p.pid).map(|pid| kill_process(pid, signal));
    let alive = |p: &Process| std::fs::read_to_string(format!("/proc/{}/stat", p.pid)).ok().and_then(|s| stat(&s)).is_some_and(|(_, started, _)| started == p.started);
    std::thread::spawn(move || {
        list.iter().filter(|p| alive(p)).for_each(|p| send(p, Signal::TERM));
        let end = Instant::now() + GRACE;
        while list.iter().any(alive) {
            if Instant::now() >= end {
                list.iter().filter(|p| alive(p)).for_each(|p| send(p, Signal::KILL));
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("cairn-cierre-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn add(&self, (pid, parent): (i32, i32), name: &str, program: &str, order: &[&str], vars: &[&str]) {
            let at = self.0.join(pid.to_string());
            std::fs::create_dir_all(&at).unwrap();
            let zeros = ["0"; 17].join(" ");
            std::fs::write(at.join("stat"), format!("{pid} ({name}) S {parent} {zeros} 9 0")).unwrap();
            std::fs::write(at.join("cmdline"), order.join("\0") + "\0").unwrap();
            std::fs::write(at.join("environ"), vars.join("\0") + "\0").unwrap();
            std::os::unix::fs::symlink(program, at.join("exe")).unwrap();
        }
        fn of(&self, ids: &[&str], dir: Option<&str>) -> Vec<i32> {
            let mut pids: Vec<i32> = processes(&self.0, ids, dir.map(Path::new)).iter().map(|p| p.pid).collect();
            pids.sort();
            pids
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn los_de_nexus_y_nada_de_la_sesion() {
        let t = Tree::new("nexus");
        let halo = ["WINEPREFIX=/n/compatdata/Halo/pfx/", "SteamAppId=0"];
        let wine = "/n/files/lib/wine/i386-unix/wine64-preloader";
        t.add((10, 1), "nexus", "/tmp/nexus", &["nexus"], &[]);
        t.add((11, 10), "11", "/n/xodus-cli", &["cli", "run", "/juegos/Halo"], &[]);
        t.add((12, 11), "nexus-rust-prot", "/tmp/nexus", &["runner", "/juegos/.cadena/halo.exe"], &[]);
        t.add((13, 12), "python3", "/usr/bin/python3", &["python3", "proton"], &["STEAM_COMPAT_DATA_PATH=/n/compatdata/Halo"]);
        t.add((20, 1), "halo.exe", wine, &["Z:\\juegos\\.cadena\\halo.exe"], &halo);
        t.add((21, 1), "wineserver", "/n/files/bin/wineserver", &["wineserver"], &halo[..1]);
        // Heredó el entorno de Halo por ser el primero que necesitó X11.
        t.add((30, 1), "xwayland-satell", "/usr/bin/xwayland-satellite", &["xwayland-satellite", ":20"], &halo);
        t.add((31, 30), "Xwayland", "/usr/bin/Xwayland", &["Xwayland"], &halo);
        t.add((40, 1), "otro.exe", wine, &["Z:\\juegos\\Otro\\otro.exe"], &["WINEPREFIX=/n/compatdata/Otro/pfx"]);
        // Una terminal en la carpeta.
        t.add((50, 1), "zsh", "/usr/bin/zsh", &["zsh"], &[]);
        assert_eq!(t.of(&["steam_app_0", "nexus-9N"], Some("/juegos/Halo")), [20, 21]);
        assert_eq!(t.of(&["steam_app_0", "nexus-9X"], Some("/juegos/Otro")), [40]);
        assert!(t.of(&["steam_app_0"], None).is_empty(), "sin saber cuál es, ninguno");
    }

    #[test]
    fn los_de_steam_por_su_numero() {
        let t = Tree::new("steam");
        t.add((10, 1), "steam", "/app/steam", &["steam"], &["SteamAppId=7"]);
        t.add((11, 10), "reaper", "/app/reaper", &["reaper"], &["SteamAppId=7"]);
        t.add((12, 11), "metro", "/juegos/Metro/metro", &["./metro"], &["SteamGameId=7"]);
        t.add((13, 10), "otro", "/juegos/Otro/otro", &["./otro"], &["SteamAppId=70"]);
        assert_eq!(t.of(&["steam_app_7"], Some("/juegos/Metro")), [11, 12]);
        assert_eq!(t.of(&["steam_app_70"], None), [13]);
    }

    /// Con `CLOSING_DIR=<carpeta de un juego abierto>`, lo que se cerraría. No cierra nada.
    #[test]
    #[ignore = "necesita un juego abierto"]
    fn lo_que_se_cerraria() {
        let dir = std::env::var_os("CLOSING_DIR").expect("CLOSING_DIR");
        for p in processes(Path::new("/proc"), &["steam_app_0"], Some(Path::new(&dir))) {
            println!("{} {} {}", p.pid, p.name, p.program.display());
        }
    }

    #[test]
    fn corta_al_que_no_hace_caso() {
        let mut child = std::process::Command::new("sh").args(["-c", "trap '' TERM; while :; do sleep 0.1; done"]).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        force(vec![Process::read(Path::new("/proc"), &child.id().to_string()).unwrap()]);
        let begin = Instant::now();
        child.wait().unwrap();
        assert!(begin.elapsed() >= Duration::from_secs(1), "antes se le deja terminar");
    }
}
