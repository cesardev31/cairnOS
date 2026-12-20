# Archivos: vistas previas, iconos por tipo y comprimidos

## Vistas previas
`cairn-shell` publica en el bus de sesión `org.freedesktop.thumbnails.Thumbnailer1`
(la interfaz de tumbler, `crates/cairn-shell/src/thumbnails.rs`). Thunar pide ahí las
miniaturas de PNG, JPEG, GIF, WebP y BMP, que se guardan en
`~/.cache/thumbnails/<normal|large|x-large|xx-large>/<md5(uri)>.png` con
`Thumb::URI` y `Thumb::MTime`. Se respeta la orientación EXIF. El valor por omisión
de Thunar pasa a `THUNAR_THUMBNAIL_MODE_ONLY_LOCAL`.

Prueba en el equipo real (servicio de prueba + Thunar real):

    cargo test -p cairn-shell --features wayland-layer-shell --lib --no-run
    CAIRN_THUMBNAILS_SECS=40 cairn_shell-… --ignored thumbnails::live &
    thunar -q; thunar ~/Imágenes

Resultado: dos miniaturas creadas (`Imagen pegada.png`, un JPEG de 7 MB) y Thunar
mostrándolas: `thumbnails.png`. Pruebas unitarias: MD5 contra el ejemplo de la
especificación, URI con `%XX`, PNG de 800×400 → 128×64 con sus claves.

## Iconos por tipo
El tema Cairn dibuja cada familia sobre una placa de color (imagen verde, audio
naranja, vídeo rojo, comprimidos ámbar, PDF, hojas de cálculo, presentaciones,
código, ejecutables…): `mime-icons.png`. Los equipos instalados lo regeneran al
actualizar con `/usr/lib/cairn/cairn-icon-theme` (ver `cairn-desktop.install`).

## Comprimidos
`/usr/lib/cairn/cairn-archive` (bsdtar de libarchive): «Extraer aquí» y «Comprimir en
ZIP» en el menú contextual (`/etc/xdg/Thunar/uca.xml`), y doble clic en un
comprimido (`org.cairnos.Extract.desktop`) que lo extrae y abre la carpeta. Lee zip,
tar.*, 7z, rar, cpio, cab e iso. Si dentro hay una sola carpeta no se anida; los
nombres repetidos pasan a «nombre (2)». Probado en el equipo: compresión de una
carpeta y de varios elementos, extracción de zip y tar.gz, y error con un zip roto
(no deja carpeta y avisa en la isla).
