//! Notas guardadas en `~/.local/share/cairn/notes`.
//!
//! - Cada nota es un archivo: `<id>.md` en texto plano o `<id>.lock` cifrado.
//! - `index.tsv` guarda carpetas, fijadas, papelera y fechas.
//! - `lock.tsv` guarda la sal y la comprobación de la contraseña de Notas.
//!
//! Las notas con clave se cifran con XChaCha20-Poly1305. La llave sale de la
//! contraseña con Argon2id y solo vive en memoria mientras Notas está
//! desbloqueada. Como en macOS, el título de una nota bloqueada sigue visible
//! en la lista; el contenido no. Sin la contraseña no hay forma de recuperarlas.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, rand_core::RngCore};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};

/// Días que una nota pasa en «Eliminadas recientemente».
pub const TRASH_DAYS: u64 = 30;
const CHECK: &[u8] = b"cairn-notas";

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub id: String,
    /// Carpeta; vacía es «Notas».
    pub folder: String,
    pub pinned: bool,
    pub locked: bool,
    /// Cuándo se tiró a la papelera (ms).
    pub trashed: Option<u64>,
    pub modified: u64,
    /// Texto; `None` si está bloqueada y no se ha abierto.
    pub body: Option<String>,
    /// Título guardado aparte para las bloqueadas.
    title: String,
    /// Falta guardarla.
    pub dirty: bool,
}

impl Note {
    pub fn title(&self) -> String {
        match &self.body {
            Some(body) => title_of(body),
            None => self.title.clone(),
        }
    }

    /// Segunda línea con texto: el adelanto de la lista.
    pub fn preview(&self) -> String {
        match &self.body {
            Some(body) if !self.locked => body
                .lines()
                .skip(1)
                .map(|l| crate::text_edit::Marker::of(l).1)
                .zip(body.lines().skip(1))
                .map(|(p, l)| l[p..].trim())
                .find(|l| !l.is_empty())
                .unwrap_or_default()
                .to_owned(),
            _ => String::new(),
        }
    }
}

pub fn title_of(body: &str) -> String {
    body.lines().next().unwrap_or_default().trim().chars().take(120).collect()
}

use crate::clock::now_ms;

#[derive(Debug, Clone, PartialEq)]
struct Lock {
    salt: Vec<u8>,
    check: Vec<u8>,
    hint: String,
}

pub struct Store {
    pub dir: PathBuf,
    pub notes: Vec<Note>,
    pub folders: Vec<String>,
    lock: Option<Lock>,
    key: Option<[u8; 32]>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LockError {
    WrongPassword,
    NoPassword,
    Io(String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPassword => f.write_str(crate::i18n::tr("Contraseña incorrecta")),
            Self::NoPassword => f.write_str(crate::i18n::tr("Primero crea la contraseña de Notas")),
            Self::Io(e) => f.write_str(e),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// Sin tabuladores ni saltos: van en una línea del índice.
fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn derive(password: &str, salt: &[u8]) -> Result<[u8; 32], LockError> {
    let mut key = [0u8; 32];
    argon2::Argon2::default().hash_password_into(password.as_bytes(), salt, &mut key).map_err(|e| LockError::Io(e.to_string()))?;
    Ok(key)
}

fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let mut out = nonce.to_vec();
    out.extend(cipher.encrypt(&nonce, plain).expect("cifrado en memoria"));
    out
}

fn open(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 24 {
        return None;
    }
    XChaCha20Poly1305::new(key.into()).decrypt(XNonce::from_slice(&data[..24]), &data[24..]).ok()
}

/// Escribe de golpe: un corte de luz deja la versión vieja o la nueva.
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension("nuevo");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(tmp, path)
}

impl Store {
    pub fn default_dir() -> PathBuf {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
        data.join("cairn/notes")
    }

    pub fn load(dir: PathBuf) -> Self {
        let mut store = Self { dir, notes: Vec::new(), folders: Vec::new(), lock: None, key: None };
        let index = std::fs::read_to_string(store.dir.join("index.tsv")).unwrap_or_default();
        let mut meta: HashMap<String, Vec<String>> = HashMap::new();
        for line in index.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["folder", name] => store.folders.push((*name).to_owned()),
                ["note", id, rest @ ..] => {
                    meta.insert((*id).to_owned(), rest.iter().map(|s| (*s).to_owned()).collect());
                }
                _ => {}
            }
        }
        if let Ok(lock) = std::fs::read_to_string(store.dir.join("lock.tsv")) {
            let f: Vec<&str> = lock.trim_end_matches('\n').split('\t').collect();
            if let [salt, check, hint] = f.as_slice()
                && let (Some(salt), Some(check)) = (unhex(salt), unhex(check))
            {
                store.lock = Some(Lock { salt, check, hint: (*hint).to_owned() });
            }
        }
        // Los archivos mandan: una nota sin entrada en el índice también sale.
        let Ok(entries) = std::fs::read_dir(&store.dir) else { return store };
        let now = now_ms();
        for entry in entries.flatten() {
            let path = entry.path();
            let (Some(id), Some(ext)) = (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|s| s.to_str())) else {
                continue;
            };
            if ext != "md" && ext != "lock" {
                continue;
            }
            let locked = ext == "lock";
            let m = meta.get(id).cloned().unwrap_or_default();
            let get = |i: usize| m.get(i).map(String::as_str).unwrap_or_default();
            let modified = get(3).parse().unwrap_or_else(|_| {
                entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(now, |d| d.as_millis() as u64)
            });
            let trashed = get(2).parse().ok();
            // Pasado el plazo, la papelera se vacía sola.
            if trashed.is_some_and(|t: u64| now.saturating_sub(t) > TRASH_DAYS * 86_400_000) {
                let _ = std::fs::remove_file(&path);
                continue;
            }
            let body = if locked { None } else { std::fs::read_to_string(&path).ok() };
            store.notes.push(Note {
                id: id.to_owned(),
                folder: get(0).to_owned(),
                pinned: get(1) == "1",
                locked,
                trashed,
                modified,
                body,
                title: get(4).to_owned(),
                dirty: false,
            });
        }
        store
    }

    fn save_index(&self) -> std::io::Result<()> {
        let mut out = String::from("# Notas de CairnOS: carpeta, fijada, papelera, modificada, título (bloqueadas)\n");
        for f in &self.folders {
            out += &format!("folder\t{}\n", clean(f));
        }
        for n in &self.notes {
            let title = if n.locked { clean(&n.title()) } else { String::new() };
            let trashed = n.trashed.map(|t| t.to_string()).unwrap_or_default();
            out += &format!("note\t{}\t{}\t{}\t{trashed}\t{}\t{title}\n", n.id, clean(&n.folder), u8::from(n.pinned), n.modified);
        }
        write_atomic(&self.dir.join("index.tsv"), out.as_bytes())
    }

    /// Guarda las notas con cambios y el índice.
    pub fn save(&mut self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let mut first = None;
        for i in 0..self.notes.len() {
            if !self.notes[i].dirty {
                continue;
            }
            if let Err(e) = self.write_note(i) {
                first.get_or_insert(e);
                continue;
            }
            self.notes[i].dirty = false;
        }
        self.save_index()?;
        first.map_or(Ok(()), Err)
    }

    fn write_note(&mut self, i: usize) -> std::io::Result<()> {
        let n = &self.notes[i];
        let (md, lock) = (self.dir.join(format!("{}.md", n.id)), self.dir.join(format!("{}.lock", n.id)));
        let Some(body) = &n.body else { return Ok(()) };
        if n.locked {
            let key = self.key.ok_or_else(|| std::io::Error::other("Notas bloqueada"))?;
            write_atomic(&lock, &seal(&key, body.as_bytes()))?;
            // El texto plano no puede quedar en el disco.
            let _ = std::fs::remove_file(md);
        } else {
            write_atomic(&md, body.as_bytes())?;
            let _ = std::fs::remove_file(lock);
        }
        let title = self.notes[i].title();
        self.notes[i].title = title;
        Ok(())
    }

    pub fn create(&mut self, folder: &str) -> usize {
        let now = now_ms();
        let mut id = format!("{now:x}");
        while self.notes.iter().any(|n| n.id == id) {
            id.push('0');
        }
        self.notes.push(Note { id, folder: folder.to_owned(), pinned: false, locked: false, trashed: None, modified: now, body: Some(String::new()), title: String::new(), dirty: true });
        self.notes.len() - 1
    }

    pub fn edit(&mut self, i: usize, body: String) {
        let n = &mut self.notes[i];
        if n.body.as_ref() != Some(&body) {
            n.body = Some(body);
            n.modified = now_ms();
            n.dirty = true;
        }
    }

    /// A la papelera; desde la papelera, para siempre.
    pub fn delete(&mut self, i: usize) {
        if self.notes[i].trashed.is_some() {
            let n = self.notes.remove(i);
            for ext in ["md", "lock"] {
                let _ = std::fs::remove_file(self.dir.join(format!("{}.{ext}", n.id)));
            }
        } else {
            self.notes[i].trashed = Some(now_ms());
            self.notes[i].pinned = false;
        }
        let _ = self.save();
    }

    pub fn restore(&mut self, i: usize) {
        self.notes[i].trashed = None;
        let _ = self.save();
    }

    pub fn add_folder(&mut self, name: &str) -> bool {
        let name = clean(name.trim());
        if name.is_empty() || self.folders.contains(&name) {
            return false;
        }
        self.folders.push(name);
        let _ = self.save();
        true
    }

    /// Borra una carpeta; sus notas vuelven a «Notas».
    pub fn remove_folder(&mut self, name: &str) {
        self.folders.retain(|f| f != name);
        for n in &mut self.notes {
            if n.folder == name {
                n.folder.clear();
            }
        }
        let _ = self.save();
    }

    pub fn has_password(&self) -> bool {
        self.lock.is_some()
    }

    pub fn hint(&self) -> Option<&str> {
        self.lock.as_ref().map(|l| l.hint.as_str()).filter(|h| !h.is_empty())
    }

    pub fn unlocked(&self) -> bool {
        self.key.is_some()
    }

    /// Crea la contraseña de Notas (solo si aún no hay una).
    pub fn set_password(&mut self, password: &str, hint: &str) -> Result<(), LockError> {
        if self.lock.is_some() {
            return Err(LockError::Io("Ya hay una contraseña".into()));
        }
        let mut salt = vec![0u8; 16];
        OsRng.fill_bytes(&mut salt);
        let key = derive(password, &salt)?;
        let lock = Lock { check: seal(&key, CHECK), salt, hint: clean(hint) };
        std::fs::create_dir_all(&self.dir).map_err(|e| LockError::Io(e.to_string()))?;
        write_atomic(&self.dir.join("lock.tsv"), format!("{}\t{}\t{}\n", hex(&lock.salt), hex(&lock.check), lock.hint).as_bytes())
            .map_err(|e| LockError::Io(e.to_string()))?;
        self.lock = Some(lock);
        self.key = Some(key);
        Ok(())
    }

    /// Abre todas las notas con clave.
    pub fn unlock(&mut self, password: &str) -> Result<(), LockError> {
        let lock = self.lock.as_ref().ok_or(LockError::NoPassword)?;
        let key = derive(password, &lock.salt)?;
        if open(&key, &lock.check).as_deref() != Some(CHECK) {
            return Err(LockError::WrongPassword);
        }
        for n in self.notes.iter_mut().filter(|n| n.locked && n.body.is_none()) {
            let data = std::fs::read(self.dir.join(format!("{}.lock", n.id))).unwrap_or_default();
            n.body = open(&key, &data).map(|b| String::from_utf8_lossy(&b).into_owned());
        }
        self.key = Some(key);
        Ok(())
    }

    /// Guarda y olvida la llave y el texto de las notas con clave. Si no se pudo
    /// guardar, no se bloquea: en memoria está la única copia de lo escrito.
    pub fn lock_now(&mut self) -> std::io::Result<()> {
        self.save()?;
        self.key = None;
        for n in self.notes.iter_mut().filter(|n| n.locked) {
            n.title = n.title();
            n.body = None;
        }
        Ok(())
    }

    /// Pone o quita la clave de una nota. Hace falta Notas desbloqueada.
    pub fn set_locked(&mut self, i: usize, locked: bool) -> Result<(), LockError> {
        if self.key.is_none() {
            return Err(if self.lock.is_none() { LockError::NoPassword } else { LockError::WrongPassword });
        }
        let n = &mut self.notes[i];
        if n.body.is_none() {
            return Err(LockError::WrongPassword);
        }
        n.locked = locked;
        n.dirty = true;
        self.save().map_err(|e| LockError::Io(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cairn-notes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn guarda_carga_carpetas_y_papelera() {
        let d = dir("basico");
        let mut s = Store::load(d.clone());
        assert!(s.notes.is_empty());
        s.add_folder("Trabajo");
        let i = s.create("Trabajo");
        s.edit(i, "Reunión\n- [ ] llevar café\nOtra línea".into());
        s.notes[i].pinned = true;
        s.save().unwrap();
        let id = s.notes[i].id.clone();
        assert_eq!(std::fs::read_to_string(d.join(format!("{id}.md"))).unwrap(), "Reunión\n- [ ] llevar café\nOtra línea");

        let mut s = Store::load(d.clone());
        assert_eq!(s.folders, ["Trabajo"]);
        let n = &s.notes[0];
        assert_eq!((n.title().as_str(), n.preview().as_str(), n.folder.as_str(), n.pinned), ("Reunión", "llevar café", "Trabajo", true));
        s.delete(0);
        let s2 = Store::load(d.clone());
        assert!(s2.notes[0].trashed.is_some());
        s.delete(0);
        assert!(Store::load(d.clone()).notes.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn notas_con_clave_cifradas_en_disco() {
        let d = dir("clave");
        let mut s = Store::load(d.clone());
        let i = s.create("");
        s.edit(i, "Bancos\nPIN 4321 secreto".into());
        s.save().unwrap();
        assert_eq!(s.set_locked(i, true), Err(LockError::NoPassword));
        s.set_password("correcto caballo", "el de siempre").unwrap();
        s.set_locked(i, true).unwrap();
        let id = s.notes[i].id.clone();
        assert!(!d.join(format!("{id}.md")).exists(), "no queda el texto plano");
        let raw = std::fs::read(d.join(format!("{id}.lock"))).unwrap();
        assert!(!raw.windows(4).any(|w| w == b"4321"), "el archivo está cifrado");
        let index = std::fs::read_to_string(d.join("index.tsv")).unwrap();
        assert!(!index.contains("4321"));

        // Al volver a abrir Notas, la nota está cerrada hasta dar la contraseña.
        let mut s = Store::load(d.clone());
        assert_eq!((s.notes[0].body.as_deref(), s.notes[0].title().as_str()), (None, "Bancos"));
        assert_eq!(s.hint(), Some("el de siempre"));
        assert_eq!(s.unlock("otra"), Err(LockError::WrongPassword));
        s.unlock("correcto caballo").unwrap();
        assert_eq!(s.notes[0].body.as_deref(), Some("Bancos\nPIN 4321 secreto"));
        // Se edita abierta y se guarda cifrada.
        s.edit(0, "Bancos\nPIN 9999".into());
        s.lock_now().unwrap();
        assert_eq!(s.notes[0].body, None);
        let mut s = Store::load(d.clone());
        s.unlock("correcto caballo").unwrap();
        assert_eq!(s.notes[0].body.as_deref(), Some("Bancos\nPIN 9999"));
        // Quitar la clave la deja otra vez en texto plano.
        s.set_locked(0, false).unwrap();
        assert!(d.join(format!("{id}.md")).exists() && !d.join(format!("{id}.lock")).exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn sin_poder_guardar_no_se_bloquea_ni_se_pierde_lo_escrito() {
        let d = dir("sin-disco");
        let mut s = Store::load(d.clone());
        let i = s.create("");
        s.set_password("clave", "").unwrap();
        s.set_locked(i, true).unwrap();
        s.edit(i, "sin guardar".into());
        // La carpeta deja de ser una carpeta: toda escritura falla.
        std::fs::remove_dir_all(&d).unwrap();
        std::fs::write(&d, "").unwrap();
        assert!(s.lock_now().is_err());
        assert!(s.unlocked());
        assert_eq!(s.notes[i].body.as_deref(), Some("sin guardar"));
        std::fs::remove_file(&d).unwrap();
        s.lock_now().unwrap();
        assert_eq!(s.notes[i].body, None);
        let _ = std::fs::remove_dir_all(d);
    }
}
