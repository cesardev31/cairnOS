# Captura de pantalla

- **Impr Pant** (o **Super + Mayús + S**, para teclados sin esa tecla) captura la pantalla principal, sin el cursor.
- Se guarda en `~/Imágenes/Capturas de pantalla/Captura de pantalla AAAA-MM-DD HH-MM-SS.png`. La carpeta de imágenes sale de `user-dirs.dirs`, con `~/Imágenes` si no hay. Si ya existe una del mismo segundo, el nombre lleva `(1)`, `(2)`…
- El compositor compone la escena en una textura propia tras el siguiente cuadro, igual que su captura de pruebas, y codifica el PNG **en otro hilo**: el escritorio no se traba. El archivo se escribe con permisos 0600 en un temporal y se renombra al terminar.
- Al guardarla, la isla muestra «Captura guardada en Imágenes».
- Con la sesión bloqueada no se captura.

Pendiente: elegir una zona o una ventana, y capturar la segunda pantalla.
