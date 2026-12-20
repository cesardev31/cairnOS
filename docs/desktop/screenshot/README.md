# Captura de pantalla

- **Impr Pant** captura la pantalla principal, sin el cursor, y la deja también en el portapapeles (`image/png`).
- **Super + Mayús + S** es el recorte (`crates/cairn-shell/src/snip.rs`): el compositor congela la pantalla en `$XDG_RUNTIME_DIR/cairn-snip.png` y el escritorio la muestra oscurecida. Arrastrar marca una zona (con su tamaño en píxeles), un clic toma la ventana bajo el puntero, Intro la pantalla completa y Esc cancela. Lo elegido se guarda igual que Impr Pant y queda en el portapapeles.
- El portapapeles de imagen va por `$XDG_RUNTIME_DIR/cairn-clipboard.png`: el compositor se hace dueño de la selección con `image/png`, como hace con el texto del historial.
- Se guarda en `~/Imágenes/Capturas de pantalla/Captura de pantalla AAAA-MM-DD HH-MM-SS.png`. La carpeta de imágenes sale de `user-dirs.dirs`, con `~/Imágenes` si no hay. Si ya existe una del mismo segundo, el nombre lleva `(1)`, `(2)`…
- El compositor compone la escena en una textura propia tras el siguiente cuadro, igual que su captura de pruebas, y codifica el PNG **en otro hilo**: el escritorio no se traba. El archivo se escribe con permisos 0600 en un temporal y se renombra al terminar.
- Al guardarla, la isla muestra «Captura guardada en Imágenes».
- Con la sesión bloqueada no se captura.

Pendiente: capturar la segunda pantalla.
