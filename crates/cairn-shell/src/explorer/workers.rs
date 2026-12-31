//! Trabajo de fondo: miniaturas, lo que pesan las carpetas y la búsqueda.
//! La ventana nunca espera por ellos.

use std::collections::{HashMap, HashSet, VecDeque};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::list::Entry;
use crate::paint::Canvas;
use crate::{apps, mime, thumbnails};

type ThumbKey = (PathBuf, Option<SystemTime>);

/// Miniaturas ya listas y las que se están haciendo. Las usadas hace más
/// tiempo se olvidan: cada una ocupa 150 kB en memoria.
pub struct Thumbs {
    ready: HashMap<ThumbKey, Option<Canvas>>,
    order: VecDeque<ThumbKey>,
    asked: HashSet<ThumbKey>,
    jobs: Sender<ThumbKey>,
    done: Receiver<(ThumbKey, Option<Canvas>)>,
}

/// Lado de la miniatura en memoria.
pub const THUMB: usize = 96;
const KEEP: usize = 300;

impl Default for Thumbs {
    fn default() -> Self {
        Self::new()
    }
}

impl Thumbs {
    pub fn new() -> Self {
        let (jobs, todo) = channel::<ThumbKey>();
        let (send, done) = channel();
        let todo = Arc::new(Mutex::new(todo));
        for _ in 0..2 {
            let (todo, send) = (todo.clone(), send.clone());
            std::thread::spawn(move || {
                loop {
                    let next = todo.lock().map(|t| t.recv());
                    let Ok(Ok(key)) = next else { return };
                    let picture = thumbnails::cached_or_make(&key.0).map(|c| fit(&c, THUMB));
                    if send.send((key, picture)).is_err() {
                        return;
                    }
                }
            });
        }
        Self { ready: HashMap::new(), order: VecDeque::new(), asked: HashSet::new(), jobs, done }
    }

    /// La miniatura de `e`, si ya está; si no, la pide.
    pub fn get(&mut self, e: &Entry) -> Option<&Canvas> {
        if e.is_dir || e.size == 0 || !thumbnails::MIME_TYPES.contains(&mime::of(&e.name)) {
            return None;
        }
        let key = (e.path.clone(), e.modified);
        if !self.ready.contains_key(&key) && self.asked.insert(key.clone()) {
            let _ = self.jobs.send(key.clone());
        }
        self.ready.get(&key)?.as_ref()
    }

    /// ¿Llegó alguna nueva?
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok((key, picture)) = self.done.try_recv() {
            self.asked.remove(&key);
            self.order.push_back(key.clone());
            self.ready.insert(key, picture);
            any = true;
            if self.order.len() > KEEP
                && let Some(old) = self.order.pop_front()
            {
                self.ready.remove(&old);
            }
        }
        any
    }
}

/// Reduce `c` para que quepa en `side`, centrado en un cuadro transparente.
pub fn fit(c: &Canvas, side: usize) -> Canvas {
    let scale = side as f32 / c.width.max(c.height).max(1) as f32;
    let (w, h) = (((c.width as f32 * scale) as usize).max(1), ((c.height as f32 * scale) as usize).max(1));
    let small = crate::app_icons::scale(c, w, h);
    let mut out = Canvas::new(side, side);
    out.draw_canvas(&small, ((side - w) / 2) as i32, ((side - h) / 2) as i32);
    out
}

/// Peso de las carpetas, una a una y sin salir de su disco.
pub struct Sizes {
    pub known: HashMap<PathBuf, u64>,
    asked: HashSet<PathBuf>,
    jobs: Sender<(u64, PathBuf)>,
    done: Receiver<(PathBuf, u64)>,
    generation: Arc<AtomicU64>,
}

impl Default for Sizes {
    fn default() -> Self {
        Self::new()
    }
}

impl Sizes {
    pub fn new() -> Self {
        let (jobs, todo) = channel::<(u64, PathBuf)>();
        let (send, done) = channel();
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        std::thread::spawn(move || {
            for (g, dir) in todo {
                let live = || current.load(Ordering::Relaxed) == g;
                if live()
                    && let Some(size) = weigh(&dir, &live)
                    && send.send((dir, size)).is_err()
                {
                    return;
                }
            }
        });
        Self { known: HashMap::new(), asked: HashSet::new(), jobs, done, generation }
    }

    pub fn ask(&mut self, dir: &Path) {
        // La medida anterior se sigue viendo mientras llega la nueva.
        if self.asked.insert(dir.into()) {
            let _ = self.jobs.send((self.generation.load(Ordering::Relaxed), dir.into()));
        }
    }

    /// Al cambiar de carpeta se deja de medir la anterior.
    pub fn restart(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.asked.clear();
    }

    /// Algo cambió dentro de `dir`: hay que volver a pesar las que la contienen.
    pub fn forget(&mut self, dir: &Path) {
        self.asked.retain(|p| !dir.starts_with(p));
    }

    pub fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok((dir, size)) = self.done.try_recv() {
            any |= self.known.insert(dir, size) != Some(size);
        }
        any
    }
}

/// Bytes de una carpeta. `None` si dejó de hacer falta.
pub fn weigh(dir: &Path, live: &dyn Fn() -> bool) -> Option<u64> {
    let dev = std::fs::metadata(dir).map_or(0, |m| m.dev());
    let (mut total, mut todo) = (0, vec![dir.to_path_buf()]);
    // Un archivo con varios nombres pesa una vez.
    let mut linked = HashSet::new();
    while let Some(d) = todo.pop() {
        if !live() {
            return None;
        }
        for item in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(meta) = item.metadata() else { continue };
            if meta.is_dir() {
                if meta.dev() == dev {
                    todo.push(item.path());
                }
            } else if meta.is_file() && (meta.nlink() < 2 || linked.insert(meta.ino())) {
                total += meta.len();
            }
        }
    }
    Some(total)
}

/// Búsqueda por nombre dentro de una carpeta y las que contiene.
pub struct Search {
    generation: Arc<AtomicU64>,
    found: Option<Receiver<Vec<Entry>>>,
    pub running: bool,
}

/// Más resultados no ayudan a encontrar nada.
pub const LIMIT: usize = 2000;

impl Default for Search {
    fn default() -> Self {
        Self { generation: Arc::new(AtomicU64::new(0)), found: None, running: false }
    }
}

impl Search {
    pub fn stop(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.found = None;
        self.running = false;
    }

    pub fn start(&mut self, dir: PathBuf, query: &str, hidden: bool) {
        self.stop();
        let words: Vec<String> = apps::normalize(query).split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return;
        }
        let (send, found) = channel();
        let (g, current) = (self.generation.load(Ordering::Relaxed), self.generation.clone());
        (self.found, self.running) = (Some(found), true);
        std::thread::spawn(move || {
            let live = || current.load(Ordering::Relaxed) == g;
            // A lo ancho: lo más cercano aparece primero.
            let (mut todo, mut total) = (VecDeque::from([dir]), 0);
            while let Some(d) = todo.pop_front() {
                if !live() || total >= LIMIT {
                    return;
                }
                let mut hits = Vec::new();
                for item in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                    let name = item.file_name().to_string_lossy().into_owned();
                    if !hidden && name.starts_with('.') {
                        continue;
                    }
                    let plain = apps::normalize(&name);
                    if words.iter().all(|w| plain.contains(w)) {
                        hits.extend(Entry::read(item.path()));
                    }
                    if item.file_type().is_ok_and(|t| t.is_dir()) {
                        todo.push_back(item.path());
                    }
                }
                total += hits.len();
                if !hits.is_empty() && send.send(hits).is_err() {
                    return;
                }
            }
        });
    }

    /// Resultados nuevos desde la última vez.
    pub fn poll(&mut self) -> Vec<Entry> {
        let mut out = Vec::new();
        while let Some(found) = &self.found {
            match found.try_recv() {
                Ok(hits) => out.extend(hits),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    self.found = None;
                }
            }
        }
        out
    }
}

/// Lo que enseña la vista rápida.
pub enum Preview {
    Image(Canvas, (u32, u32)),
    Text(Vec<String>),
    /// Carpetas y archivos que hay dentro, y su peso.
    Folder { dirs: usize, files: usize, bytes: u64 },
    Nothing,
}

const PREVIEW_SIDE: u32 = 1200;

pub fn preview(e: &Entry) -> Preview {
    if e.is_dir {
        let (mut dirs, mut files) = (0, 0);
        for item in std::fs::read_dir(&e.path).into_iter().flatten().flatten() {
            if item.file_type().is_ok_and(|t| t.is_dir()) { dirs += 1 } else { files += 1 }
        }
        return Preview::Folder { dirs, files, bytes: weigh(&e.path, &|| true).unwrap_or(0) };
    }
    if thumbnails::MIME_TYPES.contains(&mime::of(&e.name)) {
        return thumbnails::picture(&e.path, PREVIEW_SIDE).map_or(Preview::Nothing, |(c, real)| Preview::Image(c, real));
    }
    text_lines(&e.path).map_or(Preview::Nothing, Preview::Text)
}

/// Primeras líneas, si el archivo es de texto.
pub fn text_lines(path: &Path) -> Option<Vec<String>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    // Sin bloquear: una tubería con nombre dejaría el hilo esperando.
    let file = std::fs::OpenOptions::new().read(true).custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32).open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    file.take(64 * 1024).read_to_end(&mut data).ok()?;
    // Se pudo cortar a mitad de un carácter.
    let text = match std::str::from_utf8(&data) {
        Ok(t) => t,
        Err(e) if e.error_len().is_none() => std::str::from_utf8(&data[..e.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    if data.contains(&0) {
        return None;
    }
    Some(text.lines().take(400).map(|l| l.replace('\t', "    ").chars().filter(|c| !c.is_control()).take(400).collect()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn busca_dentro_y_pesa_carpetas() {
        let d = super::super::ops::tests::scratch("busca");
        std::fs::create_dir_all(d.join("x/y/.git")).unwrap();
        std::fs::write(d.join("x/Canción de verano.mp3"), vec![0; 100]).unwrap();
        std::fs::write(d.join("x/y/verano.txt"), vec![0; 20]).unwrap();
        std::fs::write(d.join("x/y/.git/verano"), vec![0; 3]).unwrap();
        std::fs::hard_link(d.join("x/y/verano.txt"), d.join("x/y/otro")).unwrap();
        let run = |query: &str, hidden: bool| {
            let mut s = Search::default();
            s.start(d.clone(), query, hidden);
            let (mut all, limit) = (Vec::new(), Instant::now() + Duration::from_secs(5));
            while s.running && Instant::now() < limit {
                all.extend(s.poll());
            }
            all.into_iter().map(|e| e.name).collect::<Vec<_>>()
        };
        assert_eq!(run("VERANO", false), ["Canción de verano.mp3", "verano.txt"]);
        assert_eq!(run("cancion verano", false), ["Canción de verano.mp3"]);
        assert_eq!(run("verano", true).len(), 3);
        assert!(run("  ", false).is_empty());
        assert_eq!(weigh(&d, &|| true), Some(123));
        assert_eq!(weigh(&d, &|| false), None);
        std::fs::write(d.join("bin"), [1, 0, 2]).unwrap();
        assert!(text_lines(&d.join("bin")).is_none());
        std::fs::write(d.join("t"), "a\tb\nñ").unwrap();
        assert_eq!(text_lines(&d.join("t")).unwrap(), ["a    b", "ñ"]);
        let _ = std::fs::remove_dir_all(d);
    }
}
