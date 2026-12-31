//! Copiar, mover, tirar, recuperar y borrar, en un hilo aparte.
//!
//! Reglas que no se rompen:
//! - Un archivo a medio copiar nunca aparece con su nombre: se escribe en un
//!   temporal al lado y se renombra al terminar.
//! - Nada se pisa sin preguntar, y lo reemplazado va a la papelera.
//! - Las carpetas con el mismo nombre se combinan.
//! - Un fallo o una duda no detienen el resto: las dudas se preguntan al final.
//! - Al mover entre discos el original se borra solo si su copia terminó bien.

use std::collections::VecDeque;
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::trash::{self, Trashed};

/// Lo hecho por una tarea, para poder deshacerlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Apareció `path` (copia, carpeta o archivo nuevo).
    Created(PathBuf),
    Moved { from: PathBuf, to: PathBuf },
    Trashed(Trashed),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    Copy { from: Vec<PathBuf>, to: PathBuf },
    Move { from: Vec<PathBuf>, to: PathBuf },
    Trash(Vec<PathBuf>),
    /// Vuelven a su sitio.
    Restore(Vec<Trashed>),
    /// Para siempre. Con `Trashed` se borra también su ficha.
    Delete(Vec<PathBuf>),
    Purge(Vec<Trashed>),
    Undo(Vec<Step>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Replace,
    KeepBoth,
    Skip,
}

/// Dos archivos con el mismo nombre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct Progress {
    /// Aún se está contando: no hay total fiable.
    pub counting: bool,
    pub bytes: u64,
    pub total_bytes: u64,
    pub items: u64,
    pub total_items: u64,
    pub current: String,
    /// Todo copiado; falta que el disco termine de escribir.
    pub flushing: bool,
    pub paused: bool,
    pub clash: Option<Clash>,
    /// Dudas que faltan después de esta.
    pub more_clashes: usize,
    pub errors: Vec<(PathBuf, String)>,
    pub done: bool,
    pub cancelled: bool,
    pub steps: Vec<Step>,
}

struct Shared {
    progress: Mutex<Progress>,
    resumed: Condvar,
    answered: Condvar,
    cancel: AtomicBool,
    answer: Mutex<Option<(Answer, bool)>>,
}

/// Una tarea en marcha.
pub struct Job {
    pub task: Task,
    pub started: Instant,
    shared: Arc<Shared>,
}

impl Job {
    pub fn start(task: Task, home: &Path) -> Self {
        let shared = Arc::new(Shared {
            progress: Mutex::new(Progress { counting: true, ..Progress::default() }),
            resumed: Condvar::new(),
            answered: Condvar::new(),
            cancel: AtomicBool::new(false),
            answer: Mutex::new(None),
        });
        let (worker, todo, home) = (shared.clone(), task.clone(), home.to_path_buf());
        std::thread::spawn(move || Worker { shared: worker, home, always: None, clashes: VecDeque::new() }.run(todo));
        Self { task, started: Instant::now(), shared }
    }

    pub fn progress(&self) -> Progress {
        lock(&self.shared.progress).clone()
    }

    pub fn cancel(&self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
        lock(&self.shared.progress).paused = false;
        self.shared.resumed.notify_all();
        self.shared.answered.notify_all();
    }

    pub fn toggle_pause(&self) {
        let mut p = lock(&self.shared.progress);
        p.paused = !p.paused;
        drop(p);
        self.shared.resumed.notify_all();
    }

    /// Responde a la duda actual; `all`, también a las siguientes.
    pub fn answer(&self, answer: Answer, all: bool) {
        // Primero se retira la pregunta: quien espera la vuelve a poner si hay otra.
        lock(&self.shared.progress).clash = None;
        *lock(&self.shared.answer) = Some((answer, all));
        self.shared.answered.notify_all();
    }

    #[cfg(test)]
    pub fn wait(&self) -> Progress {
        loop {
            let p = self.progress();
            if p.done || p.clash.is_some() {
                return p;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Cambia el nombre sin pisar nada que ya exista.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // FAT y otros no conocen NOREPLACE: se mira antes.
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS) if fs::symlink_metadata(to).is_err() => fs::rename(from, to),
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS) => Err(io::ErrorKind::AlreadyExists.into()),
        other => other.map_err(Into::into),
    }
}

/// Nombre y extensión: «foto.tar.gz» es «foto» y «.tar.gz»; «.bashrc» no tiene.
pub fn split_name(name: &str) -> (&str, &str) {
    let lower = name.to_ascii_lowercase();
    for double in [".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst"] {
        if lower.ends_with(double) && name.len() > double.len() {
            return name.split_at(name.len() - double.len());
        }
    }
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name.split_at(i),
        _ => (name, ""),
    }
}

/// Primer nombre libre en la carpeta de `path`: «foto (2).png», «foto (3).png»…
pub fn free_path(path: &Path) -> PathBuf {
    if fs::symlink_metadata(path).is_err() {
        return path.into();
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let is_dir = fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    let (stem, ext) = if is_dir { (name.as_str(), "") } else { split_name(&name) };
    // «foto (2)» sigue con «foto (3)», no con «foto (2) (2)».
    let base = stem
        .strip_suffix(')')
        .and_then(|s| s.rsplit_once(" ("))
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map_or(stem, |(b, _)| b);
    (2..)
        .map(|n| path.with_file_name(format!("{base} ({n}){ext}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .expect("siempre hay un número libre")
}

/// Motivo de un error, para una persona.
pub fn reason(e: &io::Error) -> String {
    use crate::i18n::tr;
    use rustix::io::Errno;
    let text = match e.raw_os_error().map(Errno::from_raw_os_error) {
        Some(Errno::NOSPC | Errno::DQUOT) => tr("No queda espacio en el disco."),
        Some(Errno::ACCESS | Errno::PERM) => tr("No tienes permiso."),
        Some(Errno::ROFS) => tr("El disco es de solo lectura."),
        Some(Errno::FBIG) => tr("El archivo es demasiado grande para ese disco."),
        Some(Errno::NAMETOOLONG) => tr("El nombre es demasiado largo."),
        Some(Errno::NOENT) => tr("Ya no existe."),
        Some(Errno::IO) => tr("El disco falló al leer o escribir."),
        Some(Errno::INVAL) => tr("Ese disco no admite ese nombre."),
        Some(Errno::BUSY | Errno::TXTBSY) => tr("Está en uso."),
        _ if e.kind() == io::ErrorKind::AlreadyExists => tr("Ya existe algo con ese nombre."),
        _ if e.kind() == io::ErrorKind::PermissionDenied => tr("No tienes permiso."),
        _ => return e.to_string(),
    };
    text.into()
}

/// La tarea se canceló; no es un error que mostrar.
struct Stop;

struct Worker {
    shared: Arc<Shared>,
    home: PathBuf,
    /// Respuesta para todas las dudas que queden.
    always: Option<Answer>,
    clashes: VecDeque<(Clash, bool)>,
}

type Flow<T = ()> = Result<T, Stop>;

impl Worker {
    fn run(mut self, task: Task) {
        let result = self.work(task);
        let mut p = lock(&self.shared.progress);
        p.cancelled = result.is_err();
        p.clash = None;
        p.counting = false;
        p.flushing = false;
        p.done = true;
    }

    fn update(&self, f: impl FnOnce(&mut Progress)) {
        f(&mut lock(&self.shared.progress));
    }

    fn step(&self, s: Step) {
        self.update(|p| p.steps.push(s));
    }

    fn error(&self, path: &Path, e: &io::Error) {
        let text = reason(e);
        self.update(|p| p.errors.push((path.into(), text)));
    }

    /// Punto seguro para cancelar o esperar una pausa.
    fn check(&self) -> Flow {
        let mut p = lock(&self.shared.progress);
        while p.paused && !self.shared.cancel.load(Ordering::Relaxed) {
            p = self.shared.resumed.wait(p).unwrap_or_else(|e| e.into_inner());
        }
        if self.shared.cancel.load(Ordering::Relaxed) { Err(Stop) } else { Ok(()) }
    }

    fn begin(&self, path: &Path) -> Flow {
        self.check()?;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.update(|p| p.current = name);
        Ok(())
    }

    fn finish_item(&self) {
        self.update(|p| p.items += 1);
    }

    fn count(&self, path: &Path) -> Flow {
        self.check()?;
        let Ok(meta) = fs::symlink_metadata(path) else { return Ok(()) };
        self.update(|p| {
            p.total_items += 1;
            if meta.is_file() {
                p.total_bytes += meta.len();
            }
        });
        if meta.is_dir() {
            for item in fs::read_dir(path).into_iter().flatten().flatten() {
                self.count(&item.path())?;
            }
        }
        Ok(())
    }

    fn work(&mut self, task: Task) -> Flow {
        match task {
            Task::Copy { from, to } => self.transfer(&from, &to, false),
            Task::Move { from, to } => self.transfer(&from, &to, true),
            Task::Trash(paths) => {
                self.update(|p| (p.counting, p.total_items) = (false, paths.len() as u64));
                for path in paths {
                    self.begin(&path)?;
                    self.trash(&path);
                    self.finish_item();
                }
                Ok(())
            }
            Task::Restore(items) => {
                self.update(|p| (p.counting, p.total_items) = (false, items.len() as u64));
                for t in items {
                    self.begin(&t.original)?;
                    self.restore(&t);
                    self.finish_item();
                }
                Ok(())
            }
            Task::Delete(paths) => self.delete(paths.into_iter().map(|p| (p, None)).collect()),
            Task::Purge(items) => self.delete(items.into_iter().map(|t| (t.file, Some(t.info))).collect()),
            Task::Undo(steps) => {
                self.update(|p| (p.counting, p.total_items) = (false, steps.len() as u64));
                for step in steps.into_iter().rev() {
                    match step {
                        // Deshacer una copia no la borra: la deja en la papelera.
                        Step::Created(path) => {
                            self.begin(&path)?;
                            // Una carpeta que quedó vacía (lo suyo ya volvió) no es basura.
                            if fs::symlink_metadata(&path).is_ok() && fs::remove_dir(&path).is_err() {
                                self.trash(&path);
                            }
                        }
                        Step::Moved { from, to } => {
                            self.begin(&to)?;
                            let target = free_path(&from);
                            if let Some(parent) = target.parent() {
                                let _ = fs::create_dir_all(parent);
                            }
                            self.place(&to, &target, true)?;
                        }
                        Step::Trashed(t) => {
                            self.begin(&t.original)?;
                            self.restore(&t);
                        }
                    }
                    self.finish_item();
                }
                Ok(())
            }
        }
    }

    fn trash(&self, path: &Path) -> bool {
        match trash::put(path, &self.home) {
            Ok(t) => {
                self.step(Step::Trashed(t));
                true
            }
            Err(e) => {
                self.error(path, &e);
                false
            }
        }
    }

    fn restore(&self, t: &Trashed) {
        let target = free_path(&t.original);
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match rename_new(&t.file, &target) {
            Ok(()) => {
                let _ = fs::remove_file(&t.info);
                // Rehacer vuelve a tirarlo.
                self.step(Step::Created(target));
            }
            Err(e) => self.error(&t.original, &e),
        }
    }

    fn delete(&mut self, items: Vec<(PathBuf, Option<PathBuf>)>) -> Flow {
        for (path, _) in &items {
            self.count(path)?;
        }
        self.update(|p| p.counting = false);
        for (path, info) in items {
            if self.remove(&path)?
                && let Some(info) = info
            {
                let _ = fs::remove_file(info);
            }
        }
        Ok(())
    }

    /// Borra sin seguir enlaces ni salir a otro disco.
    fn remove(&self, path: &Path) -> Flow<bool> {
        self.begin(path)?;
        let result = (|| -> io::Result<Flow<bool>> {
            let meta = fs::symlink_metadata(path)?;
            if !meta.is_dir() {
                fs::remove_file(path)?;
                return Ok(Ok(true));
            }
            let mut clean = true;
            for item in fs::read_dir(path)? {
                let child = item?.path();
                if fs::symlink_metadata(&child).is_ok_and(|m| m.dev() != meta.dev()) {
                    self.error(&child, &rustix::io::Errno::BUSY.into());
                    clean = false;
                    continue;
                }
                match self.remove(&child) {
                    Ok(ok) => clean &= ok,
                    Err(stop) => return Ok(Err(stop)),
                }
            }
            if clean {
                fs::remove_dir(path)?;
            }
            Ok(Ok(clean))
        })();
        self.finish_item();
        match result {
            Ok(flow) => flow,
            Err(e) => {
                self.error(path, &e);
                Ok(false)
            }
        }
    }

    fn transfer(&mut self, from: &[PathBuf], to: &Path, moving: bool) -> Flow {
        // Mover dentro del mismo disco es cambiar un nombre: no hay bytes que contar.
        let target_dev = fs::metadata(to).map_or(0, |m| m.dev());
        let quick = moving && from.iter().all(|f| fs::symlink_metadata(f).is_ok_and(|m| m.dev() == target_dev));
        if quick {
            self.update(|p| p.total_items = from.len() as u64);
        } else {
            for path in from {
                self.count(path)?;
            }
        }
        self.update(|p| p.counting = false);
        for path in from {
            let Some(name) = path.file_name() else { continue };
            let mut target = to.join(name);
            if same(path, &target) {
                if moving {
                    continue; // Ya está ahí.
                }
                target = free_path(&target);
            } else if inside(path, to) {
                let text = crate::i18n::tr("Una carpeta no cabe dentro de sí misma.").to_string();
                self.update(|p| p.errors.push((path.clone(), text)));
                continue;
            }
            self.place(path, &target, moving)?;
        }
        self.settle()?;
        // «Listo» quiere decir escrito en el disco, no en la memoria: importa en un USB.
        if !quick && target_dev != fs::metadata(&self.home).map_or(0, |m| m.dev()) {
            self.update(|p| p.flushing = true);
            if let Ok(dir) = File::open(to) {
                let _ = rustix::fs::syncfs(&dir);
            }
        }
        Ok(())
    }

    /// Lleva `from` a la ruta `to`. Devuelve si `from` llegó entero.
    fn place(&mut self, from: &Path, to: &Path, moving: bool) -> Flow<bool> {
        self.begin(from)?;
        let meta = match fs::symlink_metadata(from) {
            Ok(m) => m,
            Err(e) => {
                self.error(from, &e);
                return Ok(false);
            }
        };
        let there = fs::symlink_metadata(to).ok();
        if let Some(there) = &there {
            if meta.is_dir() && there.is_dir() {
                return self.merge(from, to, &meta, moving);
            }
            self.clashes.push_back((Clash { from: from.into(), to: to.into() }, moving));
            return Ok(false);
        }
        if moving {
            match rename_new(from, to) {
                Ok(()) => {
                    self.step(Step::Moved { from: from.into(), to: to.into() });
                    let (bytes, items) = if meta.is_file() { (meta.len(), 1) } else { (0, 1) };
                    self.update(|p| {
                        p.bytes += bytes;
                        p.items += items;
                    });
                    return Ok(true);
                }
                Err(e) if e.raw_os_error() == Some(rustix::io::Errno::XDEV.raw_os_error()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    self.clashes.push_back((Clash { from: from.into(), to: to.into() }, moving));
                    return Ok(false);
                }
                Err(e) => {
                    self.error(from, &e);
                    return Ok(false);
                }
            }
        }
        if meta.is_dir() {
            if let Err(e) = fs::create_dir(to) {
                self.error(from, &e);
                return Ok(false);
            }
            self.step(Step::Created(to.into()));
            let whole = self.children(from, to, moving, false)?;
            finish_dir(to, &meta);
            self.finish_item();
            if whole && moving {
                self.remove_source(from, to, true);
            }
            return Ok(whole);
        }
        let copied = if meta.file_type().is_symlink() {
            fs::read_link(from).and_then(|target| std::os::unix::fs::symlink(target, to)).map(|()| true)
        } else if meta.is_file() {
            self.copy_file(from, to, &meta)
        } else {
            let kind = meta.file_type();
            debug_assert!(kind.is_fifo() || kind.is_socket() || kind.is_block_device() || kind.is_char_device());
            Err(io::ErrorKind::Unsupported.into())
        };
        match copied {
            Ok(true) => {}
            Ok(false) => return Err(Stop),
            Err(e) => {
                self.error(from, &e);
                return Ok(false);
            }
        }
        self.finish_item();
        if moving {
            self.remove_source(from, to, false);
        } else {
            self.step(Step::Created(to.into()));
        }
        Ok(true)
    }

    /// Fin de un movimiento entre discos: la copia ya está completa.
    fn remove_source(&self, from: &Path, to: &Path, dir: bool) {
        let gone = if dir { fs::remove_dir(from) } else { fs::remove_file(from) };
        match gone {
            Ok(()) if !dir => self.step(Step::Moved { from: from.into(), to: to.into() }),
            Ok(()) => {}
            Err(e) => self.error(from, &e),
        }
    }

    fn merge(&mut self, from: &Path, to: &Path, meta: &Metadata, moving: bool) -> Flow<bool> {
        if meta.dev() == fs::metadata(to).map_or(0, |m| m.dev()) && meta.ino() == fs::metadata(to).map_or(0, |m| m.ino()) {
            return Ok(true);
        }
        let whole = self.children(from, to, moving, true)?;
        self.finish_item();
        if moving && whole {
            let _ = fs::remove_dir(from);
        }
        Ok(whole)
    }

    /// `log`: los hijos cuentan como pasos propios al deshacer (se combinan con otros).
    fn children(&mut self, from: &Path, to: &Path, moving: bool, log: bool) -> Flow<bool> {
        let items = match fs::read_dir(from) {
            Ok(items) => items,
            Err(e) => {
                self.error(from, &e);
                return Ok(false);
            }
        };
        let mut whole = true;
        for item in items {
            match item {
                Ok(item) => {
                    let before = lock(&self.shared.progress).steps.len();
                    whole &= self.place(&item.path(), &to.join(item.file_name()), moving)?;
                    // Dentro de una carpeta recién creada basta con deshacer la carpeta.
                    if !log && !moving {
                        self.update(|p| p.steps.truncate(before));
                    }
                }
                Err(e) => {
                    self.error(from, &e);
                    whole = false;
                }
            }
        }
        Ok(whole)
    }

    /// `Ok(false)`: se canceló y no queda nada a medias.
    fn copy_file(&self, from: &Path, to: &Path, meta: &Metadata) -> io::Result<bool> {
        let temporary = to.with_file_name(format!(".cairn-copia-{}-{}", std::process::id(), meta.ino()));
        let result = self.copy_into(from, &temporary, meta).and_then(|whole| {
            if whole {
                rename_new(&temporary, to)?;
            }
            Ok(whole)
        });
        if !matches!(result, Ok(true)) {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn copy_into(&self, from: &Path, temporary: &Path, meta: &Metadata) -> io::Result<bool> {
        let mut source = File::open(from)?;
        let mut out = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(temporary)?;
        const CHUNK: usize = 4 << 20;
        let mut done = 0u64;
        let mut in_kernel = true;
        let mut buffer = Vec::new();
        loop {
            if self.check().is_err() {
                return Ok(false);
            }
            // Dentro del kernel, sin pasar por la app; si el disco no sabe, a mano.
            let n = if in_kernel {
                match rustix::fs::copy_file_range(&source, None, &out, None, CHUNK) {
                    Ok(0) if done < meta.len() => {
                        in_kernel = false;
                        continue;
                    }
                    Ok(n) => n,
                    Err(rustix::io::Errno::INTR) => continue,
                    Err(_) => {
                        in_kernel = false;
                        continue;
                    }
                }
            } else {
                buffer.resize(1 << 20, 0);
                let n = match source.read(&mut buffer) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    other => other?,
                };
                out.write_all(&buffer[..n])?;
                n
            };
            if n == 0 {
                break;
            }
            done += n as u64;
            self.update(|p| p.bytes += n as u64);
        }
        // FAT no guarda permisos: no es motivo para fallar.
        let _ = out.set_permissions(meta.permissions());
        if let Ok(modified) = meta.modified() {
            let _ = out.set_times(fs::FileTimes::new().set_modified(modified));
        }
        // Lo que el disco no pudo escribir se sabe aquí, antes de borrar un original.
        out.flush()?;
        if self.other_disk(temporary) {
            out.sync_data()?;
        }
        Ok(true)
    }

    fn other_disk(&self, path: &Path) -> bool {
        let dev = |p: &Path| fs::metadata(p).map_or(0, |m| m.dev());
        dev(path) != dev(&self.home)
    }

    /// Pregunta por los nombres repetidos, uno a uno.
    fn settle(&mut self) -> Flow {
        while let Some((clash, moving)) = self.clashes.pop_front() {
            // Pudo resolverse solo mientras se copiaba lo demás.
            if fs::symlink_metadata(&clash.to).is_err() {
                self.place(&clash.from, &clash.to, moving)?;
                continue;
            }
            let answer = match self.always {
                Some(a) => a,
                None => self.ask(clash.clone())?,
            };
            match answer {
                Answer::Skip => self.finish_item(),
                Answer::KeepBoth => {
                    self.place(&clash.from, &free_path(&clash.to), moving)?;
                }
                Answer::Replace => {
                    // Si no se puede guardar el anterior, no se reemplaza.
                    if self.trash(&clash.to) {
                        self.place(&clash.from, &clash.to, moving)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn ask(&mut self, clash: Clash) -> Flow<Answer> {
        *lock(&self.shared.answer) = None;
        let more = self.clashes.len();
        self.update(|p| {
            p.clash = Some(clash);
            p.more_clashes = more;
        });
        let mut answer = lock(&self.shared.answer);
        loop {
            if self.shared.cancel.load(Ordering::Relaxed) {
                return Err(Stop);
            }
            if let Some((a, all)) = answer.take() {
                if all {
                    self.always = Some(a);
                }
                return Ok(a);
            }
            answer = self.shared.answered.wait_timeout(answer, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// Permisos y fecha de la carpeta, después de llenarla.
fn finish_dir(to: &Path, meta: &Metadata) {
    let _ = fs::set_permissions(to, meta.permissions());
    if let (Ok(dir), Ok(modified)) = (File::open(to), meta.modified()) {
        let _ = dir.set_times(fs::FileTimes::new().set_modified(modified));
    }
}

fn same(a: &Path, b: &Path) -> bool {
    match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
        // Dos nombres del mismo archivo (enlaces duros) no son el mismo sitio.
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino() && (x.is_dir() || a.file_name() == b.file_name() && same_dir(a, b)),
        _ => false,
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let id = |p: &Path| p.parent().and_then(|d| fs::metadata(d).ok()).map(|m| (m.dev(), m.ino()));
    id(a).is_some() && id(a) == id(b)
}

/// ¿Está `to` dentro de la carpeta `from`?, también a través de enlaces.
fn inside(from: &Path, to: &Path) -> bool {
    fs::symlink_metadata(from).is_ok_and(|m| m.is_dir())
        && match (from.canonicalize(), to.canonicalize()) {
            (Ok(f), Ok(t)) => t.starts_with(f),
            _ => false,
        }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cairn-archivos-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: PathBuf, text: &str) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn read(path: impl AsRef<Path>) -> String {
        fs::read_to_string(path.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", path.as_ref().display()))
    }

    fn leftovers(dir: &Path) -> bool {
        fs::read_dir(dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".cairn-copia"))
    }

    #[test]
    fn copia_conserva_permisos_fechas_y_enlaces() {
        let d = scratch("copia");
        let a = write(d.join("a/sub/hola.sh"), "hola");
        fs::set_permissions(&a, fs::Permissions::from_mode(0o750)).unwrap();
        let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options().write(true).open(&a).unwrap().set_times(fs::FileTimes::new().set_modified(old)).unwrap();
        std::os::unix::fs::symlink("sub/hola.sh", d.join("a/enlace")).unwrap();
        fs::create_dir(d.join("b")).unwrap();
        let job = Job::start(Task::Copy { from: vec![d.join("a")], to: d.join("b") }, &d);
        let p = job.wait();
        assert!(p.done && p.errors.is_empty(), "{p:?}");
        let copy = d.join("b/a/sub/hola.sh");
        assert_eq!(read(&copy), "hola");
        let meta = fs::metadata(&copy).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o750);
        assert_eq!(meta.modified().unwrap(), old);
        assert_eq!(fs::read_link(d.join("b/a/enlace")).unwrap(), Path::new("sub/hola.sh"));
        assert_eq!((p.items, p.bytes), (p.total_items, p.total_bytes));
        assert!(!leftovers(&d.join("b/a/sub")));
        // Una carpeta nueva se deshace de una vez, y va a la papelera.
        assert_eq!(p.steps, [Step::Created(d.join("b/a"))]);
        let undo = Job::start(Task::Undo(p.steps), &d).wait();
        assert!(!d.join("b/a").exists() && a.exists());
        // Rehacer es deshacer lo deshecho.
        Job::start(Task::Undo(undo.steps), &d).wait();
        assert_eq!(read(&copy), "hola");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn combina_carpetas_y_pregunta_al_final() {
        let d = scratch("combina");
        write(d.join("a/fotos/1.png"), "nueva 1");
        write(d.join("a/fotos/2.png"), "nueva 2");
        write(d.join("a/fotos/3.png"), "nueva 3");
        write(d.join("b/fotos/1.png"), "vieja 1");
        write(d.join("b/fotos/mia.png"), "mía");
        write(d.join("b/fotos/2.png"), "vieja 2");
        let job = Job::start(Task::Copy { from: vec![d.join("a/fotos")], to: d.join("b") }, &d);
        let p = job.wait();
        // Se detiene a preguntar cuando ya copió todo lo demás.
        assert!(!p.done);
        assert_eq!(p.more_clashes, 1);
        assert_eq!(read(d.join("b/fotos/3.png")), "nueva 3");
        let first = p.clash.unwrap().to;
        job.answer(Answer::Replace, false);
        let p = job.wait();
        let second = p.clash.expect("otra duda").to;
        assert_ne!(first, second);
        job.answer(Answer::KeepBoth, true);
        let p = job.wait();
        assert!(p.done && p.errors.is_empty(), "{p:?}");
        assert_eq!(read(d.join("b/fotos/mia.png")), "mía");
        assert!(read(&first).starts_with("nueva"));
        assert!(read(&second).starts_with("vieja"));
        assert!(read(free_name_used(&second)).starts_with("nueva"));
        // Lo reemplazado está en la papelera y deshacer lo devuelve.
        assert!(trash::list(&d, &[]).iter().any(|t| t.original == first));
        Job::start(Task::Undo(p.steps), &d).wait();
        assert!(read(&first).starts_with("vieja"));
        assert!(!d.join("b/fotos/3.png").exists());
        assert_eq!(read(d.join("b/fotos/mia.png")), "mía");
        let _ = fs::remove_dir_all(d);
    }

    fn free_name_used(path: &Path) -> PathBuf {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (stem, ext) = split_name(&name);
        path.with_file_name(format!("{stem} (2){ext}"))
    }

    #[test]
    fn mueve_combina_y_no_se_mete_en_si_misma() {
        let d = scratch("mueve");
        write(d.join("a/docs/x.txt"), "x");
        write(d.join("b/docs/y.txt"), "y");
        let p = Job::start(Task::Move { from: vec![d.join("a/docs")], to: d.join("b") }, &d).wait();
        assert!(p.errors.is_empty(), "{p:?}");
        assert!(!d.join("a/docs").exists());
        assert_eq!((read(d.join("b/docs/x.txt")), read(d.join("b/docs/y.txt"))), ("x".into(), "y".into()));
        Job::start(Task::Undo(p.steps), &d).wait();
        assert_eq!(read(d.join("a/docs/x.txt")), "x");
        assert!(!d.join("b/docs/x.txt").exists() && d.join("b/docs/y.txt").exists());
        // Dentro de sí misma: error y todo sigue igual.
        for task in [Task::Move { from: vec![d.join("b")], to: d.join("b/docs") }, Task::Copy { from: vec![d.join("b")], to: d.join("b/docs") }] {
            let p = Job::start(task, &d).wait();
            assert_eq!(p.errors.len(), 1);
        }
        assert_eq!(read(d.join("b/docs/y.txt")), "y");
        // Mover a donde ya está no hace nada; copiar ahí mismo duplica.
        let p = Job::start(Task::Move { from: vec![d.join("b/docs/y.txt")], to: d.join("b/docs") }, &d).wait();
        assert!(p.steps.is_empty() && p.errors.is_empty());
        Job::start(Task::Copy { from: vec![d.join("b/docs/y.txt")], to: d.join("b/docs") }, &d).wait();
        assert_eq!(read(d.join("b/docs/y (2).txt")), "y");
        let _ = fs::remove_dir_all(d);
    }

    /// `/dev/shm` y la carpeta temporal suelen ser discos distintos.
    #[test]
    fn mover_entre_discos_borra_solo_lo_copiado() {
        let d = scratch("discos");
        let other = PathBuf::from("/dev/shm").join(format!("cairn-archivos-{}", std::process::id()));
        if fs::create_dir_all(&other).is_err() || fs::metadata(&other).unwrap().dev() == fs::metadata(&d).unwrap().dev() {
            return;
        }
        write(d.join("a/x.txt"), "x");
        write(d.join("a/sub/z.txt"), "z");
        let closed = write(d.join("a/cerrado.txt"), "secreto");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0)).unwrap();
        let root = File::open(&closed).is_ok();
        let p = Job::start(Task::Move { from: vec![d.join("a")], to: other.clone() }, &d).wait();
        assert_eq!(read(other.join("a/sub/z.txt")), "z");
        assert!(!d.join("a/sub").exists());
        if !root {
            // Lo que no se pudo leer se queda donde estaba.
            assert_eq!(p.errors.len(), 1, "{p:?}");
            assert!(closed.exists() && !other.join("a/cerrado.txt").exists());
        }
        Job::start(Task::Undo(p.steps), &d).wait();
        assert_eq!(read(d.join("a/x.txt")), "x");
        assert_eq!(read(d.join("a/sub/z.txt")), "z");
        let _ = fs::remove_dir_all(d);
        let _ = fs::remove_dir_all(other);
    }

    #[test]
    fn cancelar_no_deja_archivos_a_medias() {
        let d = scratch("cancela");
        let big = d.join("grande.bin");
        File::create(&big).unwrap().set_len(3 << 30).unwrap();
        fs::create_dir(d.join("b")).unwrap();
        let job = Job::start(Task::Copy { from: vec![big.clone()], to: d.join("b") }, &d);
        job.toggle_pause();
        std::thread::sleep(Duration::from_millis(30));
        let held = job.progress();
        std::thread::sleep(Duration::from_millis(60));
        assert!(held.paused && job.progress().bytes == held.bytes, "en pausa no avanza");
        job.cancel();
        let p = job.wait();
        assert!(p.cancelled && p.errors.is_empty());
        assert_eq!(fs::read_dir(d.join("b")).unwrap().count(), 0);
        assert!(big.exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn borra_sin_seguir_enlaces_y_vacia_la_papelera() {
        let d = scratch("borra");
        let kept = write(d.join("fuera/importante.txt"), "sigue");
        write(d.join("basura/x"), "x");
        std::os::unix::fs::symlink(d.join("fuera"), d.join("basura/enlace")).unwrap();
        let p = Job::start(Task::Trash(vec![d.join("basura")]), &d).wait();
        assert!(p.errors.is_empty(), "{p:?}");
        let bin = trash::list(&d, &[]);
        assert_eq!(bin.len(), 1);
        Job::start(Task::Purge(bin), &d).wait();
        assert!(trash::list(&d, &[]).is_empty());
        assert_eq!(fs::read_dir(trash::home_trash(&d).join("info")).unwrap().count(), 0);
        assert_eq!(read(kept), "sigue");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn nombres_libres() {
        assert_eq!(split_name("foto.tar.gz"), ("foto", ".tar.gz"));
        assert_eq!(split_name(".bashrc"), (".bashrc", ""));
        assert_eq!(split_name("punto."), ("punto.", ""));
        let d = scratch("libre");
        write(d.join("a (2).png"), "");
        assert_eq!(free_path(&d.join("a (2).png")), d.join("a (3).png"));
        fs::create_dir(d.join("v1.2")).unwrap();
        assert_eq!(free_path(&d.join("v1.2")), d.join("v1.2 (2)"));
        let _ = fs::remove_dir_all(d);
    }
}
