//! Texto con las bibliotecas de CairnOS: Fontconfig elige Onest y Bricolage
//! Grotesque, FreeType rasteriza los glifos y fija el eje `wght` de la fuente
//! variable. Noto Emoji aporta los glifos ausentes en las familias principales.
//!
//! FreeType expone `FT_FaceRec` y `FT_GlyphSlotRec` como estructuras públicas
//! estables; se leen solo los campos necesarios con los desplazamientos de su
//! ABI LP64 y se valida el resultado al cargar cada cara.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_void};
use std::ptr;
use std::sync::Arc;

use crate::desktop_render::{TextPainter, TextStyle};
use crate::paint::Canvas;

type Handle = *mut c_void;

#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcInit() -> c_int;
    fn FcNameParse(name: *const u8) -> Handle;
    fn FcConfigSubstitute(config: Handle, pattern: Handle, kind: c_int) -> c_int;
    fn FcDefaultSubstitute(pattern: Handle);
    fn FcFontMatch(config: Handle, pattern: Handle, result: *mut c_int) -> Handle;
    fn FcPatternGetString(
        pattern: Handle,
        object: *const c_char,
        index: c_int,
        value: *mut *mut u8,
    ) -> c_int;
    fn FcPatternDestroy(pattern: Handle);
}

#[link(name = "freetype")]
unsafe extern "C" {
    fn FT_Init_FreeType(library: *mut Handle) -> c_int;
    fn FT_New_Face(library: Handle, path: *const c_char, index: c_long, face: *mut Handle)
    -> c_int;
    fn FT_Set_Pixel_Sizes(face: Handle, width: c_uint, height: c_uint) -> c_int;
    fn FT_Get_Char_Index(face: Handle, code: c_long) -> c_uint;
    fn FT_Load_Char(face: Handle, code: c_long, flags: i32) -> c_int;
    fn FT_Set_Var_Design_Coordinates(face: Handle, count: c_uint, coords: *const c_long) -> c_int;
    fn FT_Done_Face(face: Handle) -> c_int;
}

const FT_LOAD_RENDER: i32 = 1 << 2;
const FT_FACE_FLAG_MULTIPLE_MASTERS: c_long = 1 << 8;
// Desplazamientos LP64 de los encabezados públicos de FreeType 2.
const FACE_FLAGS: usize = 16;
const FACE_GLYPH: usize = 152;
const SLOT_ADVANCE_X: usize = 128;
const SLOT_BITMAP_ROWS: usize = 152;
const SLOT_BITMAP_WIDTH: usize = 156;
const SLOT_BITMAP_PITCH: usize = 160;
const SLOT_BITMAP_BUFFER: usize = 168;
const SLOT_BITMAP_PIXEL_MODE: usize = 178;
const SLOT_BITMAP_LEFT: usize = 192;
const SLOT_BITMAP_TOP: usize = 196;
const FT_PIXEL_MODE_GRAY: u8 = 2;

unsafe fn field<T: Copy>(base: Handle, offset: usize) -> T {
    unsafe { ptr::read_unaligned((base as *const u8).add(offset) as *const T) }
}

#[derive(Clone)]
struct Glyph {
    advance: f32,
    left: i32,
    top: i32,
    width: usize,
    rows: usize,
    mask: Vec<u8>,
}

struct Face {
    handle: Handle,
    variable: bool,
}

/// Rasterizador de texto con caché de glifos por (familia, tamaño, peso, carácter).
pub struct FontText {
    body: Face,
    display: Face,
    emoji: Option<Face>,
    cache: HashMap<(bool, u32, u32, char), Option<Arc<Glyph>>>,
    _library: Handle,
}

fn locate(family: &CStr) -> Result<CString, String> {
    unsafe {
        let pattern = FcNameParse(family.as_ptr().cast());
        if pattern.is_null() {
            return Err("Fontconfig no pudo crear el patrón".into());
        }
        FcConfigSubstitute(ptr::null_mut(), pattern, 0);
        FcDefaultSubstitute(pattern);
        let mut result = 0;
        let matched = FcFontMatch(ptr::null_mut(), pattern, &mut result);
        let (mut file, mut found) = (ptr::null_mut(), ptr::null_mut());
        let ok = !matched.is_null()
            && FcPatternGetString(matched, c"file".as_ptr(), 0, &mut file) == 0
            && FcPatternGetString(matched, c"family".as_ptr(), 0, &mut found) == 0
            && CStr::from_ptr(found.cast()) == family;
        let path = ok.then(|| CStr::from_ptr(file.cast()).to_owned());
        if !matched.is_null() {
            FcPatternDestroy(matched);
        }
        FcPatternDestroy(pattern);
        path.ok_or_else(|| format!("Fontconfig no encontró {}", family.to_string_lossy()))
    }
}

impl FontText {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let mut library = ptr::null_mut();
            if FT_Init_FreeType(&mut library) != 0 || FcInit() == 0 {
                return Err("no se pudieron iniciar FreeType y Fontconfig".into());
            }
            let open = |family: &CStr| -> Result<Face, String> {
                let path = locate(family)?;
                let mut handle = ptr::null_mut();
                if FT_New_Face(library, path.as_ptr(), 0, &mut handle) != 0 {
                    return Err(format!("FreeType no pudo abrir {}", path.to_string_lossy()));
                }
                let flags: c_long = field(handle, FACE_FLAGS);
                Ok(Face {
                    handle,
                    variable: flags & FT_FACE_FLAG_MULTIPLE_MASTERS != 0,
                })
            };
            let mut text = Self {
                body: open(c"Onest")?,
                display: open(c"Bricolage Grotesque")?,
                emoji: open(c"Noto Emoji").ok(),
                cache: HashMap::new(),
                _library: library,
            };
            // Comprueba que la lectura de la ABI produce glifos plausibles.
            let style = TextStyle {
                size_px: 32.0,
                weight: 400.0,
                display: false,
                color: crate::paint::Color::WHITE,
            };
            match text.glyph('H', style) {
                Some(g)
                    if g.rows > 10
                        && g.rows < 40
                        && g.width > 5
                        && g.advance > 10.0
                        && g.advance < 40.0 => {}
                _ => return Err("FreeType devolvió un glifo inesperado; ABI no compatible".into()),
            }
            Ok(text)
        }
    }

    fn glyph(&mut self, c: char, style: TextStyle) -> Option<Arc<Glyph>> {
        // Selectores y unión no tienen un glifo visible por separado.
        if matches!(c, '\u{fe0e}' | '\u{fe0f}' | '\u{200d}') { return None; }
        let key = (
            style.display,
            style.size_px.round() as u32,
            style.weight.round() as u32,
            c,
        );
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        let face = if style.display {
            &self.display
        } else {
            &self.body
        };
        // FreeType devuelve .notdef sin error si la fuente no contiene el carácter.
        // Buscar respaldo antes de rasterizar; las mediciones usan la misma cara.
        let face = if unsafe { FT_Get_Char_Index(face.handle, c as c_long) } == 0 {
            self.emoji.as_ref().filter(|f| unsafe { FT_Get_Char_Index(f.handle, c as c_long) } != 0).unwrap_or(face)
        } else { face };
        let glyph = unsafe {
            if face.variable {
                // El primer eje de Onest y Bricolage Grotesque es `wght` (16.16).
                let coords = [(style.weight * 65536.0) as c_long];
                FT_Set_Var_Design_Coordinates(face.handle, 1, coords.as_ptr());
            }
            if FT_Set_Pixel_Sizes(face.handle, 0, key.1) != 0
                || FT_Load_Char(face.handle, c as c_long, FT_LOAD_RENDER) != 0
            {
                None
            } else {
                let slot: Handle = field(face.handle, FACE_GLYPH);
                let rows = field::<u32>(slot, SLOT_BITMAP_ROWS) as usize;
                let width = field::<u32>(slot, SLOT_BITMAP_WIDTH) as usize;
                let pitch = field::<i32>(slot, SLOT_BITMAP_PITCH);
                let buffer: *const u8 = field(slot, SLOT_BITMAP_BUFFER);
                let mode: u8 = field(slot, SLOT_BITMAP_PIXEL_MODE);
                let mut mask = vec![0u8; width * rows];
                if rows > 0
                    && width > 0
                    && !buffer.is_null()
                    && mode == FT_PIXEL_MODE_GRAY
                    && pitch > 0
                {
                    for y in 0..rows {
                        let src = std::slice::from_raw_parts(buffer.add(y * pitch as usize), width);
                        mask[y * width..(y + 1) * width].copy_from_slice(src);
                    }
                }
                Some(Glyph {
                    advance: field::<c_long>(slot, SLOT_ADVANCE_X) as f32 / 64.0,
                    left: field(slot, SLOT_BITMAP_LEFT),
                    top: field(slot, SLOT_BITMAP_TOP),
                    width,
                    rows,
                    mask,
                })
            }
        };
        let glyph = glyph.map(Arc::new);
        self.cache.insert(key, glyph.clone());
        glyph
    }
}

impl TextPainter for FontText {
    fn draw(
        &mut self,
        canvas: &mut Canvas,
        x: f32,
        baseline: f32,
        text: &str,
        style: TextStyle,
    ) -> f32 {
        let mut pen = x;
        for c in text.chars() {
            if let Some(g) = self.glyph(c, style) {
                canvas.blend_mask(
                    &g.mask,
                    g.width,
                    g.rows,
                    (pen.round() as i32 + g.left, baseline.round() as i32 - g.top),
                    style.color,
                );
                pen += g.advance;
            }
        }
        pen - x
    }

    fn measure(&mut self, text: &str, style: TextStyle) -> f32 {
        text.chars()
            .filter_map(|c| self.glyph(c, style))
            .map(|g| g.advance)
            .sum()
    }
}

impl Drop for FontText {
    fn drop(&mut self) {
        unsafe {
            FT_Done_Face(self.body.handle);
            FT_Done_Face(self.display.handle);
            if let Some(face) = &self.emoji { FT_Done_Face(face.handle); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emoji_fallback_has_pixels_and_reuses_cached_bitmap() {
        let mut text = FontText::new().expect("Onest, Bricolage Grotesque y Noto Emoji disponibles");
        let style = TextStyle { size_px: 16.0, weight: 400.0, display: false, color: crate::paint::Color::WHITE };
        let face = text.emoji.as_ref().expect("Noto Emoji instalada");
        assert_ne!(unsafe { FT_Get_Char_Index(face.handle, '🚀' as c_long) }, 0);
        assert_eq!(unsafe { FT_Get_Char_Index(text.body.handle, '🚀' as c_long) }, 0);
        let glyph = text.glyph('🚀', style).unwrap();
        assert!(glyph.mask.iter().any(|v| *v > 0));
        assert!(glyph.advance > 0.0);
        let cached = text.glyph('🚀', style).unwrap();
        assert!(Arc::ptr_eq(&glyph, &cached));
        let mut canvas = Canvas::new(100, 40);
        let width = text.draw(&mut canvas, 0.0, 30.0, "🚀🔔", style);
        assert!(canvas.data.iter().any(|p| p[3] > 0.0));
        assert_eq!(width, text.measure("🚀🔔", style));
        assert_eq!(text.measure("🚀\u{fe0f}", style), text.measure("🚀", style));
    }
}
