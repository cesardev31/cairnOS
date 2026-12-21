//! Calculadora (`CalcApp` en `App.jsx`): pantalla con la operación y su
//! resultado en vivo, teclado de 4 × 5 e historial. Las cuentas las hace
//! [`crate::calc`], el mismo motor que responde en el buscador.
use crate::calc;
use crate::desktop_render::{TextPainter, TextStyle};
use crate::i18n::tr;
use crate::paint::{Canvas, Color, Rect};

pub const KEYS: [&str; 20] = ["C", "(", ")", "÷", "7", "8", "9", "×", "4", "5", "6", "−", "1", "2", "3", "+", "%", "0", ",", "="];
const HISTORY: usize = 20;
const TOP: f32 = 44.0;
const DISPLAY: f32 = 104.0;

#[derive(Debug, Clone, PartialEq)]
enum Hit {
    Key(&'static str),
    History,
    Clear,
    Entry(usize),
}

#[derive(Default)]
pub struct Calculator {
    pub expr: String,
    /// «Error» tras un igual que no se pudo resolver.
    pub error: bool,
    /// Operaciones hechas, la más reciente primero.
    pub history: Vec<(String, String)>,
    pub show_history: bool,
    pressed: Option<&'static str>,
    hits: Vec<(Rect, Hit)>,
}

impl Calculator {
    /// Resultado en vivo de lo escrito.
    pub fn live(&self) -> Option<String> {
        calc::eval(&self.expr).map(calc::format)
    }

    /// Lo que pone la pantalla grande y, encima, la línea pequeña.
    pub fn display(&self) -> (String, String) {
        if self.error {
            return (self.expr.clone(), tr("Error").into());
        }
        match self.live() {
            Some(v) if v != self.expr => (self.expr.clone(), v),
            _ => (String::new(), if self.expr.is_empty() { "0".into() } else { self.expr.clone() }),
        }
    }

    pub fn press(&mut self, key: &str) {
        match key {
            "C" => {
                self.expr.clear();
                self.error = false;
            }
            "⌫" => {
                self.error = false;
                self.expr.pop();
            }
            "=" => match self.live() {
                Some(v) => {
                    if v != self.expr {
                        self.history.insert(0, (self.expr.clone(), v.clone()));
                        self.history.truncate(HISTORY);
                    }
                    self.expr = v;
                    self.error = false;
                }
                None => self.error = !self.expr.is_empty(),
            },
            k => {
                if self.error {
                    self.expr.clear();
                    self.error = false;
                }
                // Un decimal con el separador del idioma.
                let k = if k == "," { calc::decimal() } else { k };
                self.expr.push_str(k);
            }
        }
    }

    /// Tecla física a tecla de la calculadora.
    pub fn typed(text: &str) -> Option<&'static str> {
        Some(match text {
            "*" | "x" | "X" | "×" => "×",
            "/" | "÷" => "÷",
            "-" | "−" => "−",
            "+" => "+",
            "." | "," => ",",
            "=" => "=",
            "%" => "%",
            "(" => "(",
            ")" => ")",
            "c" | "C" => "C",
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => KEYS.iter().find(|k| **k == d)?,
            _ => return None,
        })
    }

    pub fn copy_text(&self) -> String {
        self.live().unwrap_or_else(|| self.expr.clone())
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h).map(|h| h.1.clone())
    }

    pub fn hovering(&self, x: f32, y: f32) -> bool {
        self.hit(x, y).is_some()
    }

    pub fn click(&mut self, x: f32, y: f32) {
        match self.hit(x, y) {
            Some(Hit::Key(k)) => {
                self.pressed = Some(k);
                self.press(k);
            }
            Some(Hit::History) => self.show_history = !self.show_history,
            Some(Hit::Clear) => self.history.clear(),
            Some(Hit::Entry(i)) => {
                // El fondo del panel no hace nada.
                if let Some((_, v)) = self.history.get(i) {
                    self.expr = v.clone();
                    self.error = false;
                    self.show_history = false;
                }
            }
            None => {}
        }
    }

    pub fn release(&mut self) {
        self.pressed = None;
    }

    pub fn paint(&mut self, w: u32, h: u32, t: &mut dyn TextPainter) -> Canvas {
        let mut c = Canvas::new(w as usize, h as usize);
        self.hits.clear();
        let (_, pref) = crate::preferences::cached();
        let pref = pref.unwrap_or_default();
        let theme = crate::preferences::theme(&pref);
        let dark = pref.dark();
        let fg: Color = theme.text.into();
        let muted: Color = theme.muted.into();
        let accent: Color = theme.accent.into();
        let line = if dark { Color::WHITE.with_alpha(0.08) } else { Color::BLACK.with_alpha(0.08) };
        let card = if dark { Color::WHITE.with_alpha(0.06) } else { Color::WHITE };
        let (wf, hf) = (w as f32, h as f32);
        c.fill_rounded(Rect::new(0., 0., wf, hf), 20., Color::hex(if dark { 0x141729 } else { 0xf6f7fb }).with_alpha(0.96));

        // Historial, arriba a la derecha.
        let clock = Rect::new(wf - 44., 8., 30., 30.);
        if self.show_history {
            c.fill_rounded(clock, 8., accent.with_alpha(0.16));
        }
        crate::icon::draw(&mut c, "Clock", Rect::new(clock.x + 7., clock.y + 7., 16., 16.), 1.8, if self.show_history { accent } else { muted });
        self.hits.push((clock, Hit::History));

        // Pantalla: operación pequeña y resultado grande, a la derecha.
        let (small, big) = self.display();
        let right = wf - 20.;
        draw_right(&mut c, t, right, TOP + DISPLAY - 56., &small, 15., 450., muted, wf - 40.);
        let size = fit_size(t, &big, wf - 40., 38.);
        draw_right(&mut c, t, right, TOP + DISPLAY - 12., &big, size, 620., if self.error { Color::hex(0xe5565f) } else { fg }, wf - 40.);

        // Teclado.
        let pad = 12.;
        let gap = 8.;
        let top = TOP + DISPLAY + 4.;
        let kw = (wf - pad * 2. - gap * 3.) / 4.;
        let kh = (hf - top - pad - gap * 4.) / 5.;
        for (i, &k) in KEYS.iter().enumerate() {
            let r = Rect::new(pad + (i % 4) as f32 * (kw + gap), top + (i / 4) as f32 * (kh + gap), kw, kh);
            let inset = if self.pressed == Some(k) { 2. } else { 0. };
            let r = Rect::new(r.x + inset, r.y + inset, r.w - inset * 2., r.h - inset * 2.);
            let (bg, ink) = match k {
                "=" => (accent, Color::WHITE),
                "÷" | "×" | "−" | "+" => (accent.with_alpha(0.16), accent),
                "C" => (Color::hex(0xe5565f).with_alpha(0.16), Color::hex(0xe5565f)),
                _ => (card, fg),
            };
            c.fill_rounded(r, 16., bg);
            if bg == card {
                c.stroke_rounded(r, 16., 1., line);
            }
            let label = if k == "," { calc::decimal() } else { k };
            let s = style(if matches!(k, "÷" | "×" | "−" | "+" | "=") { 24. } else { 19. }, 520., ink);
            let lw = t.measure(label, s);
            t.draw(&mut c, r.x + (r.w - lw) * 0.5, r.y + r.h * 0.5 + s.size_px * 0.36, label, s);
            self.hits.push((r, Hit::Key(k)));
        }

        if self.show_history {
            self.history_panel(&mut c, t, wf, hf, dark, fg, muted, accent);
        }
        c
    }

    #[allow(clippy::too_many_arguments)]
    fn history_panel(&mut self, c: &mut Canvas, t: &mut dyn TextPainter, wf: f32, hf: f32, dark: bool, fg: Color, muted: Color, accent: Color) {
        let panel = Rect::new(0., TOP, wf, hf - TOP);
        c.fill_rounded(panel, 18., Color::hex(if dark { 0x1b1f36 } else { 0xffffff }));
        // Todo lo de debajo queda tapado.
        self.hits.retain(|(_, h)| *h == Hit::History);
        self.hits.push((panel, Hit::Entry(usize::MAX)));
        t.draw(c, 18., TOP + 30., tr("Historial"), style(14., 650., fg));
        if !self.history.is_empty() {
            let s = style(12.5, 550., accent);
            let label = tr("Borrar");
            let lw = t.measure(label, s);
            let r = Rect::new(wf - 18. - lw - 20., TOP + 12., lw + 20., 28.);
            c.fill_rounded(r, 8., accent.with_alpha(0.12));
            t.draw(c, r.x + 10., r.y + 19., label, s);
            self.hits.push((r, Hit::Clear));
        } else {
            let s = style(12.5, 450., muted);
            let label = tr("Aún no hay operaciones.");
            let lw = t.measure(label, s);
            t.draw(c, (wf - lw) * 0.5, TOP + 84., label, s);
        }
        let mut y = TOP + 52.;
        for (i, (e, v)) in self.history.iter().enumerate() {
            if y + 48. > hf {
                break;
            }
            let r = Rect::new(8., y, wf - 16., 48.);
            draw_right(c, t, wf - 18., y + 18., e, 12., 450., muted, wf - 36.);
            draw_right(c, t, wf - 18., y + 40., &format!("= {v}"), 17., 520., fg, wf - 36.);
            self.hits.push((r, Hit::Entry(i)));
            y += 52.;
        }
    }
}

fn style(size_px: f32, weight: f32, color: Color) -> TextStyle {
    TextStyle { size_px, weight, display: false, color }
}

/// Texto alineado a la derecha; si no cabe se ve el final.
#[allow(clippy::too_many_arguments)]
fn draw_right(c: &mut Canvas, t: &mut dyn TextPainter, right: f32, baseline: f32, text: &str, size: f32, weight: f32, color: Color, max: f32) {
    let s = style(size, weight, color);
    let mut shown = text;
    while t.measure(shown, s) > max && !shown.is_empty() {
        let mut chars = shown.chars();
        chars.next();
        shown = chars.as_str();
    }
    let w = t.measure(shown, s);
    t.draw(c, right - w, baseline, shown, s);
}

/// El número grande encoge para caber entero, hasta la mitad.
fn fit_size(t: &mut dyn TextPainter, text: &str, max: f32, size: f32) -> f32 {
    let w = t.measure(text, style(size, 620., Color::WHITE));
    if w <= max { size } else { (size * max / w).max(size * 0.5) }
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod ui {
    use super::*;
    use crate::app_window::{AppUi, Cursor, Key};

    struct App {
        calc: Calculator,
        dirty: bool,
        closed: bool,
    }

    impl AppUi for App {
        fn title(&self) -> String {
            tr("Calculadora").into()
        }
        fn app_id(&self) -> &str {
            "org.cairnos.Calculator"
        }
        fn size(&self) -> (u32, u32) {
            (340, 540)
        }
        fn min_size(&self) -> (u32, u32) {
            (300, 460)
        }
        fn paint(&mut self, w: u32, h: u32, t: &mut dyn TextPainter) -> Canvas {
            self.calc.paint(w, h, t)
        }
        fn pointer(&mut self, x: f32, y: f32) -> Cursor {
            if self.calc.hovering(x, y) { Cursor::Pointer } else { Cursor::Default }
        }
        fn press(&mut self, x: f32, y: f32, _: bool, _: bool) {
            self.calc.click(x, y);
            self.dirty = true;
        }
        fn release(&mut self) {
            self.calc.release();
            self.dirty = true;
        }
        fn scroll(&mut self, _: f32) {}
        fn key(&mut self, key: Key) {
            let c = &mut self.calc;
            match key {
                Key::Enter => c.press("="),
                Key::Backspace | Key::Delete => c.press("⌫"),
                Key::Escape if c.show_history => c.show_history = false,
                Key::Escape => c.press("C"),
                Key::Ctrl('c') => {
                    crate::clipboard::request_set(&c.copy_text());
                }
                Key::Ctrl('v') => {}
                Key::Ctrl('h') => c.show_history = !c.show_history,
                Key::Text(s) => {
                    if let Some(k) = Calculator::typed(&s) {
                        c.press(k);
                    }
                }
                _ => return,
            }
            self.dirty = true;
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
        crate::app_window::run(App { calc: Calculator::default(), dirty: true, closed: false }).map(|_| ())
    }
}
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub use ui::run;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    fn es() -> std::sync::MutexGuard<'static, ()> {
        let lock = crate::i18n::test_lock();
        crate::i18n::set("es");
        lock
    }

    #[test]
    fn teclas_resultado_en_vivo_e_igual() {
        let _l = es();
        let mut c = Calculator::default();
        for k in ["1", "2", "×", "3", "+", "0", ",", "5"] {
            c.press(k);
        }
        assert_eq!(c.display(), ("12×3+0,5".into(), "36,5".into()));
        c.press("=");
        assert_eq!(c.expr, "36,5");
        assert_eq!(c.history, [("12×3+0,5".into(), "36,5".into())]);
        // Se sigue operando con el resultado.
        c.press("÷");
        c.press("2");
        c.press("=");
        assert_eq!(c.expr, "18,25");
    }

    #[test]
    fn error_borrar_y_teclado_fisico() {
        let _l = es();
        let mut c = Calculator::default();
        assert_eq!(c.display().1, "0");
        for k in ["5", "÷", "0", "="] {
            c.press(k);
        }
        assert!(c.error);
        assert_eq!(c.display().1, "Error");
        c.press("7");
        assert_eq!((c.expr.as_str(), c.error), ("7", false));
        c.press("⌫");
        assert_eq!(c.expr, "");
        assert_eq!(Calculator::typed("*"), Some("×"));
        assert_eq!(Calculator::typed("."), Some(","));
        assert_eq!(Calculator::typed("9"), Some("9"));
        assert_eq!(Calculator::typed("a"), None);
    }

    #[test]
    fn el_raton_pulsa_teclas_y_abre_el_historial() {
        let _l = es();
        let mut c = Calculator::default();
        c.paint(340, 540, &mut NoText);
        let center = |c: &Calculator, k: &str| {
            let r = c.hits.iter().find(|(_, h)| *h == Hit::Key(KEYS.iter().find(|x| **x == k).unwrap())).unwrap().0;
            (r.x + r.w / 2., r.y + r.h / 2.)
        };
        for k in ["7", "+", "8", "="] {
            let (x, y) = center(&c, k);
            c.click(x, y);
            c.release();
        }
        assert_eq!(c.expr, "15");
        c.click(340. - 30., 22.);
        assert!(c.show_history);
        c.paint(340, 540, &mut NoText);
        let entry = c.hits.iter().find(|(_, h)| *h == Hit::Entry(0)).unwrap().0;
        c.expr.clear();
        c.click(entry.x + 10., entry.y + 10.);
        assert_eq!((c.expr.as_str(), c.show_history), ("15", false));
    }

    /// Con `CAIRN_CALCULATOR_PREVIEW=<carpeta>` guarda la ventana con fuentes reales.
    #[cfg(feature = "fonts")]
    #[test]
    fn vista_previa() {
        let Some(dir) = std::env::var_os("CAIRN_CALCULATOR_PREVIEW") else { return };
        let _l = es();
        let mut text = crate::text::FontText::new().expect("fuentes del escritorio");
        let mut c = Calculator::default();
        for k in ["1", "2", "×", "3", "+", "1", "0", "%"] {
            c.press(k);
        }
        let dir = std::path::Path::new(&dir);
        std::fs::write(dir.join("calculator.ppm"), c.paint(340, 540, &mut text).to_ppm()).unwrap();
        c.press("=");
        c.show_history = true;
        std::fs::write(dir.join("calculator-history.ppm"), c.paint(340, 540, &mut text).to_ppm()).unwrap();
    }
}
