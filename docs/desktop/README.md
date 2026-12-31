# Escritorio Cairn: tema, prototipo vertical y selección de renderizador

Este documento reúne las decisiones de diseño e implementación del escritorio Cairn (`crates/cairn-theme` y `crates/cairn-shell`), la comparativa de renderizadores y el protocolo para medir el objetivo de **60 FPS (16.67 ms por cuadro) a 1080p** con percentiles `p50`/`p95`/`p99`.

## Componentes implementados

### `crates/cairn-theme`

Extrae los tokens del contrato visual en Rust puro sin dependencias externas:

- Paleta de marca (`BRAND` y `--night #0d0f26`), los seis acentos y el cálculo exacto `theme_vars()` (`alpha = 0.94 - transparencia/100 × 0.44`, transparencia inicial `45 → 0.742`).
- Radios (`26 px` ventana, `22 px` popover, `18 px` tarjeta, `17 → 28 px` isla dinámica), parámetros de vidrio (`blur 38 px / saturate 1.9`, popover `40 px`, isla `22 px / 1.4`), sombras y puntos de corte de contenedor (`480`, `768`, `1024`, `1500 px`).
- Tipografías (`Bricolage Grotesque` para títulos, `Onest` para cuerpo, `14 px`, interlineado `1.45`).
- Especificaciones de movimiento (`MotionSpec`) e integrador de resorte (`SpringIntegrator`) que salta al estado objetivo cuando `reduced_motion` está activo.
- **Detección de deriva (`tests/contract_drift.rs`)**: compara los tokens compilados con `docs/design/visual-contract.md`.

### `crates/cairn-shell`

Prototipo vertical de una ventana, el dock (`flotante`, `barra`, `lateral`), la isla dinámica (`idle`, `media`, `timer`, `flash`, vista expandida `448×214`), los espacios virtuales y los banners de notificación, respetando `reduced-motion`.

#### Decisión de arquitectura: cliente Wayland de capa (`wlr-layer-shell`)

Se opta por implementar `cairn-shell` como un **cliente Wayland de capa (`wlr-layer-shell`)** separado de `cairn-compositor`, en lugar de incrustar la interfaz del escritorio dentro del proceso del compositor:

1. **Aislamiento de fallos**: un reinicio o actualización del shell no derriba el servidor Wayland ni cierra las aplicaciones abiertas del usuario.
2. **Separación de responsabilidades**: `cairn-compositor` se centra en DRM/KMS, entrada y gestión `xdg-shell`; `cairn-shell` consume `cairn-theme` y declara superficies separadas para fondo, barra, dock y paneles.
3. **Pruebas rápidas y portables**: el modelo de estado, la geometría y las animaciones compilan y pasan pruebas unitarias en macOS y Linux sin dependencias de GPU; la conexión `wlr-layer-shell` vive detrás de `#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]`.

## Escritorio sobre el compositor

Primer tramo de integración: el escritorio se ve y responde dentro de CairnOS.

- **Compositor**: implementa `wlr-layer-shell`. Las capas `Top`/`Overlay` tapan las ventanas, y `Bottom`/`Background` quedan debajo, en el hit test y al dibujar. Las ventanas se colocan y maximizan dentro de la zona no exclusiva. Los clics sobre el dock o la isla no roban el foco de la ventana de debajo. Las capas reciben callbacks de cuadro.
- **Shell** (`cairn-shell --features wayland-layer-shell`): cliente con superficies independientes para fondo, dock, barra, lanzador, menús y vistas previas.
  - `cairn-wallpaper`: capa `Background`.
  - `cairn-dock`: capa `Top`, zona exclusiva de 92 px y región de entrada limitada al contenedor.
  - `cairn-topbar`: capa `Top`, franja de 236 px de alto (cabe la isla dinámica abierta) con zona exclusiva de 48 px. La región de entrada se limita a las tres islas: entre ellas y bajo la barra el puntero pasa a las ventanas. Geometría, dibujo y zonas de clic en `topbar.rs`, con pruebas unitarias.

  Dibuja en CPU (`paint.rs`) sobre buffers `wl_shm` dobles y solo redibuja mientras un resorte se mueve. La magnificación del dock sigue al puntero, y un clic abre o cierra la isla.
- **Fidelidad**: `desktop_render.rs` porta del prototipo el fondo «Lago alpino» (paleta, crestas con la misma semilla, sol y líneas del lago), el estilo `.app-icon` de las 9 aplicaciones de `SYSTEM_APPS` y la isla con hora y fecha en español. El reflejo del SVG no se dibuja: su máscara se aplica en el espacio ya espejado y en el prototipo no es visible.
- **Iconos**: los glifos de `.app-icon` son los de lucide, como en el prototipo. `scripts/build_icons.py` descarga `lucide-react` 0.460.0 (la versión del lockfile del prototipo) y verifica su integridad SHA-512 de npm y su SHA-256. Después genera `crates/cairn-shell/src/lucide.rs` con los iconos listados en `icons.json`, con cada elemento SVG reescrito como trazado. `icon.rs` aplana los trazados (líneas, Bézier y arcos) y los dibuja con trazo 2 sobre 24, extremos y uniones redondeados, a un 52 % del mosaico y con la sombra `0 1px 1px rgba(0,0,0,.25)`. El manifiesto está en `icons.json` y la licencia ISC en `licenses/lucide-react/`.
- **Texto**: `text.rs` usa Fontconfig y FreeType de CairnOS con Onest y Bricolage Grotesque, y fija el eje `wght` de las fuentes variables. Lee los campos públicos de `FT_FaceRec`/`FT_GlyphSlotRec` (ABI LP64) y valida un glifo al iniciar.
- **Vidrio**: el compositor anuncia `ext-background-effect-v1` (capacidad `blur`). El shell declara regiones independientes para las tres islas superiores y el dock, con esquinas aproximadas por bandas de filas. Cada cápsula lleva sombra en capas, brillo interior y borde luminoso. Debajo de `Top`/`Overlay`, el compositor dibuja un recorte de la escena inferior (ventanas y capas `Bottom`/`Background`). Esa escena se compone a 1/2 de resolución, pasa por dual Kawase (bajada a 1/16 y subida a 1/4) y lleva saturación 1.9, el equivalente a `backdrop-filter: blur(38px) saturate(1.9)`. El desenfoque solo se recalcula cuando cambia algo debajo (commit o geometría); si nada cambia, el vidrio no genera daño. Con un renderer por software (llvmpipe/softpipe) el vidrio se desactiva: en softpipe costaba unos 250 ms por cuadro. Las superficies conservan entonces su relleno translúcido.
- **Marco de ventana**: el compositor anuncia `xdg-decoration` y pone la cabecera (`ServerSide`), salvo a las apps que piden dibujar la suya (`client_side`).
  - Cabecera propia: Obsidian o Brave traen sus botones, y con la nuestra encima había dos juegos. Conservan la suya y de Cairn llevan solo el borde, las esquinas y la sombra. Se arrastran, maximizan y redimensionan igual. Las que pidan la nuestra, o no digan nada, la tienen.
  - Aspecto: `cairn_shell::decoration` dibuja en CPU el `.glass.window` del prototipo. Cabecera de 44 px con línea fina inferior, semáforo cerrar/minimizar/maximizar (13 px, con los glifos lucide x, − y + al pasar el puntero) y título de 13 px seminegrita centrado y recortado con «…». Vidrio con borde y brillo, radio 26 px (12 px maximizada) y las dos sombras de ventana. Sin foco, el semáforo y el título se apagan.
  - Rendimiento: el marco se sube como `MemoryRenderBuffer` y solo se redibuja cuando cambian el título, el foco, el realce o el tamaño.
  - Interacción: arrastrar la cabecera mueve la ventana (también ante `xdg_toplevel.move`). El doble clic o el botón verde maximizan al área útil bajo la cabecera y restauran la geometría previa; el botón rojo envía `close`.
  - La posición de la ventana en el `Space` es la de su contenido; la cabecera queda encima y cuenta para colocar ventanas en cascada.
- **Sesión**: `cairn-session` lanza el shell cuando existe el socket del compositor. Si el shell falla, la sesión sigue; `CAIRN_SHELL=0` lo desactiva.

Evidencias:

- `shell-render-1080p.png`: composición en CPU a 1920x1080 (`cairn-shell --render-ppm`).
- `docs/graphics/desktop-drm.png`: captura de la GPU dentro de la imagen, con virgl en el banco de pruebas, tomada por el compositor (`--screenshot RUTA@N`). Muestra el fondo, el dock, la isla y una ventana real colocada bajo la zona exclusiva. `make test-graphics-image` la exige (`shell_mapped`, `shell_glass`, `desktop_*`). La prueba también arrastra la cabecera 100 px por QMP y pulsa el botón verde. El compositor registra la geometría resultante (`window_moved`: contenido en 172,256; `window_maximized`: 0,92 y 1280 de ancho a 1280x800). Los tiempos de composición de cada ejecución quedan en `docs/graphics/drm-testbed-accelerated.log`; esta prueba funcional a 1280×800 no cierra el objetivo de rendimiento a 1080p.

`--screenshot` vuelve a componer la escena en una textura propia después de presentar, sin tocar el framebuffer en pantalla. Por eso también sirve en DRM físico, donde QEMU no puede capturar.

Pendiente en esta fase:

- Medir el coste del vidrio en la Iris Xe física.
- Marco de ventana: esquinas inferiores redondeadas sobre el contenido del cliente (hace falta recortarlo con un shader), vidrio desenfocado en la cabecera, minimizar (falta dónde recuperar la ventana), redimensionar por los bordes y menú de acoplamiento.
- Repetir en la Iris Xe física las interacciones de la barra y los espacios.
- Widgets y notificaciones en pantalla conectados a sus servicios reales.
- Comparación sistemática con las capturas de referencia y medición a 1080p (escenas del protocolo siguiente) en el banco de pruebas y en la Iris Xe física.

## Barra superior y escritorios

### Barra (`topbar.rs`)

Tres islas de vidrio en la misma fila que la isla dinámica (34 px de alto, 7 px desde arriba):

- **Izquierda**: marca Cairn, selector de escritorios y app activa con su título atenuado (datos de `wlr-foreign-toplevel-management-v1`). El selector va fijo tras la marca para que no se mueva al cambiar el título. Muestra un punto por escritorio; la píldora del activo se desliza con un muelle poco amortiguado, se estira según su velocidad y rebota al llegar. La isla ajusta su ancho al contenido con muelle, sin invadir la isla dinámica. El título anterior sube y se desvanece mientras el nuevo entra desde abajo.
- **Centro**: la isla dinámica de siempre (`DynamicIslandState`, `draw_island`).
- **Derecha**: búsqueda (abre el lanzador), red, sonido y avisos. Red, sonido y avisos aún no tienen servicio: se muestran solo como iconos, sin cifras inventadas ni acciones falsas. Un resalte común se desliza con muelle bajo el icono señalado; ese icono crece y se ilumina, y la pulsación lo comprime.
- **Vidrio**: degradado oscuro translúcido, brillo especular superior, borde de 1 px y dos sombras (ambiente y contacto). Las tres islas declaran su forma exacta en `ext-background-effect-v1` para el desenfoque del compositor.
- **Entrada**: las islas laterales caen escalonadas al iniciar la sesión.

### Panel de escritorios (`spaces_panel.rs`)

Popover de vidrio que nace del selector con escala y opacidad. Su tamaño se ajusta al número de escritorios y de ventanas. Contenido:

- Miniatura de cada escritorio: fondo «Lago alpino» reducido y sus ventanas en su posición real. Cada ventana usa su captura (`ext-image-copy-capture-v1`) o, si no la hay, una tarjeta con el color de la app.
- El activo lleva anillo y halo del acento. Al señalar una tarjeta se eleva y muestra el botón de quitar (no aparece si solo queda un escritorio).
- Contador de ventanas, botón «Nuevo» y el atajo `Ctrl+Alt+← →`.
- Lista de ventanas del escritorio activo con icono real, nombre y título, y con las acciones mover al siguiente escritorio, maximizar, minimizar y cerrar (cerrar se resalta en rojo).
- Tarjetas y filas entran escalonadas. El resalte de cada elemento se anima con muelle.
- Se cierra con Escape, con un clic fuera o al elegir un escritorio. Mientras se cierra no captura clics.
- Con movimiento reducido todo salta a su estado final sin animar.

### Escritorios en el compositor

El compositor crea cada ventana en el escritorio activo y conserva su pertenencia aunque no esté mapeada. Solo los toplevels del escritorio activo se mapean en el `Space`: son los únicos que se dibujan, reciben entrada y foco, y obtienen callbacks de cuadro. El dock mantiene el inventario global; al activar una ventana oculta, primero cambia a su escritorio.

- **Protocolo**: el compositor anuncia `ext-workspace-v1`, y el shell lo usa para crear, activar y eliminar escritorios y para conocer su nombre y estado. El shell confirma cada petición con `commit()`; el compositor las aplica al momento.
- **Canal privado**: `ext-workspace-v1` no asocia los `xdg_toplevel` a un escritorio. Para eso el compositor abre `$XDG_RUNTIME_DIR/cairn-workspaces.sock` (permisos 0600) con dos órdenes de una línea: `list` (escritorio, clave, app, título y geometría de cada ventana) y `move<TAB>escritorio<TAB>clave`.
  - Cada conexión es una fuente no bloqueante del bucle de eventos.
  - La petición se limita a 4 KiB.
  - La conexión se cierra en fin de archivo, error, UTF-8 inválido o exceso de tamaño.
  - Un cliente que conecta y no escribe no bloquea el escritorio.
- **Atajos**: `Ctrl+Alt+←/→` cambia de escritorio. `Ctrl+Alt+Shift+←/→` mueve la ventana enfocada al escritorio contiguo y, si no hay otro, lo crea.
- **Animación**: al cambiar, las ventanas salen y entran con un deslizamiento horizontal y el fondo hace un parallax breve. Con movimiento reducido es un fundido de 110 ms.

### Validación

Validación del 15 de diciembre de 2026 (banco de pruebas, KVM + virgl, 1280x800):

- `make graphics-compositor`, imagen regenerada desde cero (`make graphics-system`) y `make test-graphics-image`. La pasada acelerada superó 70 de 70 comprobaciones en 81,9 s; la de scanout 2D, 6 de 6.
- Comprobaciones nuevas:
  - `topbar_three_islands`: vidrio en las tres islas y cielo entre ellas.
  - `spaces_panel_opened`: el panel se abre desde el selector.
  - `workspace_created`: el botón «Nuevo» crea `workspace-2`.
  - `workspace_terminal_moved`: `Ctrl+Alt+Shift+→` mueve la Terminal.
  - `workspace_keyboard_switch`: tres cambios con `Ctrl+Alt+←/→`.
  - `workspace_terminal_hidden_and_restored`: la Terminal se oculta al cambiar y vuelve.
  - `spaces_panel_capture`: captura del panel abierto.
- Siguen pasando las comprobaciones anteriores de la isla (temporizador), del lanzador y del dock.
- Resumen en `workspaces-test.json`; capturas de la VM en `topbar.png` y `spaces.png`. En `spaces.png` la miniatura del escritorio 1 muestra las capturas vivas de Brave y Archivos.
- `cargo test`: 19 pruebas del compositor (incluido el canal de control con un cliente mudo, fin de archivo, basura y peticiones largas) y 79 del shell (geometría, zonas de clic, muelles y dibujo de la barra y el panel).

Error encontrado y corregido durante la validación: con alguna ventana abierta, `list` llamaba a `window.geometry()` dentro de `with_states` de la misma superficie. Como `geometry()` vuelve a bloquear ese estado, el compositor se quedaba colgado al abrir el panel. Ahora la geometría se lee fuera, y el shell abandona la espera a los 300 ms si el compositor no contesta.

Sin validar todavía: la barra y los escritorios en la Iris Xe física.

## Pantalla de inicio de sesión

En la consola gráfica de un sistema instalado, `cairn-login` muestra `cairn-greeter` en lugar de la petición de texto:

- **Idioma.** El de la primera cuenta con `language=` en su `desktop.conf`; `cairn-login` lo lee sin seguir enlaces y se lo pasa a la pantalla.
- **Aislamiento.** La pantalla corre con la cuenta `cairn-greeter` (uid 960, sin contraseña ni shell, grupos `seat` y `render`) mediante `cairn-session --greeter` (Rust, sin script), que arranca el compositor en la pantalla con la distribución de teclado de `/etc/cairn/keyboard` (la elegida al instalar). La cuenta no puede leer `/etc/shadow`: envía usuario y contraseña (en hexadecimal) por un socket heredado a `cairn-login`, que verifica como root y solo responde `ok` o `fail`. Tras un fallo, `cairn-login` espera 2 s antes de responder. La contraseña se sobrescribe en memoria después de enviarla.
- **Ciclo.** Con una contraseña correcta, la pantalla se funde hacia el escritorio y `cairn-login` abre la sesión de la cuenta en la misma consola, donde `zprofile` lanza `cairn-session`. Al cerrar la sesión vuelve la pantalla de inicio. El botón de apagado pide a `cairn-login` que termine y el init apaga el equipo. Si la pantalla no puede arrancar (sin compositor, sin GPU), `cairn-login` vuelve a la petición de texto: nunca se queda sin forma de entrar.
- **Diseño.** Fondo Lago alpino desenfocado y oscurecido, con una luz tenue fija detrás de la cuenta. Reloj grande en Bricolage Grotesque, avatar con degradado según la cuenta y aro de vidrio, y una cápsula de vidrio para la contraseña. Animaciones:
  - entrada escalonada (reloj, cuenta, campo);
  - cada punto de la contraseña aparece con un pequeño rebote;
  - mientras se verifica, un anillo gira alrededor del avatar y los puntos ondulan;
  - si la contraseña es incorrecta, la cápsula tiembla con un resorte amortiguado y su borde se vuelve rojo;
  - al entrar, la escena se funde con «Hola, <nombre>».
  Varias cuentas aparecen como avatares pequeños, que se eligen con clic, ←/→ o Tab. Avisa de Bloq Mayús y muestra el equipo y la distribución de teclado. Solo daña al compositor las franjas que cambiaron y, sin animación pendiente, dibuja dos cuadros por segundo; así el render por software no satura el procesador al escribir ni al borrar la contraseña (ver `docs/desktop/greeter/`).
- **Capturas de referencia.** `cairn-greeter --render-ppm RUTA [--state reposo|escribiendo|error|verificando|entrando] [--at SEGUNDOS]`.

`make test-installation` arranca cada disco instalado por UEFI y espera `CAIRN_GREETER_READY` en la consola serie. Después escribe por QMP una contraseña errónea (`CAIRN_GREETER_LOGIN_FAILED`) y luego la buena (`CAIRN_GREETER_LOGIN user=cairnuser`), y comprueba desde la consola serie que el escritorio de la cuenta queda mapeado. Capturas: `docs/install/<modo>-greeter.png`, `-greeter-error.png` y `-desktop-after-greeter.png`.

## Cerrar una Terminal

- La × de la ventana y «Cerrar» en el dock cierran la ventana con todas sus pestañas. La × de una pestaña cierra solo esa.
- Antes se pregunta (`cairn-dialog`) si hay más de una pestaña o si queda un programa en marcha, y se dice cuál. Una Terminal sola con el shell esperando se cierra sin preguntar.
- «En marcha» es el programa que ocupa la terminal; lo que se dejó en segundo plano con `&` no cuenta.
- Intro acepta y Escape cancela. Si el diálogo no puede abrirse, la ventana se cierra igualmente.

Prueba con `foot` reales: `scripts/test_terminal_close.py` (`tabs/nested-close.json`).

## Reabrir las ventanas al entrar

Es opcional. Se elige con una casilla en la pregunta de cerrar sesión, reiniciar o apagar (clic o espacio) y es la misma opción de Ajustes → Seguridad (`restore_session`).

- **Qué se guarda.** Por ventana: app, escritorio, sitio, tamaño, maximizada y minimizada. Del Terminal, además, su grupo de pestañas, el orden y la carpeta de cada una. Nunca títulos, órdenes ni documentos. Hasta 32 ventanas en `~/.local/state/cairn/session.windows`; se escribe cuando el estado lleva 3 s quieto y al salir.
- **Orden.** Primero la ventana de delante, luego las de detrás; al final lo minimizado y los otros escritorios. Se vuelve al escritorio en el que se estaba. Cada ventana se coloca detrás de las que tenía delante y de lo que se abra mientras tanto, sin quitar el teclado.
- **CPU** (`session_restore::Queue`). Se mide cada 0,3 s:

| CPU en uso | Qué hace |
| --- | --- |
| Menos del 50 % | Abre hasta dos apps a la vez |
| 50–74 % | Abre una cada vez |
| 75 % o más | Espera a que baje; pasados 5 s, abre una |

Una app que no enseña ventana en 8 s deja paso a la siguiente. A los 3 minutos se dejan de esperar las que falten.

**Terminal.** Cada pestaña se abre en la carpeta en la que estaba su shell y se une a su grupo sin quitar el teclado; se ve la misma que se veía. Si la carpeta ya no existe, se abre en la personal. Ctrl+T usa la misma búsqueda (`shell_directory`) para abrir la pestaña nueva en la carpeta actual.

**Límite:** vuelve la app en su sitio, no lo que tenía dentro. Los documentos dependen de cada app. En el Terminal no vuelven los programas en marcha ni el texto que había en pantalla.

**Pruebas.** Las unitarias cubren la cola y el archivo. `scripts/test_session_restore.py` abre `foot` reales en un compositor anidado y comprueba que tres pestañas y una ventana suelta vuelven idénticas, también en otro escritorio, maximizadas y minimizadas (`session-restore/nested.json`). La cola con apps reales se comprueba en el equipo.

```sh
CAIRN_TEST_COMPOSITOR=<cairn-compositor con backend-winit> CAIRN_TEST_FOOT=sysroot/usr/bin/foot \
  python3 scripts/test_session_restore.py
```

## Pantalla completa

Con la ventana activa a pantalla completa (un juego, un vídeo, F11) la barra, las islas y
el dock se funden y los bordes de la pantalla son de la ventana: acercar el puntero no los
saca, al contrario que con una maximizada. Vuelven con la caja de apps (Súper + Espacio),
las vistas o al salir; un aviso sigue enseñando la isla central. Mientras no están, el
compositor tampoco calcula su vidrio, que con un juego se rehacía en cada cuadro.

El escritorio lo sabe por `wlr-foreign-toplevel-management-v1`, que desde la versión 2
incluye el estado de pantalla completa. Antes el compositor ofrecía la 1 y solo contaba
las maximizadas. Prueba: [fullscreen/run.sh](fullscreen/run.sh), con
[resultado](fullscreen/result.json).

### Jugar

- **Ratón** (`crates/cairn-compositor/src/wayland/pointer.rs`): el compositor ofrece
  `pointer-constraints` y `relative-pointer`. Un juego puede retener el puntero y leer solo
  cuánto se movió, o confinarlo a su ventana. Lo retiene mientras tiene el teclado: con
  Alt + Tab o la caja de apps se suelta, y al volver se retiene otra vez.
- **Cursor**: el compositor avisa al programa de que su cursor ya se vio. Antes solo avisaba
  a ventanas y capas; Xwayland espera ese aviso para poner el siguiente, así que un juego que
  escondía el suyo no lo recuperaba.
- **Quién queda delante** (`focus.rs`): con algo a pantalla completa, las ventanas de otros
  programas (un aviso de Steam, un chat) esperan detrás sin quitarle el teclado, que era lo
  que sacaba la barra y el dock. Pasan delante las del propio juego, otro juego, lo que pida
  pantalla completa, las preguntas del sistema y lo que se abra desde el escritorio (30 s
  desde que se usó la caja de apps o un aviso). La Terminal a pantalla completa no cuenta.
- Al cerrarse la ventana que tenía el teclado, lo recibe la que queda delante. Antes no lo
  tenía nadie hasta el siguiente clic.

- Un juego que la persona dejó (Alt + Tab, minimizar, otro escritorio) no vuelve solo. Algunos, como
  Metro, piden ponerse delante en cuanto pierden el teclado, y no había forma de salir. Vuelve al
  elegirlo. A las demás apps no les afecta: siguen viniendo al tocar su aviso o un enlace.
- Jugando no se bloquea la sesión ni se apaga la pantalla: usar el mando cuenta como usar el equipo
  (`gamepads.rs`, que solo mira si se tocó), y con un juego delante se esperan 30 minutos sin tocar
  nada antes de contar la inactividad.

Pruebas: [fullscreen/volver.sh](fullscreen/volver.sh) y [fullscreen/bloqueo.sh](fullscreen/bloqueo.sh), con
[resultado](fullscreen/volver.json).

Prueba: [fullscreen/juego.sh](fullscreen/juego.sh), con [resultado](fullscreen/juego.json). El
juego es `cairn-wayland-check --game`, que maneja su cursor como Xwayland.

### Modo juego

Se activa solo mientras se usa un juego que ocupa la pantalla (completa, maximizada o al menos
el 60 %) y se apaga un segundo después de dejarlo (`crates/cairn-compositor/src/wayland/gaming.rs`).
Es un juego lo que diga la biblioteca de Juegos (`~/.cache/cairn/games/windows`, que escribe
`cairn-games`); si no conoce la ventana, lo son `steam_app_*` y `*.exe`.

- **Medidor** (`crates/cairn-shell/src/game_meter.rs`): **Super + F** alterna solo FPS, completo y
  nada; también en Ajustes → Modo juego. El completo añade el 1 % más lento, los milisegundos por
  imagen, el uso de CPU y GPU, la frecuencia de la GPU y la temperatura. Lo que no tiene sensor
  no sale.
- **Qué mide**: las imágenes nuevas que entrega el juego, no las que muestra la pantalla. Una
  pausa de más de 2 s (cargar) o cambiar de ventana no cuenta. «1 %» es la media del 1 % de
  imágenes más lentas de los últimos 10 s: baja cuando hay tirones aunque la media sea buena.
- **Avisos**: esperan en la isla, y al salir dice cuántos llegaron. Se puede quitar.
- **Partidas**: al cerrar el juego queda una línea en
  `~/.local/state/cairn/games/sessions.jsonl` con la media, los tirones, el uso, la temperatura, el
  núcleo, si había NTSYNC y el perfil de energía. Se guardan 200 y Ajustes enseña las ocho
  últimas. No salen del equipo.

Prueba: [fullscreen/medidor.sh](fullscreen/medidor.sh), con [resultado](fullscreen/medidor.json):
un juego que entrega 25 imágenes por segundo tiene que dar 25.

## Varias pantallas

La barra, el dock y las islas viven en la principal. Lo que se abre un momento sale en la pantalla del puntero: la vista de ventanas (con las ventanas de esa pantalla), la caja de apps y el buscador, Alt + Tab, el portapapeles y los demás paneles, los menús y el recorte. Impr Pant guarda la pantalla del puntero. Las ventanas nuevas también se abren ahí.

Una capa no puede cambiar de pantalla. Para enseñar un panel en otra, el escritorio crea ahí una capa igual y deja vacía la de siempre, que vuelve cuando el panel hace falta en la principal; así conserva su orden respecto al dock y las islas (`wayland/monitors.rs`). El compositor lleva las capas de cada pantalla por separado, con su vidrio. Si la pantalla se desenchufa con algo abierto, el panel pasa a la principal.

El compositor dice al escritorio en qué pantalla se ve cada ventana (`output_enter` de `wlr-foreign-toplevel`): una maximizada en otra pantalla no esconde la barra y el dock de la principal.

Al compartir pantalla en una videollamada, cada una que amplía el escritorio sale por separado.

La prueba, con dos pantallas en una máquina de prueba, es `displays/segunda.sh`; su resultado, `displays/segunda.json`. `displays/testbed.json` es la de enchufar, mover ventanas y duplicar.

## Dock e isla dinámica

### Dock

Geometría y movimiento de `DockItem` en `App.jsx` (`crates/cairn-shell/src/dock.rs`):

- Mosaicos de `max(30, min(48, (ancho − 120) / (n × 1,15)))` px: 48 px con nueve apps desde 1366 px de ancho. Separación y relleno de 8 px, radio 22 px y 12 px sobre el borde.
- Magnificación lineal hasta `base × 1,65` (79 px) a menos de 120 px del puntero, con el resorte `masa 0,1 / rigidez 170 / amortiguación 14`. Solo en el dock flotante y nunca con movimiento reducido.
- Etiqueta `.tip` con el nombre de la app 12 px por encima del icono bajo el puntero.
- Rebote al lanzar una app (`y: 0, −18, 0, −9, 0` en 0,75 s) y escala 0,92 mientras se pulsa.
- Indicadores: punto de 4 px para una app con ventanas visibles y anillo hueco si todas están minimizadas.
- El icono bajo el puntero se calcula sobre el dock en reposo. La magnificación ensancha el dock, y si se midiera sobre el dock ya ensanchado, el icono se alejaría del puntero y la pulsación caería en el vecino. La prueba `icono_bajo_el_puntero_estable_con_magnificacion` lo comprueba en cada ranura.

### Apps fijadas, apps abiertas y lanzador

El dock tiene tres secciones, como en macOS:

1. Las apps fijadas, en el orden que elija el usuario.
2. Tras un separador, las apps abiertas que no están fijadas. Aparecen al abrir su primera ventana y desaparecen al cerrar la última.
3. El botón **Aplicaciones**, que abre el lanzador.

Se gestionan con el ratón:

- **Reordenar:** se mantiene pulsado un icono y se arrastra (a partir de 6 px). Los demás dejan un hueco donde caerá. Soltar una app abierta sin fijar entre las fijadas la fija.
- **Quitar:** se arrastra el icono más de 48 px por encima del dock y aparece «Quitar del Dock»; al soltarlo se desvanece, los demás cierran el hueco y la isla avisa con «… quitado del Dock». Una app abierta no desaparece: pasa a la sección de abiertas.
- **Añadir:** se arrastra una app desde la caja de apps. El dock le abre sitio donde esté el puntero y el icono cae en él. Si se suelta en otro lado, vuelve a su casilla.
- **Menú contextual del icono:** «Mantener en el Dock» o «Quitar del Dock», además de elegir una ventana o abrir una nueva.

El icono que se arrastra (`ghost.rs`) va en su propia superficie, pequeña, por encima de todo y sin recibir el puntero: recorre la pantalla entera en vez de cortarse en el borde del dock.

Las fijadas se guardan en `~/.config/cairn/dock.conf` (`pinned=id,id,…`) y se leen al arrancar y al cambiar el tamaño de la salida.

El id de dock de una ventana sale de su `app_id` Wayland. Si es una app del sistema (`org.cairnos.*`), se usa su nombre corto (`terminal`, `archivos`…). Si no, se busca la entrada de escritorio con ese id o con ese `StartupWMClass`. Si nada coincide, se usa el propio `app_id`.

La **caja de apps** (`launcher.rs`) es una capa con vidrio y teclado exclusivo. Tiene tres vistas, a elegir en Ajustes: pantalla completa, compacta (un panel junto al dock) y solo buscador. Super + Espacio abre o cierra el buscador con cualquiera de ellas: el compositor toca `$XDG_RUNTIME_DIR/cairn-launcher` y el escritorio, que vigila esa carpeta, responde. Entra y sale con un muelle sin rebote. El contenido se dibuja una vez y se reescala, y el fundido lo hace el compositor con `wp_alpha_modifier_v1`, así el vidrio aparece a la vez; sin ese protocolo, lo hace el propio dibujo.

Con dos dedos en el panel táctil la página va pegada a ellos: hacia la izquierda, la siguiente. Al soltar pasa si se movió más de un 15 %, y como mucho una por gesto. Deslizar arriba y abajo y la rueda también pasan página, incluso con el puntero todavía en el dock.

La primera vez que se abre no espera por nada: a los 4 segundos de entrar el escritorio la dibuja una vez sin enseñarla y un hilo abre los iconos de las apps, que se guardan en los tamaños en que se usan. La vista de ventanas reparte las capturas entre cuadros (4 ms por cuadro) y calcula las sombras al llegar a su sitio, no al empezar.

- **Catálogo** (`apps.rs`): las entradas de `~/.local/share/applications` y de `$XDG_DATA_DIRS/applications`, con el nombre localizado (`Name[es_CO]`, `Name[es]`, `Name`). Se ocultan las que llevan `NoDisplay` o `Hidden`, las de foot (ya representadas por `org.cairnos.Terminal`) y el instalador fuera del medio live.
- **Búsqueda al escribir:** no distingue tildes ni mayúsculas, busca en el nombre, el nombre genérico y las palabras clave, y pone primero las que empiezan por el texto.
- **Categorías** (`app_categories.rs`): una fila arriba con las que tengan algo, las mismas de la Tienda. Salen de `Categories` de cada entrada; con clic derecho, «Mover a…» manda lo que diga la persona (`~/.config/cairn/app-categories.conf`). «Todas» lleva las apps por orden alfabético y, en una franja aparte, los últimos juegos con «Ver todos», que abre la app Juegos. «Juegos» los enseña con su portada y las tiendas al final. Llevar algo a Juegos lo mete en la biblioteca y sacarlo lo quita. La caja mide lo mismo en todas. Al escribir se busca en todo, esté la que esté.
- **Portadas** (`games/shelf.rs`): las lee un hilo aparte y se sueltan al cerrar la caja.
- **Navegación:** cuadrícula según el tamaño de los iconos, de hasta 7×5, con páginas y puntos de página. Se navega con flechas, RePág y AvPág o la rueda; Tab y Mayús + Tab cambian de categoría; Intro abre la selección. Escape borra la búsqueda y, con la búsqueda vacía, cierra el lanzador.
- **Ratón:** un clic fuera de los iconos lo cierra. El clic derecho sobre una app ofrece «Abrir», «Añadir al Dock» o «Quitar del Dock» y «Mover a…».

![Todas, Juegos y Mover a…, en la máquina de prueba](launcher/categorias.png)

Prueba en una sesión real: `python3 scripts/testbed_launcher.py` (`launcher/results.json` y capturas). Abre las vistas, saca una app del dock, la devuelve desde la caja, usa el buscador y cambia los ajustes. El coste de CPU por cuadro lo mide `cargo run --release -p cairn-shell --all-features --example frame_cost`.

Las categorías se prueban con `STEPS=$PWD/docs/desktop/launcher/categorias.sh docs/games/run.sh` (`launcher/categorias.json`).

### Iconos de las apps de terceros

Las apps propias de Cairn (Archivos, Terminal, Fotos, Código, Notas, Calculadora, Monitor, Ajustes, el instalador y el botón Aplicaciones) llevan el mosaico Cairn con su glifo lucide. Las demás, como Brave, muestran su propio icono en el dock, en el lanzador y en las vistas previas (`app_icons.rs`):

- Se usa la clave `Icon=` de la entrada de escritorio. Si la app no tiene entrada, se prueba su `app_id`.
- El nombre se busca en `icons/hicolor/<N>x<N>/apps/` de cada directorio de datos XDG, del tamaño mayor al menor, y después en `pixmaps/`. También se admite una ruta absoluta.
- El PNG se decodifica una vez con el crate `png` (licencias en las evidencias de Cargo) y se reescala para cada tamaño: media por área al reducir y bilineal al ampliar, como exige la magnificación del dock.
- Un icono que solo existe en SVG cae al mosaico con la inicial.

`dock-running.png` y `launcher/completa.png` muestran el león de Brave en el Navegador.

### Vistas previas de ventanas

Con el puntero 0,45 s sobre el icono de una app con ventanas, aparece encima del dock un panel con una miniatura y el título de cada ventana. Las minimizadas se ven atenuadas. Pasar a otro icono con ventanas cambia el panel sin esperar. El panel se cierra 0,3 s después de salir del icono y del panel. Un clic en una miniatura activa esa ventana, y la restaura si estaba minimizada.

Las imágenes las entrega el compositor con protocolos estándar, sin canales propios:

- `ext-foreign-toplevel-list-v1` publica cada ventana con un identificador.
- `ext-foreign-toplevel-image-capture-source-v1` convierte ese identificador en una fuente.
- `ext-image-copy-capture-v1` copia el contenido a un búfer `wl_shm` (ARGB8888 o XRGB8888) del cliente.

El compositor compone solo la ventana, sin marco, en una textura propia después de presentar el cuadro. También captura las ventanas minimizadas, con su último contenido. Si la ventana cambió de tamaño entre la sesión y la captura, responde `buffer_constraints`. Las sesiones de cursor se detienen al crearse: el dock no las usa.

El shell reduce la imagen en CPU con un filtro de caja a 220×138 como máximo, conservando la proporción. Para activar la ventana empareja la lista estándar con la de `wlr-foreign-toplevel-management`: las dos anuncian las ventanas en el mismo orden, así que corresponde la n-ésima con el mismo `app_id` y título de cada lista.

### Animaciones de ventana

El compositor anima con el contenido real de la ventana, escalado y desplazado en GPU (`RescaleRenderElement` y `RelocateRenderElement` de Smithay). No hace falta pedir cuadros: el backend compone a ritmo de refresco y el seguimiento de daños presenta mientras la geometría cambia.

- **Minimizar** (300 ms, cúbica de entrada y salida): la ventana sale del espacio al instante (pierde el foco y la entrada), pero se sigue dibujando mientras encoge hasta su icono del dock y se desvanece. El dock publica el rectángulo de cada icono con `set_rectangle` de `wlr-foreign-toplevel-management`. Sin él, el destino es el centro inferior de la salida.
- **Restaurar** (280 ms, cúbica de salida): el recorrido inverso, desde el icono.
- **Maximizar y volver al tamaño normal** (220 ms, cúbica de salida): el marco pasa del rectángulo anterior al nuevo, aunque el cliente todavía no haya respondido con un búfer del tamaño final.
- Con «movimiento reducido» en las preferencias no hay animaciones.

### Comprobación en el banco de pruebas

`make test-graphics-image` recorre todo lo anterior en la pasada acelerada, a 1280×800, con pulsaciones QMP. Las coordenadas de los iconos salen de las pruebas `centros_a_1280x800` y `miniatura_en_la_salida_de_pruebas`. Una app abierta sin fijar desplaza 32,5 px las fijadas; el banco pulsa 16 px hacia ese lado para acertar el mismo icono haya o no ventanas extra.

| Comprobación | Qué exige |
| --- | --- |
| `launcher_opened`, `launcher_search`, `launcher_closed` | Abrir el lanzador desde su botón, escribir «ar» (3 resultados) y cerrarlo con dos Escape. |
| `dock_previews_open`, `window_capture`, `dock_preview_captured`, `dock_preview_activates` | Pasar sobre la Terminal: panel, captura de su ventana en el compositor, miniatura y activación al pulsarla. |
| `dock_drag_reorders`, `dock_drag_removes`, `dock_order_persisted` | Arrastrar Navegador delante de Archivos y Fotos fuera del dock. `dock.conf` queda con `pinned=navegador,archivos,codigo,terminal,…`. |
| `window_animates_minimize`, `window_animates_restore`, `window_animates_maximize` | Las tres animaciones al minimizar, restaurar y maximizar. |

Las dos pasadas usan la misma imagen, así que el banco borra `dock.conf` al terminar cada una.

### Isla dinámica

`island.rs` y `desktop_render.rs` siguen `islands/DynamicIsland.jsx`:

- **Reposo:** hora a la derecha, punto central y fecha a la izquierda. Si la fecha no cabe en su mitad, el grupo se centra.
- **Apertura:** se abre tras 120 ms con el puntero encima o al pulsarla, con resortes 380/34 hasta 448×214 y radio 28. Se cierra 240 ms después de salir, con un clic en el fondo o en el dock. El contenido compacto y el abierto se funden y se recortan a la forma de la isla mientras se anima.
  - Diferencia con el prototipo: el shell no recibe los clics dentro de otras ventanas, así que salir de la isla también la cierra aunque se abriera con un clic.
- **Pestañas:**
  - **Temporizador:** funciona de verdad. Duraciones de 1, 5, 10 y 25 min, pausar, reanudar y reiniciar. Mientras cuenta, la isla compacta muestra el anillo de progreso, la hora y el tiempo restante; al terminar muestra «¡Listo!», cambia a esta pestaña y avisa con «Temporizador terminado».
  - **Bandeja:** hasta seis archivos recientes, tomados del registro estándar `~/.local/share/recently-used.xbel` que escriben Archivos y GTK. Si el registro no existe, toma los archivos más recientes de las carpetas personales. Un clic abre el archivo con `xdg-open`.
  - **Ahora:** todavía no hay servicio de reproducción (MPRIS) ni de calendario. Muestra el estado vacío, con «Nada en reproducción», controles inactivos y «Sin más eventos hoy»; no presenta una pista de ejemplo como si fuera real.

Capturas de referencia (CPU, con las fuentes del sysroot):

```sh
cairn-shell --render-ppm isla.ppm --island ESTADO --dock-hover 4
# ESTADO: reposo, temporizador, aviso, ahora, reloj (pestaña Temporizador) o bandeja
```

`island-dock.png` reúne la isla compacta (reposo, temporizador y aviso), las tres pestañas abiertas y el dock con la etiqueta sobre Terminal.

Las del lanzador, las apps abiertas y las vistas previas se generan igual:

```sh
XDG_DATA_DIRS=… cairn-shell --render-ppm lanzador.ppm --launcher ""      # o un texto de búsqueda
cairn-shell --render-ppm abiertas.ppm --dock-running ID --dock-hover 2
cairn-shell --render-ppm vistas.ppm --previews 3 --dock-hover 4
```

- `launcher/`: la caja de apps en sus tres vistas, el arrastre desde y hacia el dock y los ajustes del escritorio, con el resultado de la prueba.
- `dock-running.png`: una app abierta sin fijar tras el separador.
- `window-previews.png`: tres ventanas de la Terminal. La segunda está minimizada y la tercera aún no tiene miniatura, así que muestra el icono de la app mientras llega la captura.

## Comparativa de renderizadores

| Criterio | Smithay GLES directo | Rust 2D nativo (`tiny-skia` / `vello`) en `wlr-layer-shell` | Mantener React en WebView (WebKitGTK / Chromium) |
| --- | --- | --- | --- |
| **Fidelidad visual (vidrio 38–40 px, saturación 1.9, sombras, fuentes variables)** | Muy alta para desenfoque de fondo (Kawase multi-pasada en GPU) sobre superficies reales del compositor; alto esfuerzo manual para texto y layout complejo. | Alta en formas, radios, sombras y texto (con `harfbuzz`/`freetype`); `vello` ofrece vectorizado GPU y `tiny-skia` respaldo CPU; el desenfoque de fondo requiere cooperación del compositor (extensión/efecto backdrop). | Exacta respecto al prototipo HTML/CSS original; los resortes de Framer Motion ya existen, pero el `backdrop-filter` del WebView no desenfoca ventanas Wayland externas. |
| **Accesibilidad** | Nula de serie: exige construir árbol de foco y puente AT-SPI2 desde cero. | Buena si se integra `AccessKit` (puente nativo a AT-SPI2 en Linux), foco visible por teclado y `reduced-motion` desde el modelo `cairn-shell`. | Completa en DOM/ARIA dentro del navegador, pero con puente pesado y desalineado respecto al resto del escritorio Wayland. |
| **Coste gráfico, RAM y disco** | Mínimo (sin proceso extra ni motor de navegador; pocos MiB en disco y RAM). | Bajo–moderado (binario Rust pequeño, sin motor web; `vello` aprovecha GPU real y `tiny-skia` sirve como respaldo en software). | Muy alto: cientos de MiB en disco (rompe el presupuesto de espacio de `PLAN.md`), cientos de MiB de RAM en reposo y compilación/mantenimiento costosos. |
| **Acoplamiento y riesgo** | Un fallo de UI tumba todo el compositor y todas las sesiones de usuario. | Proceso aislado; si el shell se reinicia, el compositor y las apps siguen vivos. | Proceso aislado, pero introduce una superficie de seguridad enorme (motor JS/HTML completo). |

### Recomendación

**No adoptar WebView permanente.** El coste en disco, RAM y mantenimiento contradice el control del espacio de `PLAN.md` y no resuelve el desenfoque real sobre ventanas Wayland de terceros.

La arquitectura recomendada es **híbrida y escalonada**:

1. **Shell desacoplado (`cairn-shell` sobre `wlr-layer-shell`)**: mantiene todo el estado de ventanas, dock, isla dinámica, espacios y notificaciones en Rust con `cairn-theme`.
2. **Desenfoque de vidrio en el compositor (`cairn-compositor`, GLES)**: aplicar un shader Kawase de baja latencia sobre el framebuffer de fondo real detrás de las regiones de vidrio (`38 px` / `40 px`, saturación `1.9`), garantizando que las ventanas Wayland reales se vean a través del dock, la isla y los popovers.
3. **Renderizado de controles del shell**: usar `vello` (GPU) en hardware real (Intel Iris Xe / AMD) con respaldo `tiny-skia` (CPU) para entornos sin aceleración 3D, más `AccessKit` → AT-SPI2 para accesibilidad.

## Protocolo de medición: 60 FPS a 1080p con percentiles

El contrato visual fija un objetivo inicial de **60 FPS (16.67 ms por cuadro) a 1920×1080**, especialmente al superponer superficies de vidrio.

### Escenas de prueba

1. **Reposo a 1080p**: fondo + ventana de bienvenida + dock flotante + isla dinámica cerrada.
2. **Interacción combinada (estrés de vidrio)**: ventana desplazándose + magnificación activa del dock + isla dinámica expandida (`448×214`) + banner de notificación entrando desde la derecha.
3. **Cambio de espacio**: transición de `280 ms` con múltiples ventanas mapeadas.
4. **Movimiento reducido**: mismas acciones verificando 0 cuadros de animación intermedia.

### Recolección de métricas

```sh
# En Linux (KVM + virgl o hardware real Intel Iris Xe / AMD):
cairn-compositor \
  --backend drm \
  --size 1920x1080 \
  --refresh-hz 60 \
  --metrics-window 600 \
  --log-every 120 \
  --frame-log docs/desktop/frames-1080p.jsonl
```

Cada línea JSONL registra `samples`, `total_frames`, `dropped_frames` (`> 16.667 ms`), `min_ms`, `p50_ms`, `p95_ms`, `p99_ms`, `max_ms` y `mean_ms`.

### Criterios de aceptación y alcance por entorno

- **Objetivo cuantitativo (hardware real Intel Iris Xe / AMD y banco de pruebas Linux KVM + `virgl`)**: `p50 <= 8.0 ms`, `p95 <= 14.0 ms` y `p99 <= 16.67 ms` a 1920×1080 durante la escena de estrés de vidrio.
- **Anfitrión macOS (HVF)**: se validan las pruebas unitarias (`cargo test -p cairn-theme -p cairn-shell`), la autocomprobación (`cairn-shell --self-test`) y la integración funcional sin aceleración 3D (`llvmpipe`); las mediciones de rendimiento reales se registrarán en Linux sobre KVM + `virgl` y en hardware real.

## Cursores

El tema de cursores **Cairn** lo genera `cairn-cursor-theme` (`crates/cairn-shell/src/cursor_theme.rs`) dentro de `/usr/share/icons/Cairn/cursors`, en formato Xcursor.

- **Contenido:** 27 cursores con los nombres CSS y `cursor-shape-v1`, y enlaces para los nombres X11 heredados (`left_ptr`, `hand2`, `xterm`, `sb_h_double_arrow`…). Vienen en 24, 32, 48 y 64 px.
- **Estilo:**
  - flechas y formas en el índigo oscuro de Cairn con borde blanco;
  - manos, prohibido, ayuda y lupa con glifos lucide en blanco con trazo oscuro;
  - sombra suave en todos;
  - `wait` y `progress` animados, con 12 cuadros de 60 ms.
- **Compositor:** dibuja con el mismo tema sus propios cursores (la flecha sobre las cabeceras y fuera de los clientes) y los que las aplicaciones piden por nombre con `cursor-shape-v1` (Brave, foot y el shell).
- **Shell:** pone la mano sobre los iconos del dock y sobre la isla, y la flecha en el resto.
- **GTK:** carga el tema mediante `XCURSOR_THEME=Cairn` y `XCURSOR_SIZE=24` (`cairn-session`), y con `gtk-cursor-theme-name` en `settings.ini`.

Evidencias:

- `cursors.png`: los 27 cursores a 48 px sobre fondo claro y sobre fondo oscuro. El punto rojo marca el punto activo.
- `make test-graphics-image` pasa el puntero sobre un icono del dock y exige `cursor_pointer_on_dock`, es decir, que el compositor registre `{"cursor":"pointer"}`. `docs/graphics/drm-screen.png` muestra la mano en la salida real.
- Tests de `cursor_theme`: todos los cursores en todos los tamaños, ida y vuelta Xcursor, nombres heredados y punta de la flecha.

## Ratón, menús contextuales y tamaño de ventana

El compositor entrega movimiento, botones y rueda a la superficie de la app,
incluidos sus `xdg_popup`. Las apps de terceros dibujan sus propios menús; el grab de
GTK mantiene la entrada en el menú y consume el clic que lo cierra. Cada app
elige su cursor de texto, enlace o arrastre; Cairn dibuja el tema solicitado.

El clic derecho en el fondo ofrece **Abrir Archivos**, **Abrir Terminal** y
**Cancelar**. En un icono instalado del dock ofrece las ventanas abiertas para activarlas o
restaurarlas, **Nueva ventana** (o **Abrir aplicación** si no hay ninguna) y
**Cancelar**. El menú permanece dentro de la salida, muestra la mano sobre sus
acciones y se cierra con un clic fuera o Escape. Mientras está abierto recibe
el teclado; al cerrar devuelve el foco anterior. No se ofrecen ajustes ni
acciones de aplicaciones que aún no están instaladas.

Una franja exterior de 8 px permite redimensionar ventanas por los cuatro
bordes y las cuatro esquinas, con el cursor de dirección correspondiente.
Las ventanas maximizadas no se redimensionan. Se respetan los límites de tamaño
de la app; sin límites se aplica un mínimo de contenido de 320×160. Las
peticiones `xdg_toplevel.resize` requieren el seat y el serial del clic de la
superficie. Soltar otro botón no termina el arrastre del botón izquierdo.

Comprobación reproducible:

```sh
cargo test -p cairn-compositor -p cairn-shell --features cairn-shell/wayland-layer-shell
python3 scripts/build_compositor.py
# Construir una imagen nueva; root_image.py preserva una imagen existente.
python3 scripts/root_image.py --output images/cairn-graphics.ext4
make test-graphics-image
```

`input-unit-tests.json` y `input-unit-tests.log` conservan las 79 pruebas del
compositor y el shell. `docs/graphics/drm-testbed.json` registra el cambio real del cliente de 640 a
700 px, la vuelta al tamaño inicial, mover y maximizar, menús de las apps,
menús del fondo y dock, cierre con Escape y lanzamiento de Terminal desde el
menú del dock. `context-menu.png` conserva la captura del menú del fondo en el
banco de pruebas con scanout 2D. Esta comprobación no demuestra todos los
cursores dentro de cada app ni sustituye las pruebas físicas.

## Minimizar y recuperar ventanas desde el dock

El botón amarillo y `xdg_toplevel.set_minimized` quitan la ventana del espacio
visible sin destruir su superficie ni terminar su proceso. El compositor
conserva su posición y su estado maximizado. Las ventanas ocultas no reciben
callbacks de cuadro. Al restaurar, vuelven a su posición y pueden recibir el
foco sin iniciar otro proceso.

El dock consume `wlr-foreign-toplevel-management-v1`, versión 1: inventario de
ventanas, título, app_id, activación, maximizar, minimizar y cierre. No usa
archivos de intercambio ni supone que un PID equivale a una ventana. La lista
incluye las ventanas minimizadas y se vuelve a anunciar si el shell se
reconecta. Los cambios se envían con `done`; los handles cerrados se retiran.

- Un clic en el icono restaura una ventana minimizada de esa app o activa una
  existente; si no tiene ventanas, la lanza.
- El menú del icono permite elegir una ventana concreta o abrir una nueva.
- El punto indica una app con ventanas visibles; un anillo hueco indica que todas
  sus ventanas están minimizadas. Al cerrar la última, desaparece el indicador.
- `Super+Tab` recupera primero la última ventana minimizada, incluidas las apps
  que todavía no tienen icono propio en el dock; después continúa el ciclo de
  ventanas visibles.

El banco de pruebas acelerado minimiza Terminal con el semáforo, la restaura
con su icono, vuelve a pulsar el icono sin duplicarla, la cierra y la lanza otra
vez. Exige `window_minimized`, `window_unminimized`, `dock_tracks_minimized`,
`dock_tracks_closed`, `dock_activates_existing` y `terminal_instances` (dos
ventanas creadas en total: antes y después del cierre). Los comandos y los
resultados están en `docs/graphics/drm-testbed.json` y el registro acelerado.
La integración nueva sigue pendiente de repetirse en hardware físico.

Esta prueba recorre una ventana de Terminal cada vez. La selección entre varias
ventanas de la misma app y la reconexión del shell están implementadas, pero
no cuentan aún con una prueba específica de integración.
