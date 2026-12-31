//! Al cerrar la sesión, los programas que siguen abiertos. Muchos terminan solos al
//! quedarse sin pantalla; otros se quedan colgados con sus datos retenidos, y en la
//! sesión siguiente no se dejan volver a abrir.
//!
//! Solo se cierra lo que nació en esta sesión: mismo usuario, misma sesión de procesos y
//! después de ella, y lo que haya dentro de sus contenedores. Lo que alguien separó a
//! propósito (`setsid`, `tmux`) sigue.
use std::collections::HashMap;
use std::fs;
use std::time::{Duration, Instant};

/// Programas que solo envuelven a otro: si se cierran primero, el de dentro muere sin
/// tiempo de guardar.
const WRAPPERS: [&str; 3] = ["cairn", CONTAINER, "xdg-dbus-proxy"];
/// El que crea los contenedores. Al terminar él, termina todo lo de dentro.
const CONTAINER: &str = "bwrap";

#[derive(Debug, Clone)]
struct Process {
    pid: i32,
    parent: i32,
    name: String,
    session: i32,
    /// Cuándo empezó, en tics desde el arranque.
    started: u64,
}

/// Lee `/proc/PID/stat`. Los ya terminados sin recoger no cuentan.
fn parse(text: &str) -> Option<Process> {
    // El nombre va entre paréntesis y puede llevar espacios y paréntesis.
    let (head, tail) = text.rsplit_once(')')?;
    let (pid, name) = head.split_once('(')?;
    let fields: Vec<&str> = tail.split_whitespace().collect();
    if matches!(*fields.first()?, "Z" | "X") {
        return None;
    }
    Some(Process { pid: pid.trim().parse().ok()?, parent: fields.get(1)?.parse().ok()?, name: name.into(), session: fields.get(3)?.parse().ok()?, started: fields.get(19)?.parse().ok()? })
}

fn read(pid: &str) -> Option<Process> {
    parse(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// Si es de `session`, o está en un contenedor que cuelga de ella: los programas grandes
/// abren dentro sus propias sesiones de procesos.
fn belongs(p: &Process, all: &HashMap<i32, Process>, session: i32) -> bool {
    let mut contained = false;
    let mut at = p;
    // La lista no se lee de golpe: el límite evita dar vueltas si un número se reutilizó.
    for _ in 0..64 {
        if at.session == session {
            return contained || at.pid == p.pid;
        }
        contained |= at.name == CONTAINER;
        let Some(up) = all.get(&at.parent) else { return false };
        contained |= up.name == CONTAINER;
        at = up;
    }
    false
}

/// De quién es. El dueño de `/proc/PID` no sirve: en los protegidos figura root.
fn owner(pid: i32) -> Option<u32> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().next()?.parse().ok()
}

/// Los que nacieron en `session` desde `since`, menos `spare`.
fn born_in(session: i32, since: u64, spare: &[i32]) -> Vec<Process> {
    let me = super::uid();
    let all: HashMap<i32, Process> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| read(e.file_name().to_str().filter(|n| n.bytes().all(|b| b.is_ascii_digit()))?))
        .map(|p| (p.pid, p))
        .collect();
    all.values()
        .filter(|p| p.started >= since && !spare.contains(&p.pid) && belongs(p, &all, session) && owner(p.pid) == Some(me))
        .cloned()
        .collect()
}

/// Manda `signal` a los que devuelva `who` y espera a que se vayan. Devuelve los que quedan.
fn ask(signal: i32, most: Duration, who: impl Fn() -> Vec<Process>) -> Vec<Process> {
    let asked = who();
    for p in &asked {
        super::signal(p.pid, signal);
    }
    let end = Instant::now() + most;
    loop {
        // Solo los avisados: uno nuevo se atiende en la vuelta siguiente.
        let left: Vec<Process> = who().into_iter().filter(|p| asked.iter().any(|a| (a.pid, a.started) == (p.pid, p.started))).collect();
        if left.is_empty() || Instant::now() >= end {
            return left;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn close_in(session: i32, since: u64, spare: &[i32], patience: Duration) -> Vec<Process> {
    let all = || born_in(session, since, spare);
    let apps = || all().into_iter().filter(|p| !WRAPPERS.contains(&p.name.as_str())).collect();
    let stuck = ask(libc::SIGTERM, patience, apps);
    ask(libc::SIGTERM, Duration::from_millis(500), all);
    // Uno que esté abriendo otros puede dejar alguno nuevo entre medias.
    for _ in 0..3 {
        if all().is_empty() {
            break;
        }
        ask(libc::SIGKILL, Duration::from_secs(1), all);
    }
    stuck
}

/// Cierra lo que siga abierto de esta sesión. `spare` son los servicios de apoyo, que
/// terminan después: un programa que está guardando aún puede necesitarlos.
pub fn close(spare: &[i32]) {
    let own = std::process::id() as i32;
    let Some(me) = read("self") else { return };
    let spare: Vec<i32> = spare.iter().copied().chain([own]).collect();
    for p in close_in(me.session, me.started, &spare, Duration::from_secs(4)) {
        eprintln!("cairn-session: {} ({}) no terminó y se cerró", p.name, p.pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    #[test]
    fn lee_nombres_raros_y_descarta_zombis() {
        let line = |name: &str, state: &str| format!("42 ({name}) {state} 1 40 33 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 987 0 0");
        let p = parse(&line("Web (Content) x", "S")).unwrap();
        assert_eq!((p.pid, p.parent, p.name.as_str(), p.session, p.started), (42, 1, "Web (Content) x", 33, 987));
        assert!(parse(&line("a", "Z")).is_none());
        assert!(parse("nada").is_none());
    }

    #[test]
    fn lo_de_un_contenedor_cuenta_y_lo_separado_no() {
        let table = [
            (10, 1, "cairn-shell", 5),
            (11, 10, "bwrap", 5),
            (12, 11, "orca", 12),      // otra sesión, dentro del contenedor
            (13, 12, "claude", 13),    // y otra más, dentro de esa
            (20, 10, "foot", 5),
            (21, 20, "zsh", 21),       // la terminal la cierra al irse
            (22, 21, "tmux", 22),
            (30, 10, "flatpak-portal", 5),
            (31, 30, "bwrap", 31),     // un contenedor abierto por otro servicio
            (32, 31, "steam", 31),
            (40, 1, "bwrap", 40),      // de otra sesión
            (41, 40, "otro", 40),
        ];
        let all: HashMap<i32, Process> = table.iter().map(|&(pid, parent, name, session)| (pid, Process { pid, parent, name: name.into(), session, started: 0 })).collect();
        let mut ours: Vec<i32> = all.values().filter(|p| belongs(p, &all, 5)).map(|p| p.pid).collect();
        ours.sort();
        assert_eq!(ours, [10, 11, 12, 13, 20, 30, 31, 32]);
    }

    #[test]
    fn cierra_lo_colgado_deja_guardar_y_respeta_lo_separado() {
        let dir = std::env::temp_dir().join(format!("cairn-leftovers-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Una sesión con: uno que guarda al pedírselo, uno que no hace caso y uno separado.
        let script = "(trap 'echo guardado > saved; exit' TERM; echo > a; while :; do sleep .05; done) &\n\
                      (trap '' TERM; echo > b; while :; do sleep .05; done) &\n\
                      setsid sh -c 'echo $$ > apart; exec sleep 30' &\n\
                      exec sleep 30";
        let mut command = Command::new("sh");
        command.args(["-c", script]).current_dir(&dir).stdout(Stdio::null()).stderr(Stdio::null());
        unsafe { command.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }) };
        let mut child = command.spawn().unwrap();
        let session = child.id() as i32;
        let end = Instant::now() + Duration::from_secs(10);
        let ready = || ["a", "b", "apart"].iter().all(|f| dir.join(f).exists());
        while !ready() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(born_in(session, u64::MAX, &[]).is_empty(), "nada de antes de la sesión");
        let stuck = close_in(session, 0, &[session], Duration::from_millis(700));
        assert!(!stuck.is_empty(), "el que no hace caso se nota");
        assert_eq!(fs::read_to_string(dir.join("saved")).unwrap().trim(), "guardado");
        assert!(born_in(session, 0, &[session]).is_empty(), "no queda ninguno");
        assert!(child.try_wait().unwrap().is_none(), "el apartado de la lista sigue");
        let apart: i32 = fs::read_to_string(dir.join("apart")).unwrap().trim().parse().unwrap();
        assert!(super::super::alive(apart), "lo separado a propósito sigue");
        crate::signal(apart, libc::SIGKILL);
        child.kill().unwrap();
        child.wait().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
