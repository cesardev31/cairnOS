//! Monitor del sistema: muestras de /proc, sin datos simulados.
use crate::i18n::{tr, trf};
use crate::{
    desktop_render::{TextPainter, TextStyle},
    paint::{Canvas, Color, Rect},
};
use std::{
    collections::{HashMap, VecDeque},
    fs,
};

#[derive(Clone, Debug)]
pub struct Process {
    pub pid: u32,
    pub start: u64,
    pub uid: u32,
    pub name: String,
    pub rss: u64,
    pub cpu: f32,
    pub ticks: u64,
}
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub cpu: f32,
    pub total: u64,
    pub available: u64,
    pub cached: u64,
    pub swap: u64,
    pub swap_total: u64,
    pub uptime: u64,
    pub cores: usize,
    pub processes: Vec<Process>,
    ticks: u64,
    idle: u64,
}
fn memory(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|l| {
            l.strip_prefix(&format!("{key}:"))?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
        .unwrap_or(0)
        * 1024
}
fn stat(text: &str) -> Option<(u64, u64)> {
    let end = text.rfind(')')?;
    let fields: Vec<_> = text.get(end + 2..)?.split_whitespace().collect();
    Some((
        fields.get(19)?.parse().ok()?,
        fields
            .get(11)?
            .parse::<u64>()
            .ok()?
            .saturating_add(fields.get(12)?.parse::<u64>().ok()?),
    ))
}
impl Sample {
    pub fn read(previous: Option<&Self>) -> Self {
        let mut s = Self::default();
        let m = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        s.total = memory(&m, "MemTotal");
        s.available = memory(&m, "MemAvailable").min(s.total);
        s.cached = memory(&m, "Cached") + memory(&m, "SReclaimable");
        s.swap_total = memory(&m, "SwapTotal");
        s.swap = s.swap_total.saturating_sub(memory(&m, "SwapFree"));
        s.uptime = fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.) as u64;
        let cpu = fs::read_to_string("/proc/stat").unwrap_or_default();
        s.cores = cpu
            .lines()
            .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
            .count();
        let fields: Vec<u64> = cpu
            .lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .skip(1)
            .take(8)
            .filter_map(|v| v.parse().ok())
            .collect();
        s.ticks = fields.iter().sum();
        s.idle = fields.get(3).unwrap_or(&0) + fields.get(4).unwrap_or(&0);
        let delta = previous.map_or(0, |p| s.ticks.saturating_sub(p.ticks));
        if let Some(p) = previous {
            if delta > 0 {
                s.cpu = (100. * (1. - s.idle.saturating_sub(p.idle) as f32 / delta as f32))
                    .clamp(0., 100.);
            }
        }
        let old: HashMap<_, _> = previous
            .into_iter()
            .flat_map(|p| &p.processes)
            .map(|p| (p.pid, (p.start, p.ticks)))
            .collect();
        if let Ok(entries) = fs::read_dir("/proc") {
            for e in entries.flatten() {
                let Some(pid) = e.file_name().to_str().and_then(|v| v.parse::<u32>().ok()) else {
                    continue;
                };
                let root = e.path();
                let Some((start, ticks)) = fs::read_to_string(root.join("stat"))
                    .ok()
                    .and_then(|v| stat(&v))
                else {
                    continue;
                };
                let status = fs::read_to_string(root.join("status")).unwrap_or_default();
                let uid = status
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("Uid:")?
                            .split_whitespace()
                            .next()?
                            .parse()
                            .ok()
                    })
                    .unwrap_or(u32::MAX);
                let cpu = old
                    .get(&pid)
                    .filter(|(t, _)| *t == start)
                    .filter(|_| delta > 0)
                    .map_or(0., |(_, t)| {
                        100. * ticks.saturating_sub(*t) as f32 / delta as f32
                    });
                let name = fs::read_to_string(root.join("comm"))
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                s.processes.push(Process {
                    pid,
                    start,
                    uid,
                    name,
                    rss: memory(&status, "VmRSS"),
                    cpu,
                    ticks,
                });
            }
        }
        s
    }
}
pub fn bytes(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.2} GB", n as f64 / (1u64 << 30) as f64)
    } else {
        format!("{:.1} MB", n as f64 / (1u64 << 20) as f64)
    }
}
fn text(
    c: &mut Canvas,
    t: &mut dyn TextPainter,
    x: f32,
    y: f32,
    label: &str,
    size: f32,
    weight: f32,
    color: Color,
) {
    t.draw(
        c,
        x,
        y,
        label,
        TextStyle {
            size_px: size,
            weight,
            display: false,
            color,
        },
    );
}
fn inside(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod ui {
    use super::*;
    use crate::app_window::{AppUi, Cursor, Key};
    use std::{sync::mpsc, time::Duration};
    #[derive(Clone)]
    enum Action {
        Tab(bool),
        Search,
        Sort(bool),
        Select(u32),
        End,
        Confirm,
        Cancel,
    }
    pub struct Monitor {
        pub sample: Sample,
        rx: mpsc::Receiver<Sample>,
        cpu: VecDeque<f32>,
        ram: VecDeque<f32>,
        processes: bool,
        sort_cpu: bool,
        query: String,
        focus: bool,
        selected: Option<(u32, u64)>,
        confirm: bool,
        message: String,
        scroll: f32,
        hits: Vec<(Rect, Action)>,
        dirty: bool,
        closed: bool,
    }
    impl Monitor {
        pub fn new() -> Self {
            let (tx, rx) = mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let mut previous = None;
                loop {
                    let next = Sample::read(previous.as_ref());
                    if let Err(mpsc::TrySendError::Disconnected(_)) = tx.try_send(next.clone()) {
                        break;
                    }
                    previous = Some(next);
                    std::thread::sleep(Duration::from_secs(1));
                }
            });
            Self {
                sample: Sample::default(),
                rx,
                cpu: VecDeque::new(),
                ram: VecDeque::new(),
                processes: false,
                sort_cpu: true,
                query: String::new(),
                focus: false,
                selected: None,
                confirm: false,
                message: String::new(),
                scroll: 0.,
                hits: Vec::new(),
                dirty: true,
                closed: false,
            }
        }
        fn selected(&self) -> Option<&Process> {
            let (pid, start) = self.selected?;
            self.sample
                .processes
                .iter()
                .find(|p| p.pid == pid && p.start == start)
        }
        fn eligible(&self) -> bool {
            self.selected().is_some_and(|p| {
                p.pid > 1
                    && p.pid != std::process::id()
                    && p.uid == unsafe { getuid() }
                    && !matches!(
                        p.name.as_str(),
                        "cairn-shell"
                            | "cairn-composito"
                            | "cairn-session"
                            | "cairn-login"
                            | "cairn-greeter"
                    )
            })
        }
        fn terminate(&mut self) {
            let result = self
                .selected()
                .ok_or(tr("El proceso ya terminó").to_string())
                .and_then(|p| terminate(p));
            self.message = result.map_or_else(|e| e, |_| tr("Solicitud de cierre enviada").into());
            self.confirm = false;
        }
    }
    unsafe extern "C" {
        fn getuid() -> u32;
        fn syscall(n: i64, ...) -> i64;
        fn close(fd: i32) -> i32;
    }
    fn terminate(p: &Process) -> Result<(), String> {
        if p.uid != unsafe { getuid() } || p.pid <= 1 {
            return Err(tr("Solo puedes cerrar procesos de tu cuenta").into());
        }
        let fd = unsafe { syscall(434, p.pid, 0) } as i32;
        if fd < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let current = fs::read_to_string(format!("/proc/{}/stat", p.pid))
            .ok()
            .and_then(|v| stat(&v));
        let result = if current.is_some_and(|(start, _)| start == p.start) {
            let rc = unsafe { syscall(424, fd, 15, std::ptr::null::<u8>(), 0) };
            if rc == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error().to_string())
            }
        } else {
            Err(tr("El proceso cambió; selecciona de nuevo").into())
        };
        unsafe { close(fd) };
        result
    }
    fn graph(c: &mut Canvas, r: Rect, history: &VecDeque<f32>, ink: Color) {
        for i in 1..4 {
            c.fill_rect(
                Rect::new(r.x, r.y + r.h * i as f32 / 4., r.w, 1.),
                Color::WHITE.with_alpha(0.05),
            );
        }
        let n = 60.;
        for (i, v) in history.iter().enumerate() {
            let x = r.x + (60 - history.len() + i) as f32 * r.w / n;
            let h = (v / 100.).clamp(0., 1.) * r.h;
            c.fill_rounded(
                Rect::new(x, r.y + r.h - h, r.w / n - 2., h.max(2.)),
                2.,
                ink.with_alpha(0.8),
            );
        }
    }
    impl AppUi for Monitor {
        fn title(&self) -> String {
            tr("Monitor del sistema").into()
        }
        fn app_id(&self) -> &str {
            "org.cairnos.Monitor"
        }
        fn size(&self) -> (u32, u32) {
            (980, 560)
        }
        fn min_size(&self) -> (u32, u32) {
            (800, 540)
        }
        fn paint(&mut self, w: u32, h: u32, t: &mut dyn TextPainter) -> Canvas {
            let mut c = Canvas::new(w as usize, h as usize);
            self.hits.clear();
            let (_, pref) = crate::preferences::cached();
            let pref = pref.unwrap_or_default();
            let theme = crate::preferences::theme(&pref);
            let fg: Color = theme.text.into();
            let muted: Color = theme.muted.into();
            let accent: Color = theme.accent.into();
            let teal = Color::hex(0x2bb3a3);
            let wf = w as f32;
            let hf = h as f32;
            c.fill_rounded(
                Rect::new(0., 0., wf, hf),
                20.,
                Color::hex(if pref.dark() { 0x121529 } else { 0xf4f5fb }).with_alpha(0.92),
            );
            crate::icon::draw(
                &mut c,
                "Activity",
                Rect::new(26., 24., 28., 28.),
                2.,
                Color::hex(0xe5565f),
            );
            text(&mut c, t, 66., 35., tr("Monitor del sistema"), 19., 650., fg);
            text(
                &mut c,
                t,
                66.,
                54.,
                tr("Tu equipo, en tiempo real"),
                12.,
                450.,
                muted,
            );
            for (i, (label, proc)) in [(tr("Rendimiento"), false), (tr("Procesos"), true)]
                .iter()
                .enumerate()
            {
                let r = Rect::new(wf - 310. + i as f32 * 140., 22., 136., 34.);
                c.fill_rounded(
                    r,
                    12.,
                    if self.processes == *proc {
                        accent.with_alpha(0.25)
                    } else {
                        Color::WHITE.with_alpha(0.04)
                    },
                );
                text(
                    &mut c,
                    t,
                    r.x + 16.,
                    r.y + 22.,
                    label,
                    12.,
                    600.,
                    if self.processes == *proc { fg } else { muted },
                );
                self.hits.push((r, Action::Tab(*proc)));
            }
            let used = self.sample.total.saturating_sub(self.sample.available);
            let mp = if self.sample.total > 0 {
                100. * used as f32 / self.sample.total as f32
            } else {
                0.
            };
            let cardw = (wf - 64.) / 2.;
            for (i, (label, value, sub, history, col)) in [
                (
                    tr("Procesador"),
                    format!("{:.1} %", self.sample.cpu),
                    trf("{} procesadores lógicos", &[&self.sample.cores]),
                    &self.cpu,
                    accent,
                ),
                (
                    tr("Memoria"),
                    bytes(used),
                    format!("de {} · {:.0} %", bytes(self.sample.total), mp),
                    &self.ram,
                    teal,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let r = Rect::new(
                    24. + i as f32 * (cardw + 16.),
                    82.,
                    cardw,
                    if self.processes { 102. } else { 224. },
                );
                c.fill_rounded(r, 18., Color::WHITE.with_alpha(0.055));
                c.stroke_rounded(r, 18., 1., Color::WHITE.with_alpha(0.07));
                text(&mut c, t, r.x + 20., r.y + 26., label, 12., 550., muted);
                text(&mut c, t, r.x + 20., r.y + 63., &value, 28., 650., fg);
                text(&mut c, t, r.x + 20., r.y + 83., &sub, 11., 450., muted);
                if !self.processes {
                    graph(
                        &mut c,
                        Rect::new(r.x + 20., r.y + 105., r.w - 40., 94.),
                        history,
                        col,
                    );
                }
            }
            if !self.processes {
                let metrics = [
                    (tr("Disponible"), bytes(self.sample.available)),
                    (tr("Caché recuperable"), bytes(self.sample.cached)),
                    (
                        tr("Intercambio"),
                        format!(
                            "{} / {}",
                            bytes(self.sample.swap),
                            bytes(self.sample.swap_total)
                        ),
                    ),
                    (tr("Procesos"), self.sample.processes.len().to_string()),
                ];
                let cw = (wf - 72.) / 4.;
                for (i, (label, value)) in metrics.iter().enumerate() {
                    let r = Rect::new(24. + i as f32 * (cw + 8.), 326., cw, 86.);
                    c.fill_rounded(r, 16., Color::WHITE.with_alpha(0.045));
                    text(&mut c, t, r.x + 14., r.y + 27., label, 11.5, 500., muted);
                    text(&mut c, t, r.x + 14., r.y + 57., value, 15., 600., fg);
                }
                text(&mut c, t, 28., 451., tr("Último minuto"), 13., 600., fg);
                text(
                    &mut c,
                    t,
                    28.,
                    476.,
                    tr("La memoria disponible incluye caché que Linux puede reutilizar."),
                    12.,
                    450.,
                    muted,
                );
                text(
                    &mut c,
                    t,
                    28.,
                    499.,
                    tr("No hace falta vaciar esa caché para liberar memoria para tus apps."),
                    12.,
                    450.,
                    muted,
                );
                text(
                    &mut c,
                    t,
                    28.,
                    hf - 28.,
                    &trf(
                        "Tiempo activo: {} h {} min · Actualización cada segundo",
                        &[&(self.sample.uptime / 3600), &(self.sample.uptime / 60 % 60)],
                    ),
                    11.,
                    450.,
                    muted,
                );
            } else {
                let search = Rect::new(24., 200., wf - 240., 38.);
                c.fill_rounded(search, 12., Color::WHITE.with_alpha(0.06));
                text(
                    &mut c,
                    t,
                    search.x + 14.,
                    search.y + 25.,
                    if self.query.is_empty() {
                        tr("Buscar proceso o PID…")
                    } else {
                        &self.query
                    },
                    12.,
                    450.,
                    if self.query.is_empty() { muted } else { fg },
                );
                self.hits.push((search, Action::Search));
                for (i, (label, cpu)) in [("CPU", true), (tr("Memoria"), false)].iter().enumerate() {
                    let r = Rect::new(wf - 202. + i as f32 * 90., 200., 84., 38.);
                    c.fill_rounded(
                        r,
                        10.,
                        if self.sort_cpu == *cpu {
                            accent.with_alpha(0.22)
                        } else {
                            Color::WHITE.with_alpha(0.04)
                        },
                    );
                    text(&mut c, t, r.x + 14., r.y + 25., label, 12., 550., fg);
                    self.hits.push((r, Action::Sort(*cpu)));
                }
                text(&mut c, t, 38., 264., tr("PROCESO"), 10.5, 600., muted);
                text(&mut c, t, wf - 290., 264., "PID", 10.5, 600., muted);
                text(&mut c, t, wf - 200., 264., "CPU %", 10.5, 600., muted);
                text(&mut c, t, wf - 112., 264., tr("MEMORIA"), 10.5, 600., muted);
                let q = self.query.to_lowercase();
                let mut procs: Vec<_> = self
                    .sample
                    .processes
                    .iter()
                    .filter(|p| {
                        p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q)
                    })
                    .collect();
                procs.sort_by(|a, b| {
                    if self.sort_cpu {
                        b.cpu.total_cmp(&a.cpu).then(b.rss.cmp(&a.rss))
                    } else {
                        b.rss.cmp(&a.rss)
                    }
                });
                let rows = ((hf - 364.) / 42.).max(1.) as usize;
                self.scroll = self
                    .scroll
                    .clamp(0., procs.len().saturating_sub(rows) as f32 * 42.);
                for (i, p) in procs
                    .iter()
                    .skip((self.scroll / 42.) as usize)
                    .take(rows)
                    .enumerate()
                {
                    let r = Rect::new(24., 278. + i as f32 * 42., wf - 48., 40.);
                    let selected = self.selected == Some((p.pid, p.start));
                    c.fill_rounded(
                        r,
                        10.,
                        if selected {
                            accent.with_alpha(0.20)
                        } else if i % 2 == 0 {
                            Color::WHITE.with_alpha(0.025)
                        } else {
                            Color::WHITE.with_alpha(0.)
                        },
                    );
                    crate::icon::draw(
                        &mut c,
                        "Cpu",
                        Rect::new(38., r.y + 12., 16., 16.),
                        1.5,
                        muted,
                    );
                    let label = if p.name.chars().count() > 48 {
                        p.name.chars().take(48).collect::<String>()
                    } else {
                        p.name.clone()
                    };
                    text(&mut c, t, 66., r.y + 25., &label, 12., 550., fg);
                    text(
                        &mut c,
                        t,
                        wf - 290.,
                        r.y + 25.,
                        &p.pid.to_string(),
                        12.,
                        450.,
                        muted,
                    );
                    text(
                        &mut c,
                        t,
                        wf - 200.,
                        r.y + 25.,
                        &format!("{:.1}", p.cpu),
                        12.,
                        550.,
                        fg,
                    );
                    text(
                        &mut c,
                        t,
                        wf - 112.,
                        r.y + 25.,
                        &bytes(p.rss),
                        12.,
                        550.,
                        fg,
                    );
                    self.hits.push((r, Action::Select(p.pid)));
                }
                let bottom = hf - 56.;
                text(
                    &mut c,
                    t,
                    28.,
                    bottom + 14.,
                    if self.message.is_empty() {
                        tr("CPU: porcentaje del equipo · Memoria: residente (RSS), puede ser compartida")
                    } else {
                        &self.message
                    },
                    10.5,
                    450.,
                    muted,
                );
                let eligible = self.eligible();
                let r = Rect::new(wf - 170., bottom, 146., 34.);
                c.fill_rounded(
                    r,
                    11.,
                    Color::hex(0xe5565f).with_alpha(if eligible { 0.85 } else { 0.15 }),
                );
                text(
                    &mut c,
                    t,
                    r.x + 18.,
                    r.y + 22.,
                    tr("Finalizar proceso"),
                    12.,
                    600.,
                    Color::WHITE.with_alpha(if eligible { 1. } else { 0.3 }),
                );
                if eligible {
                    self.hits.push((r, Action::End));
                }
            }
            if self.confirm {
                c.fill_rect(Rect::new(0., 0., wf, hf), Color::BLACK.with_alpha(0.58));
                let r = Rect::new((wf - 440.) / 2., (hf - 190.) / 2., 440., 190.);
                c.fill_rounded(r, 20., Color::hex(0x22263e));
                self.hits.clear();
                text(
                    &mut c,
                    t,
                    r.x + 24.,
                    r.y + 38.,
                    tr("¿Finalizar este proceso?"),
                    19.,
                    650.,
                    Color::WHITE,
                );
                let name = self
                    .selected()
                    .map(|p| format!("{} · PID {}", p.name, p.pid))
                    .unwrap_or_else(|| tr("El proceso ya terminó").into());
                text(
                    &mut c,
                    t,
                    r.x + 24.,
                    r.y + 69.,
                    &name,
                    13.,
                    550.,
                    Color::WHITE,
                );
                text(
                    &mut c,
                    t,
                    r.x + 24.,
                    r.y + 94.,
                    tr("Puedes perder cambios que no hayas guardado."),
                    12.,
                    450.,
                    muted,
                );
                for (i, (label, a)) in
                    [(tr("Cancelar"), Action::Cancel), (tr("Finalizar"), Action::Confirm)]
                        .into_iter()
                        .enumerate()
                {
                    let b = Rect::new(r.x + 174. + i as f32 * 122., r.y + 126., 112., 38.);
                    c.fill_rounded(
                        b,
                        11.,
                        if i == 1 {
                            Color::hex(0xe5565f)
                        } else {
                            Color::WHITE.with_alpha(0.09)
                        },
                    );
                    text(
                        &mut c,
                        t,
                        b.x + 24.,
                        b.y + 25.,
                        label,
                        12.,
                        600.,
                        Color::WHITE,
                    );
                    self.hits.push((b, a));
                }
            }
            c
        }
        fn pointer(&mut self, x: f32, y: f32) -> Cursor {
            if self.hits.iter().any(|(r, _)| inside(*r, x, y)) {
                Cursor::Pointer
            } else {
                Cursor::Default
            }
        }
        fn press(&mut self, x: f32, y: f32, _: bool, _: bool) {
            let a = self
                .hits
                .iter()
                .find(|(r, _)| inside(*r, x, y))
                .map(|(_, a)| a.clone());
            self.focus = false;
            match a {
                Some(Action::Tab(p)) => {
                    self.processes = p;
                    self.scroll = 0.;
                }
                Some(Action::Search) => self.focus = true,
                Some(Action::Sort(cpu)) => self.sort_cpu = cpu,
                Some(Action::Select(pid)) => {
                    self.selected = self
                        .sample
                        .processes
                        .iter()
                        .find(|p| p.pid == pid)
                        .map(|p| (p.pid, p.start));
                    self.message.clear();
                }
                Some(Action::End) => self.confirm = true,
                Some(Action::Confirm) => {
                    if self.eligible() {
                        self.terminate()
                    } else {
                        self.confirm = false
                    }
                }
                Some(Action::Cancel) => self.confirm = false,
                None => {}
            }
            self.dirty = true;
        }
        fn scroll(&mut self, dy: f32) {
            if self.processes && !self.confirm {
                self.scroll = (self.scroll + dy).max(0.);
                self.dirty = true;
            }
        }
        fn key(&mut self, key: Key) {
            match key {
                Key::Escape => {
                    self.confirm = false;
                    self.focus = false
                }
                Key::Ctrl('f') => {
                    self.processes = true;
                    self.focus = true
                }
                Key::Text(s) if self.focus => {
                    self.query.push_str(&s);
                    self.scroll = 0.
                }
                Key::Backspace if self.focus => {
                    self.query.pop();
                }
                Key::Delete if self.eligible() && !self.focus => self.confirm = true,
                _ => {}
            }
            self.dirty = true;
        }
        fn tick(&mut self) {
            while let Ok(s) = self.rx.try_recv() {
                self.cpu.push_back(s.cpu);
                self.ram.push_back(if s.total > 0 {
                    100. * s.total.saturating_sub(s.available) as f32 / s.total as f32
                } else {
                    0.
                });
                if self.cpu.len() > 60 {
                    self.cpu.pop_front();
                    self.ram.pop_front();
                }
                self.sample = s;
                self.dirty = true;
            }
        }
        fn take_dirty(&mut self) -> bool {
            std::mem::take(&mut self.dirty)
        }
        fn finished(&self) -> bool {
            self.closed
        }
        fn close(&mut self) {
            self.closed = true;
        }
    }
    pub fn run() -> Result<(), String> {
        crate::app_window::run(Monitor::new()).map(|_| ())
    }
}
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub use ui::run;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proc_stat_with_parentheses_in_name() {
        let mut f = vec!["0"; 24];
        f[0] = "S";
        f[11] = "11";
        f[12] = "4";
        f[19] = "900";
        assert_eq!(
            stat(&format!("321 (a ) b) {}", f.join(" "))),
            Some((900, 15))
        );
        assert_eq!(stat("bad"), None);
    }
    #[test]
    fn memory_fields_use_kibibytes() {
        assert_eq!(
            memory("MemTotal: 1024 kB\nMemAvailable: 700 kB\n", "MemTotal"),
            1048576
        );
        assert_eq!(memory("", "Cached"), 0);
    }
}
