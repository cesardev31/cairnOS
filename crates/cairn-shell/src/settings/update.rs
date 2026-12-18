//! Actualizar CairnOS desde Ajustes, sin abrir una terminal.
//!
//! [`Panel`] es lo que se ve (en qué va, la contraseña que se escribe) y decide
//! qué pedir; [`Runner`] ejecuta `cairn system` en otro hilo y le devuelve las
//! líneas `@` con las que `cairn` cuenta su avance, como en la Tienda.
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

/// Lo que hay que hacer después para estrenar la actualización.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    /// No había nada nuevo.
    Nothing,
    /// Cambió el escritorio: `cairn` ya lo recargó, sin cerrar sesión.
    Desktop,
    /// Cambió el núcleo o el arranque: se usa al reiniciar.
    Reboot,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Aún no se ha mirado.
    Unknown,
    Checking,
    UpToDate,
    /// Hay versión nueva: ver [`Panel::offer`].
    Available,
    /// Sesión live del USB: no se actualiza.
    Live,
    /// No se pudo mirar (sin red, firma mala…).
    Unreachable(String),
    Working { step: String, download: Option<(u64, u64)>, advance: Option<f32> },
    Done(Finish),
    Failed(String),
}

/// Pedidos al [`Runner`].
#[derive(PartialEq, Eq)]
pub enum Order {
    Check,
    Start,
    /// La contraseña escrita; vacía para decir que no.
    Answer(String),
}

impl std::fmt::Debug for Order {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Check => f.write_str("Check"),
            Self::Start => f.write_str("Start"),
            // La contraseña no sale ni en los registros ni en las pruebas.
            Self::Answer(p) => write!(f, "Answer({})", if p.is_empty() { "no" } else { "…" }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Line(String),
    Done(Result<(), String>),
}

/// Pulsaciones en la fila de Actualizaciones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Check,
    Start,
    Answer,
    Cancel,
    /// Ver u ocultar lo escrito.
    Reveal,
}

#[derive(Debug)]
pub struct Panel {
    pub state: State,
    /// Paquetes con versión nueva: nombre, instalada y nueva.
    pub offer: Vec<(String, String, String)>,
    /// `Some` mientras `sudo` espera la contraseña.
    pub password: Option<String>,
    /// La anterior no era correcta.
    pub wrong: bool,
    /// Lo escrito se ve en claro.
    pub reveal: bool,
    finish: Finish,
    cancelled: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self { state: State::Unknown, offer: Vec::new(), password: None, wrong: false, reveal: false, finish: Finish::Nothing, cancelled: false }
    }
}

/// Lo que el sistema sabe de las actualizaciones, para todas las cuentas: lo
/// escribe el servicio `cairn system --watch` (ver `cairn_programs::system::STATUS`).
pub const STATUS: &str = "/run/cairn-updates";

/// Versiones nuevas que vio el sistema la última vez que miró: `None` si aún no
/// ha mirado (sin red o recién arrancado).
pub fn published_offer() -> Option<Vec<(String, String, String)>> {
    parse_status(&std::fs::read_to_string(STATUS).ok()?)
}

fn parse_status(text: &str) -> Option<Vec<(String, String, String)>> {
    let mut lines = text.lines();
    lines.next()?.strip_prefix("checked ")?;
    Some(
        lines
            .filter_map(|line| {
                let mut words = line.strip_prefix("nueva ")?.split(' ');
                Some((words.next()?.to_owned(), words.next()?.to_owned(), words.next()?.to_owned()))
            })
            .collect(),
    )
}

impl Panel {
    /// Al abrir Ajustes ya se sabe lo que vio el sistema: no hace falta buscar.
    pub fn preload(&mut self) {
        if self.state != State::Unknown {
            return;
        }
        match published_offer() {
            Some(offer) if offer.is_empty() => self.state = State::UpToDate,
            Some(offer) => {
                self.offer = offer;
                self.state = State::Available;
            }
            None => {}
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Checking | State::Working { .. })
    }

    pub fn press(&mut self, press: Press) -> Option<Order> {
        match press {
            Press::Check if !self.busy() => {
                self.state = State::Checking;
                self.offer.clear();
                Some(Order::Check)
            }
            Press::Start if !self.busy() && self.state != State::Live => {
                self.state = State::Working { step: "buscar".into(), download: None, advance: None };
                (self.finish, self.cancelled, self.wrong) = (Finish::Nothing, false, false);
                Some(Order::Start)
            }
            Press::Reveal => {
                self.reveal = !self.reveal;
                None
            }
            Press::Answer => {
                self.reveal = false;
                let typed = self.password.take_if(|p| !p.is_empty())?;
                Some(Order::Answer(typed))
            }
            Press::Cancel => {
                self.reveal = false;
                let mut typed = self.password.take()?;
                zero(&mut typed);
                self.cancelled = true;
                Some(Order::Answer(String::new()))
            }
            _ => None,
        }
    }

    pub fn receive(&mut self, event: Event) {
        match event {
            Event::Line(line) => self.line(&line),
            Event::Done(result) => {
                if let Some(mut p) = self.password.take() {
                    zero(&mut p);
                }
                self.state = match (&self.state, result) {
                    (State::Checking, Ok(())) if self.offer.is_empty() => State::UpToDate,
                    (State::Checking, Ok(())) => State::Available,
                    (State::Checking, Err(e)) => State::Unreachable(e),
                    (State::Live, _) => State::Live,
                    (_, Ok(())) => {
                        self.offer.clear();
                        State::Done(self.finish)
                    }
                    // Dijo que no a la contraseña: todo sigue como antes.
                    (_, Err(_)) if self.cancelled => if self.offer.is_empty() { State::Unknown } else { State::Available },
                    (_, Err(e)) => State::Failed(e),
                };
            }
        }
    }

    fn line(&mut self, line: &str) {
        let mut words = line.split(' ');
        let head = words.next().unwrap_or_default();
        if self.state == State::Checking {
            match head {
                "@en-vivo" => self.state = State::Live,
                "@nueva" => {
                    let mut word = || words.next().unwrap_or_default().to_owned();
                    self.offer.push((word(), word(), word()));
                }
                _ => {}
            }
            return;
        }
        let State::Working { step, download, advance } = &mut self.state else { return };
        match head {
            "@paso" => {
                *step = words.next().unwrap_or_default().into();
                *advance = None;
                if step != "descargar" {
                    *download = None;
                }
            }
            "@descarga" => {
                let mut number = || words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
                *download = Some((number(), number()));
            }
            "@avance" => *advance = words.next().and_then(|w| w.parse::<f32>().ok()).map(|v| (v / 1000.).clamp(0., 1.)),
            "@clave" | "@clave-mal" => {
                self.password = Some(String::new());
                self.wrong = head == "@clave-mal";
            }
            "@listo" => {
                self.finish = match words.next() {
                    Some("reiniciar") => Finish::Reboot,
                    Some("escritorio") => Finish::Desktop,
                    _ => Finish::Nothing,
                }
            }
            _ => {}
        }
    }

    /// Lleno de la barra (0–1) y si se sabe.
    pub fn fraction(&self) -> Option<f32> {
        match &self.state {
            State::Working { download: Some((done, total)), .. } if *total > 0 => Some(*done as f32 / *total as f32),
            State::Working { advance: Some(a), .. } => Some(*a),
            _ => None,
        }
    }
}

/// Borra un texto de la memoria antes de soltarlo.
fn zero(text: &mut String) {
    // SAFETY: ceros es UTF-8 válido.
    unsafe { text.as_bytes_mut() }.fill(0);
    std::hint::black_box(&text);
    text.clear();
}

/// Ejecuta `cairn system` en otro hilo.
pub struct Runner {
    cairn: PathBuf,
    pub events: Receiver<Event>,
    tx: Sender<Event>,
    input: Option<ChildStdin>,
}

impl Runner {
    pub fn new(cairn: impl Into<PathBuf>) -> Self {
        let (tx, events) = channel();
        Self { cairn: cairn.into(), events, tx, input: None }
    }

    pub fn send(&mut self, order: Order) {
        match order {
            Order::Check => self.spawn(&["system", "--check"]),
            Order::Start => self.spawn(&["system"]),
            Order::Answer(mut typed) => {
                typed.push('\n');
                if let Some(input) = &mut self.input {
                    let _ = input.write_all(typed.as_bytes()).and_then(|()| input.flush());
                }
                zero(&mut typed);
            }
        }
    }

    fn spawn(&mut self, args: &[&str]) {
        let child = crate::launch::localized(&self.cairn)
            .args(args)
            .env("CAIRN_STORE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => return drop(self.tx.send(Event::Done(Err(e.to_string())))),
        };
        self.input = child.stdin.take();
        let (out, err, tx) = (child.stdout.take(), child.stderr.take(), self.tx.clone());
        std::thread::spawn(move || {
            let errors = std::thread::spawn(move || err.and_then(|e| std::io::read_to_string(e).ok()).unwrap_or_default());
            for line in out.into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
                if line.starts_with('@') && tx.send(Event::Line(line)).is_err() {
                    break;
                }
            }
            let done = match child.wait() {
                Ok(s) if s.success() => Ok(()),
                _ => Err(reason(&errors.join().unwrap_or_default())),
            };
            let _ = tx.send(Event::Done(done));
        });
    }
}

/// La última línea de error de `cairn`, empezando en mayúscula.
fn reason(stderr: &str) -> String {
    let line = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default().trim();
    let line = line.strip_prefix("cairn: ").unwrap_or(line);
    let mut letters = line.chars();
    letters.next().map(|c| c.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_lo_que_vio_el_sistema() {
        assert_eq!(parse_status("checked 9\nnueva cairn-desktop 1 2\n"), Some(vec![("cairn-desktop".into(), "1".into(), "2".into())]));
        assert_eq!(parse_status("checked 9\n"), Some(vec![]));
        assert_eq!(parse_status(""), None);
    }

    fn lines(panel: &mut Panel, all: &[&str]) {
        all.iter().for_each(|l| panel.receive(Event::Line((*l).into())));
    }

    #[test]
    fn check_says_new_version_up_to_date_or_live() {
        let mut p = Panel::default();
        assert_eq!(p.press(Press::Check), Some(Order::Check));
        assert_eq!(p.press(Press::Check), None, "no mira dos veces a la vez");
        lines(&mut p, &["@nueva cairn-desktop 2026.1-1 2026.2-1"]);
        p.receive(Event::Done(Ok(())));
        assert_eq!(p.state, State::Available);
        assert_eq!(p.offer, [("cairn-desktop".into(), "2026.1-1".into(), "2026.2-1".into())]);

        p.press(Press::Check);
        lines(&mut p, &["@al-dia"]);
        p.receive(Event::Done(Ok(())));
        assert_eq!(p.state, State::UpToDate);

        p.press(Press::Check);
        lines(&mut p, &["@en-vivo"]);
        p.receive(Event::Done(Ok(())));
        assert_eq!(p.state, State::Live);
        assert_eq!(p.press(Press::Start), None, "en la sesión live no se actualiza");

        p.state = State::Unknown;
        p.press(Press::Check);
        p.receive(Event::Done(Err("No hay conexión a internet".into())));
        assert_eq!(p.state, State::Unreachable("No hay conexión a internet".into()));
    }

    #[test]
    fn update_counts_steps_asks_password_and_says_what_next() {
        let mut p = Panel::default();
        assert_eq!(p.press(Press::Start), Some(Order::Start));
        lines(&mut p, &["@paso buscar", "@clave"]);
        assert_eq!(p.password.as_deref(), Some(""));
        assert_eq!(p.press(Press::Answer), None, "no envía una contraseña vacía");
        p.password.as_mut().unwrap().push_str("mala");
        assert_eq!(p.press(Press::Answer), Some(Order::Answer("mala".into())));
        lines(&mut p, &["@clave-mal"]);
        assert!(p.wrong && p.password.is_some());
        p.password.as_mut().unwrap().push_str("buena");
        p.press(Press::Answer);
        lines(&mut p, &["@paso comprobar", "@paso descargar", "@descarga 50 200"]);
        assert_eq!(p.fraction(), Some(0.25));
        lines(&mut p, &["@paso instalar", "@avance 500"]);
        assert_eq!(p.fraction(), Some(0.5));
        lines(&mut p, &["@paso terminar", "@listo escritorio"]);
        p.receive(Event::Done(Ok(())));
        assert_eq!(p.state, State::Done(Finish::Desktop));

        p.press(Press::Start);
        lines(&mut p, &["@listo reiniciar"]);
        p.receive(Event::Done(Ok(())));
        assert_eq!(p.state, State::Done(Finish::Reboot));
    }

    #[test]
    fn saying_no_leaves_everything_as_it_was() {
        let mut p = Panel { state: State::Available, offer: vec![("cairn-desktop".into(), "1".into(), "2".into())], ..Panel::default() };
        p.press(Press::Start);
        lines(&mut p, &["@clave"]);
        p.password.as_mut().unwrap().push_str("abc");
        assert_eq!(p.press(Press::Cancel), Some(Order::Answer(String::new())));
        assert_eq!(p.password, None);
        p.receive(Event::Done(Err("no se confirmó la contraseña".into())));
        assert_eq!(p.state, State::Available);

        p.press(Press::Start);
        p.receive(Event::Done(Err("pacman: no hay espacio".into())));
        assert_eq!(p.state, State::Failed("pacman: no hay espacio".into()));
        assert_eq!(format!("{:?}", Order::Answer("secreta".into())), "Answer(…)");
    }

    #[test]
    fn runner_talks_with_cairn() {
        let dir = std::env::temp_dir().join(format!("cairn-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("cairn");
        std::fs::write(&fake, "#!/bin/sh\nif [ \"$2\" = --check ]; then echo '@nueva cairn-desktop 1 2'; exit 0; fi\necho @clave; read a; [ \"$a\" = buena ] || { echo 'cairn: no se confirmó' >&2; exit 1; }\necho '@listo escritorio'\n").unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let mut runner = Runner::new(&fake);
        let mut p = Panel::default();
        let wait = |runner: &Runner, p: &mut Panel| loop {
            let event = runner.events.recv_timeout(std::time::Duration::from_secs(5)).expect("cairn responde");
            let done = matches!(event, Event::Done(_));
            p.receive(event);
            if done || p.password.is_some() {
                break;
            }
        };
        runner.send(p.press(Press::Check).unwrap());
        wait(&runner, &mut p);
        assert_eq!(p.state, State::Available);
        runner.send(p.press(Press::Start).unwrap());
        wait(&runner, &mut p);
        p.password.as_mut().unwrap().push_str("buena");
        runner.send(p.press(Press::Answer).unwrap());
        wait(&runner, &mut p);
        assert_eq!(p.state, State::Done(Finish::Desktop));

        runner.send(p.press(Press::Start).unwrap());
        wait(&runner, &mut p);
        p.password.as_mut().unwrap().push_str("mala");
        runner.send(p.press(Press::Answer).unwrap());
        wait(&runner, &mut p);
        assert_eq!(p.state, State::Failed("No se confirmó".into()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
