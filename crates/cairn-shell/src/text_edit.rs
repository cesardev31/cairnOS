//! Texto editable de varias líneas para las apps propias: cursor, selección,
//! deshacer y su composición en líneas visibles.
//!
//! La composición entiende el formato de Notas: la primera línea es el título;
//! `- [ ] ` y `- [x] ` son casillas, y `- ` o `* `, viñetas. El prefijo de la
//! marca no se ve: en su lugar se dibuja la casilla o el punto, y el cursor no
//! entra en él.
use crate::desktop_render::{TextPainter, TextStyle};
use crate::paint::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    None,
    Bullet,
    Check(bool),
}

impl Marker {
    /// Marca de un párrafo y el largo de su prefijo en bytes.
    pub fn of(paragraph: &str) -> (Self, usize) {
        if let Some(rest) = paragraph.strip_prefix("- [") {
            if rest.starts_with(" ] ") {
                return (Self::Check(false), 6);
            }
            if rest.starts_with("x] ") || rest.starts_with("X] ") {
                return (Self::Check(true), 6);
            }
        }
        if paragraph.starts_with("- ") || paragraph.starts_with("* ") {
            return (Self::Bullet, 2);
        }
        (Self::None, 0)
    }
}

/// Línea visible: un trozo de un párrafo que cabe a lo ancho.
#[derive(Debug, Clone, PartialEq)]
pub struct VLine {
    /// Bytes del texto: `start..end` se dibuja; `end` no incluye el salto.
    pub start: usize,
    pub end: usize,
    /// Inicio del párrafo (para la marca) y si esta es su primera línea.
    pub paragraph: usize,
    pub first: bool,
    pub marker: Marker,
    pub x: f32,
    pub top: f32,
    pub height: f32,
    pub size: f32,
    pub weight: f32,
}

impl VLine {
    pub fn baseline(&self) -> f32 {
        self.top + self.height * 0.5 + self.size * 0.36
    }
}

pub const TITLE_SIZE: f32 = 24.0;
pub const BODY_SIZE: f32 = 15.0;
pub const INDENT: f32 = 26.0;

pub fn style(size: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px: size, weight, display: false, color }
}

fn measure(t: &mut dyn TextPainter, text: &str, size: f32, weight: f32) -> f32 {
    if text.is_empty() { 0.0 } else { t.measure(text, style(size, weight, Color::WHITE)) }
}

/// Composición del texto en líneas de `width` píxeles. `titled`: la primera
/// línea va grande, como título.
pub fn layout(text: &str, width: f32, titled: bool, t: &mut dyn TextPainter) -> Vec<VLine> {
    let mut lines = Vec::new();
    let mut top = 0.0;
    let mut start = 0;
    for (index, paragraph) in text.split('\n').enumerate() {
        let title = titled && index == 0;
        let (size, weight) = if title { (TITLE_SIZE, 700.0) } else { (BODY_SIZE, 450.0) };
        let height = (size * 1.55).round();
        let (marker, prefix) = if title { (Marker::None, 0) } else { Marker::of(paragraph) };
        let x = if marker == Marker::None { 0.0 } else { INDENT };
        let room = (width - x).max(size);
        let body = start + prefix;
        let end = start + paragraph.len();
        let mut first = true;
        let mut push = |from: usize, to: usize, first: &mut bool, top: &mut f32| {
            lines.push(VLine { start: from, end: to, paragraph: start, first: *first, marker, x, top: *top, height, size, weight });
            *first = false;
            *top += height;
        };
        // Palabras con su espacio detrás; si una sola no cabe, se corta por letras.
        let mut line_start = body;
        let mut at = body;
        while at < end {
            let word_end = text[at..end].find(' ').map_or(end, |i| at + i + 1);
            if measure(t, &text[line_start..word_end], size, weight) <= room || line_start == at {
                if line_start == at && measure(t, &text[at..word_end], size, weight) > room {
                    // Palabra más larga que la línea.
                    let mut cut = at;
                    for (i, c) in text[at..word_end].char_indices() {
                        let next = at + i + c.len_utf8();
                        if measure(t, &text[at..next], size, weight) > room && cut > at {
                            break;
                        }
                        cut = next;
                    }
                    if cut < word_end {
                        push(line_start, cut, &mut first, &mut top);
                        line_start = cut;
                        at = cut;
                        continue;
                    }
                }
                at = word_end;
            } else {
                push(line_start, at, &mut first, &mut top);
                line_start = at;
            }
        }
        push(line_start, end, &mut first, &mut top);
        start = end + 1;
    }
    lines
}

/// Línea visible que contiene la posición `pos`.
pub fn line_of(lines: &[VLine], pos: usize) -> usize {
    // Al final de una línea partida, el cursor va al principio de la siguiente.
    lines.iter().rposition(|l| l.start <= pos).unwrap_or(0)
}

/// Horizontal de `pos` dentro de su línea.
pub fn x_of(text: &str, line: &VLine, pos: usize, t: &mut dyn TextPainter) -> f32 {
    let from = line.start;
    let pos = pos.clamp(from, line.end);
    line.x + measure(t, &text[from..pos], line.size, line.weight)
}

/// Posición más cercana a `x` en la línea `index`.
pub fn hit_line(text: &str, lines: &[VLine], index: usize, x: f32, t: &mut dyn TextPainter) -> usize {
    let line = &lines[index];
    let mut best = (line.start, f32::MAX);
    let mut pos = line.start;
    loop {
        let d = (x_of(text, line, pos, t) - x).abs();
        if d < best.1 {
            best = (pos, d);
        }
        if pos >= line.end {
            break;
        }
        pos += text[pos..].chars().next().map_or(1, char::len_utf8);
    }
    best.0
}

/// Posición bajo el punto (x, y) del área de texto.
pub fn hit(text: &str, lines: &[VLine], x: f32, y: f32, t: &mut dyn TextPainter) -> usize {
    if lines.is_empty() {
        return 0;
    }
    let index = lines.iter().position(|l| y < l.top + l.height).unwrap_or(lines.len() - 1);
    hit_line(text, lines, index, x, t)
}

#[derive(Debug, Clone, Default)]
pub struct Editor {
    pub text: String,
    pub cursor: usize,
    /// Otro extremo de la selección.
    pub anchor: Option<usize>,
    /// Columna a la que vuelven arriba y abajo.
    pub goal: Option<f32>,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    /// Las letras seguidas se deshacen de una vez.
    typing: bool,
}

fn prev_char(text: &str, pos: usize) -> usize {
    text[..pos].chars().next_back().map_or(0, |c| pos - c.len_utf8())
}

fn next_char(text: &str, pos: usize) -> usize {
    text[pos..].chars().next().map_or(pos, |c| pos + c.len_utf8())
}

impl Editor {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self { cursor: 0, text, ..Self::default() }
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        self.anchor.filter(|&a| a != self.cursor).map(|a| (a.min(self.cursor), a.max(self.cursor)))
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|(a, b)| &self.text[a..b])
    }

    fn snapshot(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.undo.push((self.text.clone(), self.cursor));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.typing = typing;
    }

    pub fn undo(&mut self) -> bool {
        let Some((text, cursor)) = self.undo.pop() else { return false };
        self.redo.push((std::mem::replace(&mut self.text, text), self.cursor));
        self.cursor = cursor.min(self.text.len());
        self.anchor = None;
        self.typing = false;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((text, cursor)) = self.redo.pop() else { return false };
        self.undo.push((std::mem::replace(&mut self.text, text), self.cursor));
        self.cursor = cursor.min(self.text.len());
        self.anchor = None;
        true
    }

    fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.text.replace_range(a..b, "");
        self.cursor = a;
        self.anchor = None;
        true
    }

    /// Escribe o pega en el cursor, sustituyendo lo seleccionado.
    pub fn insert(&mut self, s: &str) {
        let typing = s.chars().count() == 1 && !s.contains([' ', '\n']) && self.selection().is_none();
        self.snapshot(typing);
        self.delete_selection();
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
        self.goal = None;
    }

    /// Intro: en una lista sigue la lista; en un elemento vacío, la termina.
    pub fn newline(&mut self) {
        let start = self.line_start(self.cursor);
        let end = self.text[self.cursor..].find('\n').map_or(self.text.len(), |i| self.cursor + i);
        let (marker, prefix) = if start == 0 { (Marker::None, 0) } else { Marker::of(&self.text[start..end]) };
        if marker != Marker::None && self.selection().is_none() && end - start == prefix {
            self.snapshot(false);
            self.text.replace_range(start..end, "");
            self.cursor = start;
            return;
        }
        let next = match marker {
            Marker::Check(_) => "\n- [ ] ".to_string(),
            Marker::Bullet => format!("\n{}", &self.text[start..start + 2]),
            Marker::None => "\n".into(),
        };
        self.insert(&next);
    }

    pub fn line_start(&self, pos: usize) -> usize {
        self.text[..pos].rfind('\n').map_or(0, |i| i + 1)
    }

    /// Prefijo de marca del párrafo de `pos` (el cursor no entra en él).
    fn prefix_end(&self, pos: usize) -> usize {
        let start = self.line_start(pos);
        if start == 0 {
            return 0;
        }
        let end = self.text[start..].find('\n').map_or(self.text.len(), |i| start + i);
        start + Marker::of(&self.text[start..end]).1
    }

    pub fn backspace(&mut self) {
        if self.selection().is_some() {
            self.snapshot(false);
            self.delete_selection();
            return;
        }
        if self.cursor == 0 {
            return;
        }
        let start = self.line_start(self.cursor);
        // Al principio de una casilla o viñeta, primero se quita la marca.
        let prefix = self.prefix_end(self.cursor);
        let from = if prefix > start && self.cursor == prefix { start } else { prev_char(&self.text, self.cursor) };
        self.snapshot(false);
        self.text.replace_range(from..self.cursor, "");
        self.cursor = from;
        self.goal = None;
    }

    pub fn delete(&mut self) {
        if self.selection().is_some() {
            self.snapshot(false);
            self.delete_selection();
            return;
        }
        if self.cursor >= self.text.len() {
            return;
        }
        self.snapshot(false);
        let next = next_char(&self.text, self.cursor);
        self.text.replace_range(self.cursor..next, "");
    }

    /// Mueve el cursor; con `select` amplía la selección.
    pub fn move_to(&mut self, pos: usize, select: bool) {
        let pos = pos.min(self.text.len());
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        // Dentro de la marca no: al principio del texto del párrafo.
        let prefix = self.prefix_end(pos);
        self.cursor = pos.max(prefix);
        self.typing = false;
    }

    pub fn left(&mut self, select: bool, word: bool) {
        if !select && let Some((a, _)) = self.selection() {
            self.move_to(a, false);
            return;
        }
        let pos = if word { self.word_left() } else { prev_char(&self.text, self.cursor) };
        // Desde el principio de un elemento, al final de la línea anterior.
        let start = self.line_start(self.cursor);
        let pos = if self.cursor == self.prefix_end(self.cursor) && self.cursor > start { start.saturating_sub(1) } else { pos };
        self.move_to(pos, select);
        self.goal = None;
    }

    pub fn right(&mut self, select: bool, word: bool) {
        if !select && let Some((_, b)) = self.selection() {
            self.move_to(b, false);
            return;
        }
        let pos = if word { self.word_right() } else { next_char(&self.text, self.cursor) };
        self.move_to(pos, select);
        self.goal = None;
    }

    fn word_left(&self) -> usize {
        let before = &self.text[..self.cursor];
        let trimmed = before.trim_end_matches(|c: char| !c.is_alphanumeric());
        trimmed.rfind(|c: char| !c.is_alphanumeric()).map_or(0, |i| i + trimmed[i..].chars().next().map_or(1, char::len_utf8))
    }

    fn word_right(&self) -> usize {
        let after = &self.text[self.cursor..];
        let skip = after.find(|c: char| c.is_alphanumeric()).unwrap_or(after.len());
        let rest = &after[skip..];
        self.cursor + skip + rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len())
    }

    /// Selecciona la palabra bajo `pos` (doble clic).
    pub fn select_word(&mut self, pos: usize) {
        let pos = pos.min(self.text.len());
        let is_word = |c: char| c.is_alphanumeric();
        let start = self.text[..pos].rfind(|c: char| !is_word(c)).map_or(0, |i| i + self.text[i..].chars().next().map_or(1, char::len_utf8));
        let end = self.text[pos..].find(|c: char| !is_word(c)).map_or(self.text.len(), |i| pos + i);
        self.anchor = Some(start);
        self.cursor = end;
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
    }

    /// Arriba o abajo `lines` líneas visibles, manteniendo la columna.
    pub fn vertical(&mut self, lines: &[VLine], delta: isize, select: bool, t: &mut dyn TextPainter) {
        if lines.is_empty() {
            return;
        }
        let current = line_of(lines, self.cursor);
        let goal = self.goal.unwrap_or_else(|| x_of(&self.text, &lines[current], self.cursor, t));
        let target = current as isize + delta;
        let pos = if target < 0 {
            0
        } else if target as usize >= lines.len() {
            self.text.len()
        } else {
            hit_line(&self.text, lines, target as usize, goal, t)
        };
        self.move_to(pos, select);
        self.goal = Some(goal);
    }

    /// Inicio o final de la línea visible.
    pub fn line_edge(&mut self, lines: &[VLine], end: bool, select: bool) {
        if lines.is_empty() {
            return;
        }
        let line = &lines[line_of(lines, self.cursor)];
        self.move_to(if end { line.end } else { line.start }, select);
        self.goal = None;
    }

    /// Marca o desmarca la casilla del párrafo que empieza en `paragraph`.
    pub fn toggle_check(&mut self, paragraph: usize) {
        let end = self.text[paragraph..].find('\n').map_or(self.text.len(), |i| paragraph + i);
        let new = match Marker::of(&self.text[paragraph..end]).0 {
            Marker::Check(false) => "- [x] ",
            Marker::Check(true) => "- [ ] ",
            _ => return,
        };
        self.snapshot(false);
        self.text.replace_range(paragraph..paragraph + 6, new);
    }

    /// Convierte el párrafo del cursor en casilla, o la quita (Ctrl+L).
    pub fn toggle_checklist(&mut self) {
        let start = self.line_start(self.cursor);
        if start == 0 {
            return;
        }
        let end = self.text[start..].find('\n').map_or(self.text.len(), |i| start + i);
        let (marker, prefix) = Marker::of(&self.text[start..end]);
        self.snapshot(false);
        let offset = self.cursor - start;
        match marker {
            Marker::Check(_) => {
                self.text.replace_range(start..start + prefix, "");
                self.cursor = start + offset.saturating_sub(prefix);
            }
            _ => {
                self.text.replace_range(start..start + prefix, "- [ ] ");
                self.cursor = start + 6 + offset.saturating_sub(prefix);
            }
        }
        self.anchor = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    #[test]
    fn escribir_borrar_y_deshacer() {
        let mut e = Editor::new("");
        for c in "Hola".chars() {
            e.insert(&c.to_string());
        }
        e.insert(" ");
        for c in "mundo".chars() {
            e.insert(&c.to_string());
        }
        assert_eq!(e.text, "Hola mundo");
        e.backspace();
        assert_eq!(e.text, "Hola mund");
        assert!(e.undo());
        assert_eq!(e.text, "Hola mundo");
        // Las letras seguidas se deshacen juntas.
        e.undo();
        assert_eq!(e.text, "Hola ");
        e.redo();
        assert_eq!(e.text, "Hola mundo");
    }

    #[test]
    fn seleccion_con_mayusculas_y_palabras() {
        let mut e = Editor::new("uno dos tres");
        e.move_to(4, false);
        e.right(true, true);
        assert_eq!(e.selected_text(), Some("dos"));
        e.insert("2");
        assert_eq!(e.text, "uno 2 tres");
        e.select_word(8);
        assert_eq!(e.selected_text(), Some("tres"));
        e.select_all();
        e.backspace();
        assert_eq!(e.text, "");
    }

    #[test]
    fn listas_y_casillas() {
        let mut e = Editor::new("Compras\n- [ ] pan");
        e.move_to(e.text.len(), false);
        e.newline();
        e.insert("leche");
        assert_eq!(e.text, "Compras\n- [ ] pan\n- [ ] leche");
        // Intro en un elemento vacío termina la lista.
        e.newline();
        e.newline();
        assert_eq!(e.text, "Compras\n- [ ] pan\n- [ ] leche\n");
        e.toggle_check(8);
        assert!(e.text.starts_with("Compras\n- [x] pan"));
        // Ctrl+L convierte el párrafo en casilla y la vuelve a quitar.
        e.insert("huevos");
        e.toggle_checklist();
        assert!(e.text.ends_with("\n- [ ] huevos"));
        assert_eq!(e.cursor, e.text.len());
        e.toggle_checklist();
        assert!(e.text.ends_with("\nhuevos"));
        // Retroceso al principio de una viñeta quita la viñeta.
        let mut e = Editor::new("T\n- algo");
        e.move_to(4, false);
        assert_eq!(e.cursor, 4);
        e.backspace();
        assert_eq!(e.text, "T\nalgo");
    }

    #[test]
    fn el_cursor_no_entra_en_la_marca() {
        let mut e = Editor::new("T\n- [ ] pan");
        e.move_to(3, false);
        assert_eq!(e.cursor, 8);
        e.left(false, false);
        assert_eq!(e.cursor, 1);
    }

    #[test]
    fn composicion_titulo_ajuste_y_flechas() {
        let mut t = NoText;
        // NoText: 0,55 × tamaño por letra → 8,25 px por letra del cuerpo.
        let text = "Título\nuna dos tres cuatro cinco seis\n- [x] hecho";
        let lines = layout(text, 100.0, true, &mut t);
        assert_eq!(lines[0].size, TITLE_SIZE);
        assert_eq!(&text[lines[1].start..lines[1].end], "una dos ");
        assert!(lines.iter().all(|l| l.end <= text.len()));
        let last = lines.last().unwrap();
        assert_eq!((last.marker, &text[last.start..last.end]), (Marker::Check(true), "hecho"));
        assert_eq!(last.x, INDENT);
        // Abajo y arriba conservan la columna.
        let mut e = Editor::new(text);
        e.move_to(lines[1].start + 2, false);
        e.vertical(&lines, 1, false, &mut t);
        assert_eq!(line_of(&lines, e.cursor), 2);
        e.vertical(&lines, -1, false, &mut t);
        assert_eq!(e.cursor, lines[1].start + 2);
        // Un clic en una línea.
        let y = lines[1].top + 2.0;
        assert_eq!(hit(text, &lines, 0.0, y, &mut t), lines[1].start);
        // Una palabra que no cabe se parte.
        let long = layout("T\naaaaaaaaaaaaaaaaaaaaaaaaa", 100.0, true, &mut t);
        assert!(long.len() >= 3);
    }
}
