//! Historial del portapapeles (`cairn-desktop-src/cairn/src/islands/ClipboardPanel.jsx`).
//!
//! El compositor ve cada texto que copia una aplicación y lo deja en
//! `$XDG_RUNTIME_DIR/cairn-clipboard/`, un archivo por copia. El escritorio los
//! recoge, los guarda en el historial y, al elegir uno, escribe
//! `$XDG_RUNTIME_DIR/cairn-clipboard.set`: el compositor lo pone en el
//! portapapeles para que se pegue en cualquier ventana.
//!
//! Lo fijado se conserva entre sesiones en `~/.local/state/cairn/clipboard`;
//! el resto vive solo en memoria.
use std::path::PathBuf;

/// Ancho del panel, como en el prototipo.
pub const CLIPBOARD_PANEL_WIDTH_PX: f32 = 372.0;
/// Entradas que guarda el historial; las más viejas sin fijar se descartan.
pub const LIMIT: usize = 40;
/// Texto más largo que se guarda (lo mismo que lee el compositor).
pub const MAX_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub id: u64,
    pub text: String,
    pub pinned: bool,
    pub timestamp_ms: u64,
}

#[derive(Debug, Default, Clone)]
pub struct ClipboardPanel {
    next_id: u64,
    pub query: String,
    pub entries: Vec<ClipboardEntry>,
    /// Fila elegida con las flechas, dentro de [`Self::visible_entries`].
    pub selected: usize,
    /// Primera entrada visible cuando no caben todas.
    pub scroll: usize,
}

impl ClipboardPanel {
    /// Añade un texto copiado. Si ya estaba sube arriba y conserva su fijado.
    pub fn push(&mut self, text: impl Into<String>, timestamp_ms: u64) -> u64 {
        let text = text.into();
        if let Some(item) = self.entries.iter_mut().find(|e| e.text == text) {
            item.timestamp_ms = timestamp_ms;
            return item.id;
        }
        self.next_id += 1;
        let id = self.next_id;
        self.entries.push(ClipboardEntry { id, text, pinned: false, timestamp_ms });
        // Sobran entradas: se va la más vieja de las no fijadas.
        while self.entries.len() > LIMIT {
            let Some(oldest) = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.pinned)
                .min_by_key(|(_, e)| e.timestamp_ms)
                .map(|(i, _)| i)
            else {
                break;
            };
            self.entries.remove(oldest);
        }
        id
    }

    pub fn toggle_pin(&mut self, id: u64) -> bool {
        if let Some(item) = self.entries.iter_mut().find(|e| e.id == id) {
            item.pinned = !item.pinned;
            return true;
        }
        false
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    /// Vacía solo las entradas no fijadas, igual que `ClipboardPanel.jsx`.
    pub fn clear_unpinned(&mut self) {
        self.entries.retain(|e| e.pinned);
    }

    pub fn has_unpinned(&self) -> bool {
        self.entries.iter().any(|e| !e.pinned)
    }

    pub fn get(&self, id: u64) -> Option<&ClipboardEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Filtra por búsqueda y ordena fijados primero y luego más recientes.
    pub fn visible_entries(&self) -> Vec<&ClipboardEntry> {
        let q = fold(&self.query);
        let mut list: Vec<&ClipboardEntry> =
            self.entries.iter().filter(|e| q.is_empty() || fold(&e.text).contains(&q)).collect();
        list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.timestamp_ms.cmp(&a.timestamp_ms)));
        list
    }

    /// Mueve la fila elegida sin salirse de la lista.
    pub fn select(&mut self, delta: isize) {
        let n = self.visible_entries().len();
        if n == 0 {
            self.selected = 0;
            return;
        }
        self.selected = (self.selected as isize + delta).clamp(0, n as isize - 1) as usize;
    }

    pub fn selected_id(&self) -> Option<u64> {
        self.visible_entries().get(self.selected).map(|e| e.id)
    }

    /// Lo fijado, una entrada por línea: `milisegundos<TAB>texto escapado`.
    pub fn pinned_text(&self) -> String {
        let mut out = String::new();
        for e in self.entries.iter().filter(|e| e.pinned) {
            out.push_str(&format!("{}\t{}\n", e.timestamp_ms, escape(&e.text)));
        }
        out
    }

    /// Recupera lo fijado de una sesión anterior.
    pub fn load_pinned(&mut self, text: &str) {
        for line in text.lines() {
            let Some((ms, value)) = line.split_once('\t') else { continue };
            let Ok(ms) = ms.parse() else { continue };
            let id = self.push(unescape(value), ms);
            if let Some(item) = self.entries.iter_mut().find(|e| e.id == id) {
                item.pinned = true;
            }
        }
    }
}

/// Minúsculas y sin tildes, como `norm` del prototipo.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n").replace('\t', "\\t").replace('\r', "\\r")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// «ahora», «hace 5 min», «hace 2 h», «ayer», igual que `relTime`.
pub fn relative_time(at_ms: u64, now_ms: u64) -> String {
    use crate::i18n::{tr, trf};
    let s = now_ms.saturating_sub(at_ms) / 1000;
    if s < 45 {
        tr("ahora").to_owned()
    } else if s < 3600 {
        trf("hace {} min", &[&((s + 30) / 60).max(1)])
    } else if s < 86_400 {
        trf("hace {} h", &[&((s + 1800) / 3600)])
    } else {
        tr("ayer").to_owned()
    }
}

fn runtime() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?))
}

/// Carpeta donde el compositor deja cada texto copiado.
pub fn spool_dir() -> Option<PathBuf> {
    Some(runtime()?.join("cairn-clipboard"))
}

/// Petición del escritorio al compositor: poner este texto en el portapapeles.
pub fn set_path() -> Option<PathBuf> {
    Some(runtime()?.join("cairn-clipboard.set"))
}

fn pinned_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state/cairn/clipboard"))
}

/// Escribe con nombre temporal y renombra: quien lee nunca ve medio archivo.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

/// Lo usa el escritorio: recoge, en orden, los textos que dejó el compositor.
pub fn take_copied() -> Vec<String> {
    let Some(dir) = spool_dir() else { return Vec::new() };
    let Ok(read) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut names: Vec<PathBuf> = read
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_none_or(|x| !x.to_string_lossy().starts_with("tmp")))
        .collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|path| {
            let data = std::fs::read(&path).ok();
            let _ = std::fs::remove_file(&path);
            let text = String::from_utf8_lossy(&data?[..]).into_owned();
            (!text.trim().is_empty()).then_some(text)
        })
        .collect()
}

/// Pide al compositor que ponga `text` en el portapapeles.
pub fn request_set(text: &str) -> bool {
    set_path().is_some_and(|p| write_atomic(&p, text.as_bytes()).is_ok())
}

/// Petición de poner una imagen PNG (capturas de pantalla) en el portapapeles.
pub fn image_set_path() -> Option<PathBuf> {
    Some(runtime()?.join("cairn-clipboard.png"))
}

/// Pide al compositor que ponga esta imagen PNG en el portapapeles.
pub fn request_image(png: &[u8]) -> bool {
    image_set_path().is_some_and(|p| write_atomic(&p, png).is_ok())
}

/// Lo usa el compositor: la imagen que se pidió poner, si hay.
pub fn take_image_request() -> Option<Vec<u8>> {
    let path = image_set_path()?;
    let data = std::fs::read(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    Some(data)
}

/// Lo usa el compositor: el texto que pidió el escritorio, si hay.
pub fn take_request() -> Option<Vec<u8>> {
    let path = set_path()?;
    let data = std::fs::read(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    Some(data)
}

/// Lo usa el compositor: deja un texto copiado para el escritorio.
pub fn spool(text: &[u8], serial: u64) -> std::io::Result<()> {
    let dir = spool_dir().ok_or_else(|| std::io::Error::other("sin XDG_RUNTIME_DIR"))?;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    write_atomic(&dir.join(format!("{ms:015}-{serial:06}")), text)
}

pub fn load() -> ClipboardPanel {
    let mut panel = ClipboardPanel::default();
    if let Some(text) = pinned_path().and_then(|p| std::fs::read_to_string(p).ok()) {
        panel.load_pinned(&text);
    }
    panel
}

pub fn save_pinned(panel: &ClipboardPanel) {
    let Some(path) = pinned_path() else { return };
    let text = panel.pinned_text();
    let result = if text.is_empty() {
        std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
    } else {
        write_atomic(&path, text.as_bytes())
    };
    if let Err(e) = result {
        eprintln!("{{\"shell\":\"clipboard\",\"error\":{:?}}}", e.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_pinned_first_filters_and_preserves_pinned_on_clear() {
        let mut clip = ClipboardPanel::default();
        let id1 = clip.push("git status", 100);
        let _id2 = clip.push("cargo test", 200);
        clip.toggle_pin(id1);

        let ordered = clip.visible_entries();
        assert_eq!(ordered[0].id, id1);

        clip.query = String::from("cargo");
        assert_eq!(clip.visible_entries().len(), 1);
        clip.query.clear();

        clip.clear_unpinned();
        assert_eq!(clip.entries.len(), 1);
        assert_eq!(clip.entries[0].id, id1);
    }

    #[test]
    fn repeated_copy_moves_up_and_limit_drops_oldest_unpinned() {
        let mut clip = ClipboardPanel::default();
        let first = clip.push("uno", 1);
        clip.toggle_pin(first);
        for i in 0..LIMIT as u64 {
            clip.push(format!("texto {i}"), 10 + i);
        }
        assert_eq!(clip.entries.len(), LIMIT);
        assert!(clip.get(first).is_some(), "lo fijado no se descarta");
        assert!(!clip.entries.iter().any(|e| e.text == "texto 0"));
        let again = clip.push("texto 5", 1000);
        assert_eq!(clip.entries.len(), LIMIT);
        assert_eq!(clip.visible_entries()[1].id, again);
    }

    #[test]
    fn search_ignores_case_and_accents() {
        let mut clip = ClipboardPanel::default();
        clip.push("Canción de PRUEBA", 1);
        clip.query = "cancion prueba".into();
        assert!(clip.visible_entries().is_empty());
        clip.query = "cancion de p".into();
        assert_eq!(clip.visible_entries().len(), 1);
    }

    #[test]
    fn pinned_survive_a_round_trip() {
        let mut clip = ClipboardPanel::default();
        let id = clip.push("línea 1\nlínea\t2 \\ fin", 42);
        clip.push("sin fijar", 43);
        clip.toggle_pin(id);
        let mut back = ClipboardPanel::default();
        back.load_pinned(&clip.pinned_text());
        assert_eq!(back.entries.len(), 1);
        assert_eq!(back.entries[0].text, "línea 1\nlínea\t2 \\ fin");
        assert!(back.entries[0].pinned);
        assert_eq!(back.entries[0].timestamp_ms, 42);
    }

    #[test]
    fn selection_stays_inside_the_list() {
        let mut clip = ClipboardPanel::default();
        clip.push("a", 1);
        let b = clip.push("b", 2);
        clip.select(-3);
        assert_eq!(clip.selected_id(), Some(b));
        clip.select(5);
        assert_eq!(clip.selected, 1);
    }

    #[test]
    fn relative_time_matches_the_prototype() {
        assert_eq!(relative_time(0, 10_000), "ahora");
        assert_eq!(relative_time(0, 5 * 60_000), "hace 5 min");
        assert_eq!(relative_time(0, 3 * 3_600_000), "hace 3 h");
        assert_eq!(relative_time(0, 30 * 3_600_000), "ayer");
    }
}
