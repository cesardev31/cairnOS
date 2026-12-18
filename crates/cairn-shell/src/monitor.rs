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
    pub threads: u32,
    /// Bytes leídos y escritos en disco desde que empezó (solo procesos propios).
    pub io: u64,
    /// Bytes por segundo de disco en la última muestra.
    pub disk: f32,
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
    pub model: String,
    pub threads: u32,
    /// Bytes por segundo leídos y escritos en los discos.
    pub disk_read: f32,
    pub disk_write: f32,
    /// Bytes por segundo recibidos y enviados por la red (sin `lo`).
    pub net_rx: f32,
    pub net_tx: f32,
    ticks: u64,
    idle: u64,
    disk_bytes: (u64, u64),
    net_bytes: (u64, u64),
    at: Option<std::time::Instant>,
}

/// Sectores leídos y escritos (en bytes) de los discos físicos.
fn disks(text: &str) -> (u64, u64) {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let name = *f.get(2)?;
            // Solo discos enteros con dispositivo real, no particiones ni loop.
            if !std::path::Path::new(&format!("/sys/block/{name}/device")).exists() {
                return None;
            }
            Some((f.get(5)?.parse::<u64>().ok()? * 512, f.get(9)?.parse::<u64>().ok()? * 512))
        })
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// Bytes recibidos y enviados por todas las interfaces menos `lo`.
fn network(text: &str) -> (u64, u64) {
    text.lines()
        .skip(2)
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            if name.trim() == "lo" {
                return None;
            }
            let f: Vec<u64> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            Some((*f.first()?, *f.get(8)?))
        })
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

fn io_bytes(text: &str) -> u64 {
    ["read_bytes:", "write_bytes:"]
        .iter()
        .filter_map(|k| text.lines().find_map(|l| l.strip_prefix(k)?.trim().parse::<u64>().ok()))
        .sum()
}

fn cpu_model() -> String {
    fs::read_to_string("/proc/cpuinfo")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("model name")?.split_once(':').map(|(_, v)| v.trim().to_owned()))
        .unwrap_or_default()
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
        let now = std::time::Instant::now();
        s.at = Some(now);
        let seconds = previous
            .and_then(|p| p.at)
            .map_or(0., |at| now.duration_since(at).as_secs_f32());
        let rate = |new: u64, old: u64| if seconds > 0. { new.saturating_sub(old) as f32 / seconds } else { 0. };
        s.model = previous.map_or_else(cpu_model, |p| p.model.clone());
        s.disk_bytes = disks(&fs::read_to_string("/proc/diskstats").unwrap_or_default());
        s.net_bytes = network(&fs::read_to_string("/proc/net/dev").unwrap_or_default());
        if let Some(p) = previous {
            s.disk_read = rate(s.disk_bytes.0, p.disk_bytes.0);
            s.disk_write = rate(s.disk_bytes.1, p.disk_bytes.1);
            s.net_rx = rate(s.net_bytes.0, p.net_bytes.0);
            s.net_tx = rate(s.net_bytes.1, p.net_bytes.1);
        }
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
            .map(|p| (p.pid, (p.start, p.ticks, p.io)))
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
                let before = old.get(&pid).filter(|(t, _, _)| *t == start);
                let cpu = before
                    .filter(|_| delta > 0)
                    .map_or(0., |(_, t, _)| {
                        100. * ticks.saturating_sub(*t) as f32 / delta as f32
                    });
                let io = io_bytes(&fs::read_to_string(root.join("io")).unwrap_or_default());
                let disk = before.map_or(0., |(_, _, old)| rate(io, *old));
                let threads = status
                    .lines()
                    .find_map(|l| l.strip_prefix("Threads:")?.trim().parse().ok())
                    .unwrap_or(1);
                s.threads += threads;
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
                    threads,
                    io,
                    disk,
                });
            }
        }
        s
    }
}
/// Velocidad legible: «0 KB/s», «3,2 MB/s».
pub fn speed(n: f32) -> String {
    if n >= (1 << 20) as f32 {
        format!("{:.1} MB/s", n / (1 << 20) as f32)
    } else {
        format!("{:.0} KB/s", n / 1024.)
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

/// Muestras guardadas para las gráficas: un minuto, una por segundo.
const HISTORY: usize = 60;
const SIDEBAR: f32 = 212.;
const ROW: f32 = 34.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Processes,
    Performance,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resource {
    Cpu,
    Memory,
    Disk,
    Network,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Column {
    Name,
    Cpu,
    Memory,
    Disk,
}

#[derive(Clone, Debug)]
enum Action {
    Page(Page),
    Resource(Resource),
    Sort(Column),
    Search,
    Select(String),
    End,
    Confirm,
    Cancel,
}

/// Procesos con el mismo nombre y dueño en una sola fila, como hace Windows con
/// las pestañas de un navegador.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub mine: bool,
    pub count: usize,
    pub cpu: f32,
    pub rss: u64,
    pub disk: f32,
    pub pids: Vec<(u32, u64)>,
}

/// Agrupa por nombre y dueño, filtra por la búsqueda y ordena: primero lo de
/// la cuenta, luego el sistema.
pub fn rows(processes: &[Process], me: u32, query: &str, sort: Column) -> (Vec<Row>, Vec<Row>) {
    let q = query.to_lowercase();
    let mut groups: Vec<Row> = Vec::new();
    for p in processes {
        if !q.is_empty() && !p.name.to_lowercase().contains(&q) && !p.pid.to_string().contains(&q) {
            continue;
        }
        let mine = p.uid == me;
        let key = format!("{}\u{0}{}", if mine { "u" } else { "s" }, p.name);
        match groups.iter_mut().find(|g| g.key == key) {
            Some(g) => {
                g.count += 1;
                g.cpu += p.cpu;
                g.rss += p.rss;
                g.disk += p.disk;
                g.pids.push((p.pid, p.start));
            }
            None => groups.push(Row {
                key,
                name: if p.name.is_empty() { format!("PID {}", p.pid) } else { p.name.clone() },
                mine,
                count: 1,
                cpu: p.cpu,
                rss: p.rss,
                disk: p.disk,
                pids: vec![(p.pid, p.start)],
            }),
        }
    }
    groups.sort_by(|a, b| match sort {
        Column::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        Column::Cpu => b.cpu.total_cmp(&a.cpu).then(b.rss.cmp(&a.rss)),
        Column::Memory => b.rss.cmp(&a.rss),
        Column::Disk => b.disk.total_cmp(&a.disk).then(b.cpu.total_cmp(&a.cpu)),
    });
    groups.into_iter().partition(|g| g.mine)
}

/// Procesos que nunca se ofrecen para cerrar: sin ellos se cae la sesión.
fn protected(name: &str) -> bool {
    matches!(
        name,
        "cairn-shell" | "cairn-composito" | "cairn-session" | "cairn-login" | "cairn-greeter" | "cairn-init"
    )
}

pub struct View {
    pub sample: Sample,
    cpu: VecDeque<f32>,
    ram: VecDeque<f32>,
    disk: VecDeque<f32>,
    net: VecDeque<f32>,
    pub page: Page,
    pub resource: Resource,
    pub sort: Column,
    pub query: String,
    pub focus: bool,
    pub selected: Option<String>,
    pub confirm: bool,
    pub message: String,
    scroll: f32,
    hits: Vec<(Rect, Action)>,
    me: u32,
}

impl View {
    pub fn new(me: u32) -> Self {
        Self {
            sample: Sample::default(),
            cpu: VecDeque::new(),
            ram: VecDeque::new(),
            disk: VecDeque::new(),
            net: VecDeque::new(),
            page: Page::Processes,
            resource: Resource::Cpu,
            sort: Column::Cpu,
            query: String::new(),
            focus: false,
            selected: None,
            confirm: false,
            message: String::new(),
            scroll: 0.,
            hits: Vec::new(),
            me,
        }
    }

    pub fn push(&mut self, s: Sample) {
        let ram = if s.total > 0 { 100. * s.total.saturating_sub(s.available) as f32 / s.total as f32 } else { 0. };
        for (history, value) in [
            (&mut self.cpu, s.cpu),
            (&mut self.ram, ram),
            (&mut self.disk, s.disk_read + s.disk_write),
            (&mut self.net, s.net_rx + s.net_tx),
        ] {
            history.push_back(value);
            if history.len() > HISTORY {
                history.pop_front();
            }
        }
        self.sample = s;
    }

    fn selected_row(&self) -> Option<Row> {
        let key = self.selected.as_ref()?;
        let (mine, system) = rows(&self.sample.processes, self.me, "", Column::Name);
        mine.into_iter().chain(system).find(|r| &r.key == key)
    }

    /// Se puede cerrar: es de la cuenta y no es parte de la sesión.
    pub fn eligible(&self) -> bool {
        self.selected_row().is_some_and(|r| r.mine && !protected(&r.name))
    }

    fn hit(&self, x: f32, y: f32) -> Option<Action> {
        self.hits.iter().rev().find(|(r, _)| inside(*r, x, y)).map(|(_, a)| a.clone())
    }

    pub fn hovering(&self, x: f32, y: f32) -> bool {
        self.hit(x, y).is_some()
    }

    /// Clic. Devuelve los procesos a terminar si se confirmó el cierre.
    pub fn press(&mut self, x: f32, y: f32) -> Vec<(u32, u64)> {
        let action = self.hit(x, y);
        self.focus = false;
        match action {
            Some(Action::Page(page)) => {
                self.page = page;
                self.scroll = 0.;
            }
            Some(Action::Resource(r)) => self.resource = r,
            Some(Action::Sort(c)) => self.sort = c,
            Some(Action::Search) => self.focus = true,
            Some(Action::Select(key)) => {
                self.selected = Some(key);
                self.message.clear();
            }
            Some(Action::End) => self.confirm = self.eligible(),
            Some(Action::Confirm) => {
                self.confirm = false;
                if self.eligible() {
                    return self.selected_row().map(|r| r.pids).unwrap_or_default();
                }
            }
            Some(Action::Cancel) => self.confirm = false,
            None => {}
        }
        Vec::new()
    }

    pub fn scroll(&mut self, dy: f32) {
        if self.page == Page::Processes && !self.confirm {
            self.scroll = (self.scroll + dy).max(0.);
        }
    }

    pub fn type_text(&mut self, text: &str) {
        if self.focus {
            self.query.push_str(text);
            self.scroll = 0.;
        }
    }

    pub fn find(&mut self) {
        self.page = Page::Processes;
        self.focus = true;
    }

    pub fn paint(&mut self, w: u32, h: u32, t: &mut dyn TextPainter) -> Canvas {
        let mut c = Canvas::new(w as usize, h as usize);
        self.hits.clear();
        let (_, pref) = crate::preferences::cached();
        let pref = pref.unwrap_or_default();
        let theme = crate::preferences::theme(&pref);
        let dark = pref.dark();
        let ink = Ink {
            fg: theme.text.into(),
            muted: theme.muted.into(),
            accent: theme.accent.into(),
            line: if dark { Color::WHITE.with_alpha(0.07) } else { Color::BLACK.with_alpha(0.08) },
            soft: if dark { Color::WHITE.with_alpha(0.045) } else { Color::BLACK.with_alpha(0.035) },
            heat: Color::hex(if dark { 0xf5b53d } else { 0xf2a516 }),
        };
        let (wf, hf) = (w as f32, h as f32);
        c.fill_rounded(Rect::new(0., 0., wf, hf), 20., Color::hex(if dark { 0x141729 } else { 0xf6f7fb }).with_alpha(0.95));
        c.fill_rounded_with(Rect::new(0., 0., SIDEBAR, hf), 20., |_| {
            if dark { Color::WHITE.with_alpha(0.03) } else { Color::BLACK.with_alpha(0.025) }
        });
        c.fill_rect(Rect::new(SIDEBAR - 1., 0., 1., hf), ink.line);
        self.sidebar(&mut c, t, &ink, hf);
        match self.page {
            Page::Processes => self.processes(&mut c, t, &ink, wf, hf),
            Page::Performance => self.performance(&mut c, t, &ink, wf, hf),
        }
        if self.confirm {
            self.dialog(&mut c, t, &ink, wf, hf, dark);
        }
        c
    }

    fn sidebar(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, hf: f32) {
        crate::icon::draw(c, "Activity", Rect::new(22., 22., 24., 24.), 2., Color::hex(0xe5565f));
        text(c, t, 56., 40., tr("Monitor del sistema"), 15., 650., ink.fg);
        for (i, (page, icon, label)) in [
            (Page::Processes, "List", tr("Procesos")),
            (Page::Performance, "Gauge", tr("Rendimiento")),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::new(12., 76. + i as f32 * 44., SIDEBAR - 24., 38.);
            let on = self.page == page;
            if on {
                c.fill_rounded(r, 10., ink.accent.with_alpha(0.16));
                c.fill_rounded(Rect::new(r.x, r.y + 10., 3., r.h - 20.), 1.5, ink.accent);
            }
            crate::icon::draw(c, icon, Rect::new(r.x + 16., r.y + 10., 18., 18.), 1.8, if on { ink.accent } else { ink.muted });
            text(c, t, r.x + 46., r.y + 24., label, 13., if on { 620. } else { 500. }, if on { ink.fg } else { ink.muted });
            self.hits.push((r, Action::Page(page)));
        }
        let s = &self.sample;
        text(
            c,
            t,
            22.,
            hf - 44.,
            &trf("Tiempo activo: {} h {} min", &[&(s.uptime / 3600), &(s.uptime / 60 % 60)]),
            11.,
            450.,
            ink.muted,
        );
        text(c, t, 22., hf - 26., &trf("{} procesos", &[&s.processes.len()]), 11., 450., ink.muted);
    }

    fn processes(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, wf: f32, hf: f32) {
        let x0 = SIDEBAR + 24.;
        text(c, t, x0, 44., tr("Procesos"), 20., 650., ink.fg);
        // Buscador.
        let search = Rect::new(wf - 304., 22., 280., 34.);
        c.fill_rounded(search, 10., ink.soft);
        c.stroke_rounded(search, 10., 1., if self.focus { ink.accent } else { ink.line });
        crate::icon::draw(c, "Search", Rect::new(search.x + 12., search.y + 9., 16., 16.), 1.7, ink.muted);
        let shown = if self.query.is_empty() { tr("Buscar nombre o PID") } else { self.query.as_str() };
        let shown = if self.focus && !self.query.is_empty() { format!("{shown}|") } else { shown.to_owned() };
        text(c, t, search.x + 38., search.y + 22., &shown, 12.5, 450., if self.query.is_empty() { ink.muted } else { ink.fg });
        self.hits.push((search, Action::Search));

        // Columnas al estilo de Windows: total del equipo encima del nombre.
        let s = &self.sample;
        let used = s.total.saturating_sub(s.available);
        let mem_pct = if s.total > 0 { 100. * used as f32 / s.total as f32 } else { 0. };
        let cols = [
            (Column::Cpu, format!("{:.0} %", s.cpu), "CPU", wf - 384.),
            (Column::Memory, format!("{mem_pct:.0} %"), tr("Memoria"), wf - 288.),
            (Column::Disk, speed(s.disk_read + s.disk_write), tr("Disco"), wf - 172.),
        ];
        let head = Rect::new(x0 - 8., 72., wf - x0 - 16., 46.);
        c.fill_rect(Rect::new(head.x, head.y + head.h, head.w, 1.), ink.line);
        let name_r = Rect::new(head.x, head.y, wf - 400. - head.x, head.h);
        text(c, t, x0, head.y + 38., tr("Nombre"), 11.5, if self.sort == Column::Name { 650. } else { 500. }, ink.muted);
        self.hits.push((name_r, Action::Sort(Column::Name)));
        for (col, total, label, x) in &cols {
            let r = Rect::new(*x - 12., head.y, 108., head.h);
            if self.sort == *col {
                c.fill_rounded(r, 8., ink.accent.with_alpha(0.10));
            }
            let tw = t.measure(total, TextStyle { size_px: 15., weight: 620., display: false, color: ink.fg });
            text(c, t, x + 84. - tw, head.y + 20., total, 15., 620., ink.fg);
            let lw = t.measure(label, TextStyle { size_px: 11.5, weight: 500., display: false, color: ink.muted });
            text(c, t, x + 84. - lw, head.y + 38., label, 11.5, if self.sort == *col { 650. } else { 500. }, ink.muted);
            self.hits.push((r, Action::Sort(*col)));
        }

        // Filas: tus procesos y, debajo, los del sistema.
        let (mine, system) = rows(&s.processes, self.me, &self.query, self.sort);
        let mut lines: Vec<Option<(String, usize)>> = Vec::new();
        let mut items: Vec<Option<&Row>> = Vec::new();
        for (title, group) in [(tr("Tus apps y procesos"), &mine), (tr("Procesos del sistema"), &system)] {
            if group.is_empty() {
                continue;
            }
            lines.push(Some((title.to_owned(), group.len())));
            items.push(None);
            for r in group.iter() {
                lines.push(None);
                items.push(Some(r));
            }
        }
        let top = head.y + head.h + 4.;
        let bottom = hf - 64.;
        let visible = ((bottom - top) / ROW).max(1.) as usize;
        self.scroll = self.scroll.clamp(0., items.len().saturating_sub(visible) as f32 * ROW);
        let first = (self.scroll / ROW) as usize;
        let total_cpu = 100f32;
        let total_mem = s.total.max(1) as f32;
        let disk_max = mine.iter().chain(system.iter()).map(|r| r.disk).fold(1024. * 1024., f32::max);
        for (i, (line, item)) in lines.iter().zip(items.iter()).skip(first).take(visible).enumerate() {
            let y = top + i as f32 * ROW;
            if let Some((title, n)) = line {
                text(c, t, x0, y + 23., &format!("{title} ({n})"), 12.5, 650., ink.fg);
                continue;
            }
            let Some(r) = item else { continue };
            let rect = Rect::new(head.x, y + 1., head.w, ROW - 2.);
            let selected = self.selected.as_deref() == Some(r.key.as_str());
            if selected {
                c.fill_rounded(rect, 8., ink.accent.with_alpha(0.18));
            }
            // Icono: inicial con el color de la app.
            let hue = crate::desktop_render::app_hue(&r.name);
            c.fill_rounded(Rect::new(x0 + 8., y + 8., 18., 18.), 5., hue.with_alpha(0.9));
            let initial: String = r.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            text(c, t, x0 + 12.5, y + 21.5, &initial, 11., 700., Color::WHITE);
            let mut name: String = r.name.chars().take(40).collect();
            if r.count > 1 {
                name = format!("{name} ({})", r.count);
            }
            text(c, t, x0 + 36., y + 22., &name, 12.5, 520., ink.fg);
            // Celdas que se tiñen más cuanto más gastan.
            for (col, value, share, x) in [
                (Column::Cpu, format!("{:.1} %", r.cpu), r.cpu / total_cpu, cols[0].3),
                (Column::Memory, bytes(r.rss), r.rss as f32 / total_mem * 4., cols[1].3),
                (Column::Disk, speed(r.disk), r.disk / disk_max, cols[2].3),
            ] {
                let _ = col;
                let cell = Rect::new(x - 12., y + 1., 108., ROW - 2.);
                c.fill_rect(cell, ink.heat.with_alpha(0.06 + 0.5 * share.clamp(0., 1.)));
                let vw = t.measure(&value, TextStyle { size_px: 12., weight: 500., display: false, color: ink.fg });
                text(c, t, x + 84. - vw, y + 22., &value, 12., 500., ink.fg);
            }
            self.hits.push((rect, Action::Select(r.key.clone())));
        }

        // Pie: detalle y botón para finalizar la tarea.
        c.fill_rect(Rect::new(SIDEBAR, bottom + 4., wf - SIDEBAR, 1.), ink.line);
        let detail = if !self.message.is_empty() {
            self.message.clone()
        } else if let Some(r) = self.selected_row() {
            let pids: Vec<String> = r.pids.iter().take(4).map(|p| p.0.to_string()).collect();
            let more = if r.pids.len() > 4 { "…" } else { "" };
            format!("{} · PID {}{more}", r.name, pids.join(", "))
        } else {
            tr("Memoria: residente (RSS). El disco solo se mide en tus procesos.").to_owned()
        };
        text(c, t, x0, hf - 26., &detail, 11.5, 450., ink.muted);
        let eligible = self.eligible();
        let b = Rect::new(wf - 176., hf - 48., 152., 34.);
        c.fill_rounded(b, 10., Color::hex(0xe5565f).with_alpha(if eligible { 0.9 } else { 0.18 }));
        let label = tr("Finalizar tarea");
        let lw = t.measure(label, TextStyle { size_px: 12.5, weight: 620., display: false, color: Color::WHITE });
        text(c, t, b.x + (b.w - lw) / 2., b.y + 22., label, 12.5, 620., Color::WHITE.with_alpha(if eligible { 1. } else { 0.4 }));
        if eligible {
            self.hits.push((b, Action::End));
        }
    }

    fn performance(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, wf: f32, hf: f32) {
        let s = self.sample.clone();
        let used = s.total.saturating_sub(s.available);
        let mem_pct = if s.total > 0 { 100. * used as f32 / s.total as f32 } else { 0. };
        let cpu_ink = ink.accent;
        let mem_ink = Color::hex(0xb267e6);
        let disk_ink = Color::hex(0x3fb37f);
        let net_ink = Color::hex(0xe0883a);
        let resources = [
            (Resource::Cpu, "Cpu", "CPU".to_owned(), format!("{:.0} %", s.cpu), cpu_ink, &self.cpu, Scale::Percent),
            (Resource::Memory, "Layers", tr("Memoria").to_owned(), format!("{mem_pct:.0} % · {}", bytes(used)), mem_ink, &self.ram, Scale::Percent),
            (Resource::Disk, "HardDrive", tr("Disco").to_owned(), speed(s.disk_read + s.disk_write), disk_ink, &self.disk, Scale::Auto),
            (Resource::Network, "Wifi", tr("Red").to_owned(), format!("↓ {}  ↑ {}", speed(s.net_rx), speed(s.net_tx)), net_ink, &self.net, Scale::Auto),
        ];
        // Lista de recursos con su minigráfica.
        let x0 = SIDEBAR + 16.;
        let list_w = 232.;
        let mut hits = Vec::new();
        for (i, (res, icon, label, value, color, history, scale)) in resources.iter().enumerate() {
            let r = Rect::new(x0, 22. + i as f32 * 76., list_w, 68.);
            let on = self.resource == *res;
            c.fill_rounded(r, 12., if on { color.with_alpha(0.14) } else { ink.soft });
            if on {
                c.stroke_rounded(r, 12., 1., color.with_alpha(0.5));
            }
            let spark = Rect::new(r.x + 12., r.y + 12., 64., 44.);
            c.fill_rounded(spark, 6., ink.soft);
            chart(c, spark, history, *color, *scale, false);
            crate::icon::draw(c, icon, Rect::new(r.x + 88., r.y + 14., 15., 15.), 1.7, *color);
            text(c, t, r.x + 110., r.y + 27., label, 13., 620., ink.fg);
            let mut v: String = value.chars().take(24).collect();
            if v.chars().count() < value.chars().count() {
                v.push('…');
            }
            text(c, t, r.x + 88., r.y + 50., &v, 11., 480., ink.muted);
            hits.push((r, Action::Resource(*res)));
        }
        self.hits.extend(hits);

        // Panel del recurso elegido.
        let px = x0 + list_w + 24.;
        let pw = wf - px - 24.;
        let (_, _, title, _, color, history, scale) = resources.iter().find(|r| r.0 == self.resource).unwrap();
        text(c, t, px, 46., title, 24., 650., ink.fg);
        let subtitle = match self.resource {
            Resource::Cpu => s.model.clone(),
            Resource::Memory => format!("{} {}", bytes(s.total), tr("en total")),
            Resource::Disk => tr("Todos los discos").to_owned(),
            Resource::Network => tr("Todas las conexiones").to_owned(),
        };
        let sw = t.measure(&subtitle, TextStyle { size_px: 12.5, weight: 500., display: false, color: ink.muted });
        text(c, t, (px + pw - sw).max(px + 120.), 44., &subtitle, 12.5, 500., ink.muted);
        let top_label = match scale {
            Scale::Percent => "100 %".to_owned(),
            Scale::Auto => speed(peak(history)),
        };
        let what = match self.resource {
            Resource::Cpu => tr("% de uso"),
            Resource::Memory => tr("Uso de memoria"),
            Resource::Disk => tr("Lectura y escritura"),
            Resource::Network => tr("Envío y recepción"),
        };
        text(c, t, px, 76., what, 11.5, 500., ink.muted);
        let tw = t.measure(&top_label, TextStyle { size_px: 11.5, weight: 500., display: false, color: ink.muted });
        text(c, t, px + pw - tw, 76., &top_label, 11.5, 500., ink.muted);
        let graph_h = (hf - 300.).max(150.);
        let g = Rect::new(px, 86., pw, graph_h);
        c.fill_rect(g, color.with_alpha(0.04));
        for i in 1..10 {
            c.fill_rect(Rect::new(g.x + g.w * i as f32 / 10., g.y, 1., g.h), color.with_alpha(0.10));
        }
        for i in 1..5 {
            c.fill_rect(Rect::new(g.x, g.y + g.h * i as f32 / 5., g.w, 1.), color.with_alpha(0.10));
        }
        chart(c, g, history, *color, *scale, true);
        c.stroke_rounded(g, 0., 1., color.with_alpha(0.55));
        text(c, t, px, g.y + g.h + 18., tr("60 segundos"), 11., 450., ink.muted);
        text(c, t, px + pw - 8., g.y + g.h + 18., "0", 11., 450., ink.muted);

        // Datos, en dos filas como en Windows: grandes los principales.
        let stats: Vec<(String, String)> = match self.resource {
            Resource::Cpu => vec![
                (tr("Uso").into(), format!("{:.0} %", s.cpu)),
                (tr("Procesos").into(), s.processes.len().to_string()),
                (tr("Subprocesos").into(), s.threads.to_string()),
                (tr("Procesadores lógicos").into(), s.cores.to_string()),
                (tr("Tiempo activo").into(), format!("{}:{:02}:{:02}", s.uptime / 3600, s.uptime / 60 % 60, s.uptime % 60)),
            ],
            Resource::Memory => vec![
                (tr("En uso").into(), bytes(used)),
                (tr("Disponible").into(), bytes(s.available)),
                (tr("En caché").into(), bytes(s.cached)),
                (tr("Intercambio").into(), format!("{} / {}", bytes(s.swap), bytes(s.swap_total))),
            ],
            Resource::Disk => vec![
                (tr("Lectura").into(), speed(s.disk_read)),
                (tr("Escritura").into(), speed(s.disk_write)),
            ],
            Resource::Network => vec![
                (tr("Recepción").into(), speed(s.net_rx)),
                (tr("Envío").into(), speed(s.net_tx)),
            ],
        };
        let sy = g.y + g.h + 44.;
        let cw = (pw / 4.).max(120.);
        for (i, (label, value)) in stats.iter().enumerate() {
            let (col, row) = (i % 4, i / 4);
            let x = px + col as f32 * cw;
            let y = sy + row as f32 * 64.;
            if y + 40. > hf {
                break;
            }
            text(c, t, x, y, label, 11.5, 500., ink.muted);
            text(c, t, x, y + 28., value, 20., 560., ink.fg);
        }
        // Memoria: barra de composición, como «Composición de memoria».
        if self.resource == Resource::Memory && s.total > 0 {
            let y = sy + 70.;
            if y + 26. < hf {
                let bar = Rect::new(px, y, pw, 22.);
                c.fill_rounded(bar, 6., ink.soft);
                let used_w = pw * used as f32 / s.total as f32;
                let cache_w = (pw * s.cached as f32 / s.total as f32).min(pw - used_w);
                c.fill_rounded(Rect::new(bar.x, bar.y, used_w, bar.h), 6., mem_ink.with_alpha(0.75));
                c.fill_rect(Rect::new(bar.x + used_w, bar.y, cache_w, bar.h), mem_ink.with_alpha(0.25));
                text(c, t, px, y + 42., tr("En uso · En caché · Libre"), 11., 450., ink.muted);
            }
        }
    }

    fn dialog(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, ink: &Ink, wf: f32, hf: f32, dark: bool) {
        c.fill_rect(Rect::new(0., 0., wf, hf), Color::BLACK.with_alpha(0.5));
        let r = Rect::new((wf - 440.) / 2., (hf - 196.) / 2., 440., 196.);
        c.fill_rounded(r, 18., Color::hex(if dark { 0x22263e } else { 0xffffff }));
        self.hits.clear();
        text(c, t, r.x + 24., r.y + 40., tr("¿Finalizar esta tarea?"), 18., 650., ink.fg);
        let name = self
            .selected_row()
            .map(|p| if p.count > 1 { trf("{} · {} procesos", &[&p.name, &p.count]) } else { format!("{} · PID {}", p.name, p.pids[0].0) })
            .unwrap_or_else(|| tr("El proceso ya terminó").into());
        text(c, t, r.x + 24., r.y + 72., &name, 13., 560., ink.fg);
        text(c, t, r.x + 24., r.y + 98., tr("Puedes perder cambios que no hayas guardado."), 12., 450., ink.muted);
        for (i, (label, a)) in [(tr("Cancelar"), Action::Cancel), (tr("Finalizar"), Action::Confirm)].into_iter().enumerate() {
            let b = Rect::new(r.x + 190. + i as f32 * 122., r.y + 134., 112., 38.);
            c.fill_rounded(b, 10., if i == 1 { Color::hex(0xe5565f) } else { ink.soft });
            let lw = t.measure(label, TextStyle { size_px: 12.5, weight: 600., display: false, color: ink.fg });
            text(c, t, b.x + (b.w - lw) / 2., b.y + 24., label, 12.5, 600., if i == 1 { Color::WHITE } else { ink.fg });
            self.hits.push((b, a));
        }
    }
}

struct Ink {
    fg: Color,
    muted: Color,
    accent: Color,
    line: Color,
    soft: Color,
    heat: Color,
}

#[derive(Clone, Copy)]
enum Scale {
    Percent,
    /// Se ajusta al máximo del último minuto (mínimo 1 MB/s).
    Auto,
}

fn peak(history: &VecDeque<f32>) -> f32 {
    history.iter().copied().fold(1024. * 1024., f32::max)
}

/// Área bajo la curva y línea encima, con el último valor a la derecha.
fn chart(c: &mut Canvas, r: Rect, history: &VecDeque<f32>, color: Color, scale: Scale, line: bool) {
    if history.len() < 2 {
        return;
    }
    let top = match scale {
        Scale::Percent => 100.,
        Scale::Auto => peak(history) * 1.1,
    };
    let step = r.w / (HISTORY - 1) as f32;
    let start = HISTORY - history.len();
    let points: Vec<(f32, f32)> = history
        .iter()
        .enumerate()
        .map(|(i, v)| (r.x + (start + i) as f32 * step, r.y + r.h - (v / top).clamp(0., 1.) * r.h))
        .collect();
    let mut area = points.clone();
    area.push((points.last().unwrap().0, r.y + r.h));
    area.push((points[0].0, r.y + r.h));
    c.fill_polygon(&area, color.with_alpha(if line { 0.22 } else { 0.35 }), |_| 1.);
    let width = if line { 1.6 } else { 1.2 };
    for pair in points.windows(2) {
        let ((x1, y1), (x2, y2)) = (pair[0], pair[1]);
        let (dx, dy) = (x2 - x1, y2 - y1);
        let len = dx.hypot(dy).max(0.001);
        let (nx, ny) = (-dy / len * width / 2., dx / len * width / 2.);
        c.fill_polygon(&[(x1 + nx, y1 + ny), (x2 + nx, y2 + ny), (x2 - nx, y2 - ny), (x1 - nx, y1 - ny)], color, |_| 1.);
    }
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod ui {
    use super::*;
    use crate::app_window::{AppUi, Cursor, Key};
    use std::{sync::mpsc, time::Duration};

    pub struct Monitor {
        view: View,
        rx: mpsc::Receiver<Sample>,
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
            Self { view: View::new(unsafe { getuid() }), rx, dirty: true, closed: false }
        }

        fn end(&mut self, pids: Vec<(u32, u64)>) {
            let me = unsafe { getuid() };
            let mut done = 0;
            let mut error = None;
            for (pid, start) in pids {
                match terminate(pid, start, me) {
                    Ok(()) => done += 1,
                    Err(e) => error = Some(e),
                }
            }
            self.view.message = match (done, error) {
                (0, Some(e)) => e,
                _ => tr("Solicitud de cierre enviada").into(),
            };
        }
    }

    unsafe extern "C" {
        fn getuid() -> u32;
        fn syscall(n: i64, ...) -> i64;
        fn close(fd: i32) -> i32;
    }

    /// SIGTERM por pidfd: si el PID ya es de otro proceso, no se toca.
    fn terminate(pid: u32, start: u64, me: u32) -> Result<(), String> {
        let fd = unsafe { syscall(434, pid, 0) } as i32;
        if fd < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let path = format!("/proc/{pid}");
        let owner = std::os::unix::fs::MetadataExt::uid(&fs::metadata(&path).map_err(|e| e.to_string())?);
        let current = fs::read_to_string(format!("{path}/stat")).ok().and_then(|v| stat(&v));
        let result = if owner != me || pid <= 1 {
            Err(tr("Solo puedes cerrar procesos de tu cuenta").into())
        } else if current.is_some_and(|(s, _)| s == start) {
            if unsafe { syscall(424, fd, 15, std::ptr::null::<u8>(), 0) } == 0 {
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

    impl AppUi for Monitor {
        fn title(&self) -> String {
            tr("Monitor del sistema").into()
        }
        fn app_id(&self) -> &str {
            "org.cairnos.Monitor"
        }
        fn size(&self) -> (u32, u32) {
            (1060, 660)
        }
        fn min_size(&self) -> (u32, u32) {
            (900, 560)
        }
        fn paint(&mut self, w: u32, h: u32, t: &mut dyn TextPainter) -> Canvas {
            self.view.paint(w, h, t)
        }
        fn pointer(&mut self, x: f32, y: f32) -> Cursor {
            if self.view.hovering(x, y) { Cursor::Pointer } else { Cursor::Default }
        }
        fn press(&mut self, x: f32, y: f32, _: bool, _: bool) {
            let pids = self.view.press(x, y);
            if !pids.is_empty() {
                self.end(pids);
            }
            self.dirty = true;
        }
        fn scroll(&mut self, dy: f32) {
            self.view.scroll(dy);
            self.dirty = true;
        }
        fn key(&mut self, key: Key) {
            let v = &mut self.view;
            match key {
                Key::Escape => {
                    v.confirm = false;
                    v.focus = false;
                }
                Key::Ctrl('f') => v.find(),
                Key::Text(s) => v.type_text(&s),
                Key::Backspace if v.focus => {
                    v.query.pop();
                }
                Key::Delete if !v.focus && v.eligible() => v.confirm = true,
                Key::Enter if v.confirm => {
                    v.confirm = false;
                    if v.eligible() {
                        let pids = v.selected.clone().and_then(|_| {
                            let (mine, _) = rows(&v.sample.processes, v.me, "", Column::Name);
                            mine.into_iter().find(|r| Some(&r.key) == v.selected.as_ref()).map(|r| r.pids)
                        });
                        if let Some(pids) = pids {
                            self.end(pids);
                        }
                    }
                }
                _ => {}
            }
            self.dirty = true;
        }
        fn tick(&mut self) {
            while let Ok(s) = self.rx.try_recv() {
                self.view.push(s);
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
    fn process(pid: u32, uid: u32, name: &str, cpu: f32, rss: u64) -> Process {
        Process { pid, start: pid as u64, uid, name: name.into(), rss, cpu, ticks: 0, threads: 1, io: 0, disk: 0. }
    }

    #[test]
    fn agrupa_por_nombre_y_dueno_y_separa_el_sistema() {
        let list = [
            process(10, 1000, "brave", 5., 100),
            process(11, 1000, "brave", 3., 50),
            process(12, 0, "brave", 1., 10),
            process(13, 1000, "zsh", 9., 5),
        ];
        let (mine, system) = rows(&list, 1000, "", Column::Cpu);
        assert_eq!(mine.len(), 2);
        assert_eq!((mine[0].name.as_str(), mine[0].count, mine[0].cpu), ("zsh", 1, 9.));
        assert_eq!((mine[1].count, mine[1].rss, mine[1].pids.len()), (2, 150, 2));
        assert_eq!((system.len(), system[0].mine), (1, false));
        let (found, _) = rows(&list, 1000, "13", Column::Name);
        assert_eq!(found.len(), 1);
        assert!(protected("cairn-composito") && !protected("brave"));
    }

    #[test]
    fn lee_la_red_sin_lo() {
        let dev = "Inter-|\n face |bytes\n    lo: 500 1 0 0 0 0 0 0 500 1 0 0 0 0 0 0\n  wlan0: 1000 2 0 0 0 0 0 0 300 2 0 0 0 0 0 0\n";
        assert_eq!(network(dev), (1000, 300));
        assert_eq!(io_bytes("rchar: 9\nread_bytes: 4096\nwrite_bytes: 512\n"), 4608);
        assert_eq!(speed(2048.), "2 KB/s");
    }

    #[cfg(feature = "fonts")]
    #[test]
    fn dibuja_procesos_y_rendimiento() {
        let mut view = View::new(unsafe { libc_getuid() });
        let mut previous = None;
        for _ in 0..8 {
            let next = Sample::read(previous.as_ref());
            view.push(next.clone());
            previous = Some(next);
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        let mut text = crate::text::FontText::new().unwrap();
        for (page, name) in [(Page::Processes, "procesos"), (Page::Performance, "rendimiento")] {
            view.page = page;
            let c = view.paint(1060, 660, &mut text);
            assert!(view.hovering(40., 95.), "la barra lateral responde");
            if let Some(dir) = std::env::var_os("CAIRN_MONITOR_PREVIEW") {
                std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), c.to_ppm()).unwrap();
            }
        }
    }

    unsafe extern "C" {
        #[link_name = "getuid"]
        fn libc_getuid() -> u32;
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
