//! Tema de iconos «Cairn» (freedesktop) generado en PNG desde lucide.
//!
//! GTK3 sin librsvg no dibuja SVG, así que el tema se rasteriza al compilar:
//! - a 16 y 24 px, glifos lucide de línea, como el panel lateral del prototipo;
//! - a 32 px o más, las carpetas son el dibujo índigo con papel de la app
//!   Archivos y los archivos un documento claro con su glifo.
//!
//! Los iconos `-symbolic` (barras de herramientas) son siempre de línea.

use std::io::Write;
use std::path::Path;

use crate::icon;
use crate::paint::{Canvas, Color, Rect, Shadow};

/// Tamaños del tema (directorios `NxN/<contexto>`).
pub const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 96, 128];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Art {
    /// Carpeta índigo con el glifo opcional del tipo de carpeta.
    Folder(Option<&'static str>),
    /// Documento con el glifo del tipo de archivo.
    Document(&'static str),
    /// Solo el glifo lucide (dispositivos, acciones).
    Glyph,
}

/// (nombre freedesktop, contexto, glifo lucide, dibujo a tamaño grande).
const ICONS: &[(&str, &str, &str, Art)] = &[
    ("folder", "places", "Folder", Art::Folder(None)),
    ("folder-open", "places", "FolderOpen", Art::Folder(None)),
    ("user-home", "places", "Home", Art::Folder(Some("Home"))),
    ("user-desktop", "places", "Monitor", Art::Folder(Some("Monitor"))),
    ("folder-documents", "places", "FileText", Art::Folder(Some("FileText"))),
    ("folder-download", "places", "Download", Art::Folder(Some("Download"))),
    ("folder-pictures", "places", "Image", Art::Folder(Some("Image"))),
    ("folder-music", "places", "Music2", Art::Folder(Some("Music2"))),
    ("folder-videos", "places", "Film", Art::Folder(Some("Film"))),
    ("folder-templates", "places", "Layers", Art::Folder(Some("Layers"))),
    ("folder-publicshare", "places", "Globe", Art::Folder(Some("Globe"))),
    ("folder-remote", "places", "Network", Art::Folder(Some("Network"))),
    ("user-trash", "places", "Trash2", Art::Glyph),
    ("user-trash-full", "places", "Trash2", Art::Glyph),
    ("user-bookmarks", "places", "Star", Art::Glyph),
    ("network-workgroup", "places", "Network", Art::Glyph),
    ("drive-harddisk", "devices", "HardDrive", Art::Glyph),
    ("drive-removable-media", "devices", "Usb", Art::Glyph),
    ("media-optical", "devices", "Disc", Art::Glyph),
    ("computer", "devices", "Monitor", Art::Glyph),
    ("network-server", "places", "Server", Art::Glyph),
    ("text-x-generic", "mimetypes", "FileText", Art::Document("FileText")),
    ("unknown", "mimetypes", "File", Art::Document("File")),
    ("application-x-generic", "mimetypes", "File", Art::Document("File")),
    ("application-octet-stream", "mimetypes", "File", Art::Document("File")),
    ("text-x-script", "mimetypes", "FileCode", Art::Document("FileCode")),
    ("application-x-executable", "mimetypes", "FileTerminal", Art::Document("FileTerminal")),
    ("application-x-shellscript", "mimetypes", "FileTerminal", Art::Document("FileTerminal")),
    ("image-x-generic", "mimetypes", "FileImage", Art::Document("FileImage")),
    ("audio-x-generic", "mimetypes", "FileAudio", Art::Document("FileAudio")),
    ("video-x-generic", "mimetypes", "FileVideo", Art::Document("FileVideo")),
    ("package-x-generic", "mimetypes", "FileArchive", Art::Document("FileArchive")),
    ("x-office-document", "mimetypes", "FileText", Art::Document("FileText")),
    ("inode-directory", "mimetypes", "Folder", Art::Folder(None)),
    ("go-previous", "actions", "ArrowLeft", Art::Glyph),
    ("go-next", "actions", "ArrowRight", Art::Glyph),
    ("go-up", "actions", "ArrowUp", Art::Glyph),
    ("go-home", "actions", "Home", Art::Glyph),
    ("view-refresh", "actions", "RefreshCw", Art::Glyph),
    ("edit-find", "actions", "Search", Art::Glyph),
    ("system-search", "actions", "Search", Art::Glyph),
    ("view-grid", "actions", "LayoutGrid", Art::Glyph),
    ("view-list", "actions", "List", Art::Glyph),
    ("view-list-icons", "actions", "LayoutGrid", Art::Glyph),
    ("view-list-details", "actions", "List", Art::Glyph),
    ("view-list-compact", "actions", "List", Art::Glyph),
    ("open-menu", "actions", "Menu", Art::Glyph),
    ("view-more", "actions", "MoreHorizontal", Art::Glyph),
    ("folder-new", "actions", "FolderPlus", Art::Glyph),
    ("document-new", "actions", "FilePlus", Art::Glyph),
    ("list-add", "actions", "Plus", Art::Glyph),
    ("list-remove", "actions", "Minus", Art::Glyph),
    ("edit-delete", "actions", "Trash2", Art::Glyph),
    ("edit-copy", "actions", "Copy", Art::Glyph),
    ("edit-cut", "actions", "Scissors", Art::Glyph),
    ("edit-paste", "actions", "ClipboardPaste", Art::Glyph),
    ("edit-undo", "actions", "Undo2", Art::Glyph),
    ("edit-redo", "actions", "RotateCw", Art::Glyph),
    ("document-open-recent", "actions", "Clock", Art::Glyph),
    ("document-save", "actions", "Save", Art::Glyph),
    ("window-close", "actions", "X", Art::Glyph),
    ("process-stop", "actions", "X", Art::Glyph),
    ("zoom-in", "actions", "ZoomIn", Art::Glyph),
    ("zoom-out", "actions", "ZoomOut", Art::Glyph),
    ("bookmark-new", "actions", "Star", Art::Glyph),
    ("emblem-symbolic-link", "emblems", "Link", Art::Glyph),
    ("dialog-information", "status", "Info", Art::Glyph),
    ("dialog-warning", "status", "Info", Art::Glyph),
    ("system-file-manager", "apps", "Folder", Art::Folder(None)),
    ("org.xfce.thunar", "apps", "Folder", Art::Folder(None)),
    ("utilities-terminal", "apps", "Terminal", Art::Glyph),
];

const TEXT: u32 = 0xeef0ff;
const ACCENT_TOP: u32 = 0x858ae3;
const ACCENT_BOTTOM: u32 = 0x5b60d8;

/// Dibuja un icono a `size` px.
fn render(glyph: &str, art: Art, size: u32, symbolic: bool) -> Canvas {
    let s = size as f32;
    let mut canvas = Canvas::new(size as usize, size as usize);
    let line = symbolic || size <= 24 || art == Art::Glyph;
    if line {
        let pad = s * 0.08;
        icon::draw(
            &mut canvas,
            glyph,
            Rect::new(pad, pad, s - 2.0 * pad, s - 2.0 * pad),
            if size <= 16 { 2.2 } else { 2.0 },
            Color::hex(TEXT),
        );
        return canvas;
    }
    match art {
        Art::Folder(inner) => folder(&mut canvas, s, inner),
        Art::Document(inner) => document(&mut canvas, s, inner),
        Art::Glyph => {}
    }
    canvas
}

/// Carpeta de la app Archivos: pestaña trasera, papel blanco y frente índigo.
pub(crate) fn folder(canvas: &mut Canvas, s: f32, inner: Option<&str>) {
    let r = s * 0.07;
    let back = Rect::new(s * 0.06, s * 0.16, s * 0.88, s * 0.70);
    canvas.fill_rounded(back, r, Color::hex(0x4a4fc4));
    canvas.fill_rounded(Rect::new(s * 0.06, s * 0.12, s * 0.36, s * 0.16), r, Color::hex(0x4a4fc4));
    canvas.fill_rounded(Rect::new(s * 0.16, s * 0.18, s * 0.68, s * 0.40), r * 0.6, Color::WHITE.with_alpha(0.95));
    canvas.fill_rounded(Rect::new(s * 0.22, s * 0.24, s * 0.40, s * 0.03), r * 0.3, Color::hex(0xc9cbf2));
    let front = Rect::new(s * 0.06, s * 0.30, s * 0.88, s * 0.58);
    canvas.drop_shadow(
        front,
        r,
        Shadow { offset_x: 0.0, offset_y: s * 0.02, blur: s * 0.06, spread: 0.0, color: Color::BLACK.with_alpha(0.25) },
    );
    canvas.fill_rounded_with(front, r, |t| {
        crate::paint::gradient_at(&[(0.0, Color::hex(ACCENT_TOP)), (1.0, Color::hex(ACCENT_BOTTOM))], t)
    });
    canvas.inset_highlight(front, r, Color::WHITE.with_alpha(0.35));
    if let Some(glyph) = inner {
        let g = s * 0.26;
        icon::draw(canvas, glyph, Rect::new((s - g) * 0.5, s * 0.47, g, g), 2.2, Color::WHITE.with_alpha(0.9));
    }
}

/// Documento claro con la esquina doblada y el glifo del tipo.
pub(crate) fn document(canvas: &mut Canvas, s: f32, glyph: &str) {
    let page = Rect::new(s * 0.18, s * 0.06, s * 0.64, s * 0.86);
    canvas.drop_shadow(
        page,
        s * 0.06,
        Shadow { offset_x: 0.0, offset_y: s * 0.02, blur: s * 0.06, spread: 0.0, color: Color::BLACK.with_alpha(0.25) },
    );
    canvas.fill_rounded_with(page, s * 0.06, |t| {
        crate::paint::gradient_at(&[(0.0, Color::hex(0xf4f5ff)), (1.0, Color::hex(0xd9dbf7))], t)
    });
    let g = s * 0.36;
    icon::draw(canvas, glyph, Rect::new((s - g) * 0.5, s * 0.36, g, g), 2.0, Color::hex(ACCENT_BOTTOM));
}

/// Escribe el tema completo en `dir` (`/usr/share/icons/Cairn`).
pub fn write_theme(dir: &Path) -> std::io::Result<usize> {
    let mut directories = Vec::new();
    let mut count = 0;
    for size in SIZES {
        for context in ["places", "devices", "mimetypes", "actions", "emblems", "status", "apps"] {
            let sub = format!("{size}x{size}/{context}");
            std::fs::create_dir_all(dir.join(&sub))?;
            directories.push((sub, size, context));
        }
    }
    for &(name, context, glyph, art) in ICONS {
        for size in SIZES {
            let sub = dir.join(format!("{size}x{size}/{context}"));
            write_png(&sub.join(format!("{name}.png")), &render(glyph, art, size, false))?;
            write_png(&sub.join(format!("{name}-symbolic.png")), &render(glyph, art, size, true))?;
            count += 2;
        }
    }
    let mut index = String::from(
        "[Icon Theme]\nName=Cairn\nComment=Iconos de CairnOS (lucide)\nInherits=hicolor\n",
    );
    index.push_str("Directories=");
    index.push_str(&directories.iter().map(|d| d.0.as_str()).collect::<Vec<_>>().join(","));
    index.push('\n');
    for (sub, size, context) in &directories {
        let context = match *context {
            "places" => "Places",
            "devices" => "Devices",
            "mimetypes" => "MimeTypes",
            "actions" => "Actions",
            "emblems" => "Emblems",
            "status" => "Status",
            _ => "Applications",
        };
        index.push_str(&format!("\n[{sub}]\nSize={size}\nContext={context}\nType=Fixed\n"));
    }
    std::fs::write(dir.join("index.theme"), index)?;
    Ok(count)
}

/// PNG RGBA de 8 bits (deflate sin compresión: bloques «stored»).
pub fn write_png(path: &Path, canvas: &Canvas) -> std::io::Result<()> {
    let (w, h) = (canvas.width, canvas.height);
    let mut raw = Vec::with_capacity(h * (w * 4 + 1));
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let [b, g, r, a] = canvas.data[y * w + x];
            let un = |c: f32| if a > 0.0 { (c / a).clamp(0.0, 1.0) } else { 0.0 };
            for c in [un(r), un(g), un(b), a.clamp(0.0, 1.0)] {
                raw.push((c * 255.0 + 0.5) as u8);
            }
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(chunk) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        let len = chunk.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(chunk);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    std::fs::File::create(path)?.write_all(&out)
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todos_los_glifos_existen() {
        for (name, _, glyph, art) in ICONS {
            assert!(icon::paths(glyph).is_some(), "{name}: falta {glyph}");
            if let Art::Folder(Some(g)) | Art::Document(g) = art {
                let g: &str = g;
                assert!(icon::paths(g).is_some(), "{name}: falta {g}");
            }
        }
    }

    #[test]
    fn crc_y_adler_conocidos() {
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }
}
