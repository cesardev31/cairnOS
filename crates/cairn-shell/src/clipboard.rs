//! Historial del portapapeles (`cairn-desktop-src/cairn/src/islands/ClipboardPanel.jsx`).

pub const CLIPBOARD_PANEL_WIDTH_PX: f32 = 372.0;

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
}

impl ClipboardPanel {
    pub fn push(&mut self, text: impl Into<String>, timestamp_ms: u64) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.entries.push(ClipboardEntry {
            id,
            text: text.into(),
            pinned: false,
            timestamp_ms,
        });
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

    /// Filtra por búsqueda y ordena fijados primero y luego más recientes.
    pub fn visible_entries(&self) -> Vec<&ClipboardEntry> {
        let q = self.query.to_lowercase();
        let mut list: Vec<&ClipboardEntry> = self
            .entries
            .iter()
            .filter(|e| q.is_empty() || e.text.to_lowercase().contains(&q))
            .collect();
        list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.timestamp_ms.cmp(&a.timestamp_ms)));
        list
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
}
