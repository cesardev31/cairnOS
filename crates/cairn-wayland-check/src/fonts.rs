//! Comprobación de las bibliotecas de texto y fuentes realmente instaladas.
use std::{ffi::{CStr, c_char, c_int, c_long, c_uint, c_void}, ptr};

type Handle = *mut c_void;
#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcInit() -> c_int;
    fn FcNameParse(name: *const u8) -> Handle;
    fn FcConfigSubstitute(config: Handle, pattern: Handle, kind: c_int) -> c_int;
    fn FcDefaultSubstitute(pattern: Handle);
    fn FcFontMatch(config: Handle, pattern: Handle, result: *mut c_int) -> Handle;
    fn FcPatternGetString(pattern: Handle, object: *const c_char, index: c_int, value: *mut *mut u8) -> c_int;
    fn FcPatternDestroy(pattern: Handle);
    fn FcFini();
}
#[link(name = "freetype")]
unsafe extern "C" {
    fn FT_Init_FreeType(library: *mut Handle) -> c_int;
    fn FT_New_Face(library: Handle, path: *const c_char, index: c_long, face: *mut Handle) -> c_int;
    fn FT_Set_Char_Size(face: Handle, width: c_long, height: c_long, x_dpi: c_uint, y_dpi: c_uint) -> c_int;
    fn FT_Done_Face(face: Handle) -> c_int;
    fn FT_Done_FreeType(library: Handle) -> c_int;
}
#[repr(C)]
struct GlyphInfo { codepoint: u32, mask: u32, cluster: u32, var1: u32, var2: u32 }
#[link(name = "harfbuzz")]
unsafe extern "C" {
    fn hb_ft_font_create_referenced(face: Handle) -> Handle;
    fn hb_buffer_create() -> Handle;
    fn hb_buffer_add_utf8(buffer: Handle, text: *const c_char, length: c_int, offset: c_uint, item_length: c_int);
    fn hb_buffer_guess_segment_properties(buffer: Handle);
    fn hb_shape(font: Handle, buffer: Handle, features: *const c_void, count: c_uint);
    fn hb_buffer_get_glyph_infos(buffer: Handle, count: *mut c_uint) -> *const GlyphInfo;
    fn hb_buffer_destroy(buffer: Handle);
    fn hb_font_destroy(font: Handle);
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    // ABI de los encabezados públicos de Fontconfig, FreeType y HarfBuzz.
    // Las caras son opacas; GlyphInfo reproduce hb_glyph_info_t (cinco u32).
    unsafe {
        let mut library = ptr::null_mut();
        if FT_Init_FreeType(&mut library) != 0 || FcInit() == 0 { return Err("no se pudieron iniciar las bibliotecas de texto".into()); }
        for family in [c"Onest", c"Bricolage Grotesque"] {
            let pattern = FcNameParse(family.as_ptr().cast());
            if pattern.is_null() { return Err("Fontconfig no pudo crear el patrón".into()); }
            FcConfigSubstitute(ptr::null_mut(), pattern, 0);
            FcDefaultSubstitute(pattern);
            let mut result = 0;
            let matched = FcFontMatch(ptr::null_mut(), pattern, &mut result);
            let (mut file, mut actual_family) = (ptr::null_mut(), ptr::null_mut());
            if matched.is_null() || FcPatternGetString(matched, c"file".as_ptr(), 0, &mut file) != 0
                || FcPatternGetString(matched, c"family".as_ptr(), 0, &mut actual_family) != 0 {
                return Err("Fontconfig no encontró la fuente".into());
            }
            if CStr::from_ptr(actual_family.cast()) != family { return Err("Fontconfig seleccionó una fuente de reserva".into()); }
            let mut face = ptr::null_mut();
            if FT_New_Face(library, file.cast(), 0, &mut face) != 0 || FT_Set_Char_Size(face, 0, 16*64, 96, 96) != 0 {
                return Err("FreeType no pudo cargar la fuente".into());
            }
            let font = hb_ft_font_create_referenced(face);
            let buffer = hb_buffer_create();
            if font.is_null() || buffer.is_null() { return Err("HarfBuzz no pudo crear el buffer".into()); }
            hb_buffer_add_utf8(buffer, c"CairnOS".as_ptr(), -1, 0, -1);
            hb_buffer_guess_segment_properties(buffer);
            hb_shape(font, buffer, ptr::null(), 0);
            let mut count = 0;
            let glyphs = hb_buffer_get_glyph_infos(buffer, &mut count);
            if count != 7 || glyphs.is_null() || std::slice::from_raw_parts(glyphs, count as usize).iter().any(|glyph| glyph.codepoint == 0) {
                return Err("HarfBuzz no generó los siete glifos esperados".into());
            }
            println!("CAIRN_FONT_SHAPING_OK family={} glyphs={count}", family.to_string_lossy());
            hb_buffer_destroy(buffer);
            hb_font_destroy(font);
            FT_Done_Face(face);
            FcPatternDestroy(matched);
            FcPatternDestroy(pattern);
        }
        FT_Done_FreeType(library);
        FcFini();
    }
    Ok(())
}
