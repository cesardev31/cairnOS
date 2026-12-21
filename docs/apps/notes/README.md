# Notas

`cairn-notes` (`crates/cairn-shell/src/notes.rs`) es la app de notas del sistema, con id `org.cairnos.Notes`. Funciona como Notas de macOS:

- **Tres columnas.**
  - Carpetas: «Todas las notas», las tuyas y «Eliminadas recientemente».
  - Lista agrupada por fecha: Fijadas, Hoy, Ayer, Últimos 7 días, Últimos 30 días, Anteriores. Cada nota lleva título, hora y un adelanto.
  - Editor, con la fecha arriba.
- **El título es la primera línea**, como en macOS. No hay que guardar: se guarda sola 0,7 s después de la última tecla y al cerrar.
- **Listas.**
  - Ctrl+L convierte el párrafo en casilla, y las casillas se marcan con un clic. Una tarea hecha queda tachada.
  - `- ` hace una viñeta.
  - Intro sigue la lista, e Intro en un elemento vacío la termina.
- **Fijar** una nota la pone arriba.
- **Papelera:** «Eliminadas recientemente» guarda las notas 30 días. Desde ahí se recuperan o se borran para siempre.
- **Buscar** (Ctrl+F) en títulos y texto, sin distinguir tildes ni mayúsculas. Con las flechas se recorre el resultado.
- **Carpetas:** Ctrl+Mayús+N o «Nueva carpeta». La papelera que aparece al pasar el ratón borra la carpeta; sus notas no se pierden, vuelven a «Todas las notas».

## Notas con clave

- **La contraseña.** Como en macOS, hay una sola contraseña de Notas para todas las notas con clave. Se crea la primera vez que se pulsa el candado, con una pista opcional.
- **El cifrado.**
  - Cada nota con clave se guarda como `<id>.lock`, cifrada con XChaCha20-Poly1305.
  - La llave sale de la contraseña con Argon2id y una sal aleatoria.
  - En `lock.tsv` solo hay la sal, una comprobación cifrada y la pista. Ni la contraseña ni la llave tocan el disco.
- **Qué se ve sin la contraseña:** el título, como en macOS. El texto no; la búsqueda tampoco entra en él.
- **Cuándo vuelven a cerrarse:** con «Bloquear notas» y al cerrar la app. Desbloqueadas, se editan con normalidad y se guardan cifradas.
- **Si olvidas la contraseña, no hay forma de recuperarlas.**

## Dónde se guardan

`~/.local/share/cairn/notes/`:

- `<id>.md`: notas en texto plano, legibles con cualquier editor.
- `<id>.lock`: notas cifradas.
- `index.tsv`: carpetas, fijadas, papelera y fechas.

Se escribe de golpe (archivo nuevo + rename), con permisos 0600.

## Teclado

- Ctrl+N: nota nueva.
- Ctrl+Mayús+N: carpeta.
- Ctrl+F: buscar.
- Ctrl+L: casilla.
- Ctrl+Z, y Ctrl+Mayús+Z o Ctrl+Y: deshacer y rehacer.
- Ctrl+A, Ctrl+C, Ctrl+X y Ctrl+V: seleccionar todo, copiar, cortar y pegar.
- Mayús+flechas, doble clic o arrastrar: seleccionar.
- Inicio y Fin: principio y final de la línea.
- RePág y AvPág: desplazarse.
- Escape: limpiar la búsqueda o la selección.

## Base común de las apps

Con Notas, la ventana de las apps propias (`app_window.rs`) aprendió tres cosas que también sirven a Monitor y Calculadora:

- **Pegar** con Ctrl+V o Mayús+Insert, mediante `wl_data_device`, de cualquier app.
- **Teclas muertas** (´ + e = é) con la tabla de composición del idioma.
- **Mayús** para seleccionar con las flechas.

El editor de varias líneas (`text_edit.rs`) y el almacén cifrado (`notes_store.rs`) son módulos aparte, con pruebas propias.

## Pruebas

- `cargo test -p cairn-shell --features wayland-layer-shell --lib text_edit notes_store notes`. Cubren:
  - escribir, deshacer, seleccionar, listas y casillas;
  - composición y flechas;
  - guardar y cargar, carpetas, papelera y fijar;
  - cifrado: el archivo no contiene el texto, no queda texto plano, una contraseña mala no abre, la pista y quitar la clave;
  - el flujo completo de la clave desde la app.
- `CAIRN_NOTES_PREVIEW=docs/apps/notes` guarda las vistas previas `notes.png` y `notes-locked.png`.
- Resultados en `notes.json`.
