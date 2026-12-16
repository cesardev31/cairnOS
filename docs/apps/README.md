# Aplicaciones del sistema

Cada aplicación del dock (`SYSTEM_APPS` del prototipo) es un programa independiente. No se reescriben desde cero: se usan proyectos libres, compilados desde sus fuentes verificadas y configurados con el aspecto Cairn.

| App | Programa | Licencia | Estado |
| --- | --- | --- | --- |
| Terminal | [foot](https://codeberg.org/dnkl/foot) 1.28.0 | MIT | integrada |
| Archivos | [Thunar](https://docs.xfce.org/xfce/thunar/start) 4.20.11 (GTK3, solo Wayland) | GPL-2.0-or-later | integrada |
| Navegador | [Brave](https://github.com/brave/brave-browser) 1.101.63 (binario oficial firmado) | MPL-2.0 | integrada |
| Fotos, Código, Notas, Calculadora, Monitor, Ajustes | — | — | pendientes |

## Cómo se construyen

- `config/apps-sources.json` fija la versión, la URL y los hashes SHA-256/SHA-512 de cada fuente.
- `python3 scripts/build_apps.py sources` descarga y verifica las fuentes.
  - La firma PGP se comprueba contra la huella fijada del autor. Para foot, fcft y tllist es la de Daniel Eklöf, `B19964FBBA09664CC81027ED5BBD4992C116573F`, y queda en `signatures.log`.
  - Para pixman se comprueba además el SHA-512 que publica upstream.
  - Escribe `sources.lock.json` y extrae las licencias a `licenses/`.
- `python3 scripts/build_apps.py packages` compila con el mismo sysroot, archivo cruzado de Meson y `wayland-scanner` que la pila gráfica. Resultado en `packages-validation.json`.
- Dependencias de la terminal:
  - pixman 0.46.4 (MIT);
  - tllist 1.1.0 (MIT);
  - fcft 3.3.3 (MIT), con shaping de grafemas por HarfBuzz;
  - JetBrains Mono (OFL-1.1), del mismo commit fijado de Google Fonts que Onest y Bricolage.

- Dependencias de Archivos (todas con hash fijado; GNOME con el `sha256sum` de upstream; pcre2 y dbus con firma PGP):
  - pcre2 10.49, GLib 2.90.2 (también sus herramientas nativas), libpng 1.6.59, cairo 1.18.6, fribidi 1.0.18, pango 1.58.3, gdk-pixbuf 2.44.8, libxml2 2.15.4, at-spi2-core 2.62.2 (solo ATK), libepoxy 1.5.10;
  - GTK 3.24.52 sin backend X11, hicolor-icon-theme 0.18, dbus 1.16.6;
  - Xfce 4.20: libxfce4util, xfconf, libxfce4ui, exo y thunar.
  - `patches/thunar-wayland-sin-x11.patch` quita la exigencia de X11 del `configure` de Thunar y protege `gdkx.h`.
  - Los `.la` de libtool se borran del sysroot tras cada instalación.
- El tema de iconos `Cairn` (`/usr/share/icons/Cairn`) lo genera `cairn-icon-theme` (`crates/cairn-shell/src/icon_theme.rs`) a partir de los glifos lucide: 994 PNG, 4,2 MB.

- Navegador: **excepción a la regla de compilar desde fuentes**. Compilar Brave exige el árbol completo de Chromium (~100 GiB, por encima del techo de 40 GiB) y sus toolchains precompilados, así que se usa el zip oficial de GitHub:
  - la firma PGP del archivo `.sha256` se comprueba contra la clave «Brave Checksums Release» `B840107020F8BED83CF7696DEDC0814C91A8144D` (publicada en brave.com/signing-keys); ese archivo fija el SHA-256 del zip, y además se fijan SHA-256 y SHA-512 en el manifiesto (`"kind": "prebuilt"`);
  - se instala en `/opt/brave`; la licencia queda en `licenses/brave/`.
- Bibliotecas que Brave necesita, compiladas desde fuentes con hash fijado: cliente X11 (xorgproto, xcb-proto, libXau, xtrans, libxcb, libX11, libXext, libXfixes, libXrender, libXrandr, libXdamage, libXcomposite; no hay servidor X), alsa-lib 1.2.16.1, NSPR 4.41 y NSS 3.135 (además contra el `SHA256SUMS` de Mozilla), la biblioteca cliente de CUPS 2.4.21 sin TLS y at-spi2-core completo (puente de accesibilidad).

## Lanzamiento

- Cada app tiene una entrada de escritorio estándar: `/usr/share/applications/org.cairnos.<App>.desktop`.
- Al pulsar un icono del dock, `cairn-shell` lee la línea `Exec` de esa entrada y la lanza (`crates/cairn-shell/src/launch.rs`).
- Los errores de la app quedan en `~/.local/state/cairn/shell.log`.

## Terminal

`/etc/xdg/foot/foot.ini` reproduce la app Terminal del prototipo (`TerminalApp` en `App.jsx`):

- fondo `#0e102c` con alfa 0.88;
- texto `#e8eaff`;
- JetBrains Mono de 13 px con interlineado de 21 px;
- la paleta `T_C` en los colores ANSI, y también en enlaces, etiquetas de salto, búsqueda e indicador de desplazamiento;
- cursor de barra en el acento `#b8bcff`;
- tamaño inicial de 780x426, que con la cabecera de 44 px da los 780x470 del prototipo.

### Uso práctico, al estilo de Ghostty

foot no tiene pestañas ni divisiones; el resto del comportamiento cotidiano de Ghostty se cubre así:

| Función | Cómo |
| --- | --- |
| Copiar / pegar | Ctrl+C con texto seleccionado / Ctrl+V. Sin selección, Ctrl+C interrumpe. También Ctrl+Mayús+C / V, y con el ratón: seleccionar copia y el clic derecho abre un menú con Copiar, Pegar, Buscar y Nueva ventana |
| Nueva ventana en la misma carpeta | Ctrl+Mayús+N; zsh informa la carpeta con OSC 7 |
| Saltar entre órdenes | Ctrl+Mayús+Z / X (o Ctrl+Mayús+RePág / AvPág); zsh marca cada orden con OSC 133 |
| Buscar en el historial | Ctrl+Mayús+F (o Ctrl+Mayús+R); dentro, Ctrl+R / Ctrl+S |
| Enlaces | Ctrl+Mayús+O abre y Ctrl+Mayús+Y copia, mediante etiquetas de teclado; se abren con `xdg-open` |
| Tamaño de letra | Ctrl + / − / 0 |
| Historial | 10 000 líneas, Mayús+RePág / AvPág / Inicio / Fin e indicador de línea |
| Otros | Ocultar el puntero al escribir, redimensionado por píxeles con la rejilla centrada, F11 a pantalla completa, Ctrl+Retroceso borra la palabra anterior |

`/etc/zsh/zshrc` completa la integración:

- Prompt del prototipo en la Terminal: `usuario@cairn` en verde, carpeta en azul, rama de git en acento si hay git, y `$` en rojo si la orden anterior falló. Las órdenes de más de 3 s muestran su duración a la derecha. En las consolas de texto (TTY y serie) el prompt sigue siendo `usuario$ `.
- Título de la ventana: la orden en curso o la carpeta actual. Lo usan el marco y el menú del dock para distinguir ventanas.
- Completado con menú navegable y sin distinguir mayúsculas; historial compartido de 10 000 órdenes sin duplicados; búsqueda por prefijo con las flechas; Inicio, Fin, Supr y Ctrl+flechas.
- Alias `ll`, `la`, `..` y `abrir`, y la orden `atajos`, que lista los atajos de la Terminal.

`/usr/bin/xdg-open` abre las URL en el Navegador y las carpetas y archivos con Archivos. Thunar abre cada archivo con su aplicación.

foot pide decoración de servidor, así que lleva el marco Cairn del compositor. Cada usuario puede sobrescribir la configuración en `~/.config/foot/foot.ini` y ampliar la de zsh en `~/.zshrc`.

foot exige un locale UTF-8. El sistema compila ahora `C.UTF-8` y `es_CO.UTF-8` desde las fuentes de glibc (`python3 scripts/build_base.py locales`, ver `docs/base/locales.json`) y usa `LANG=C.UTF-8` por omisión.

Comprobaciones de la configuración (`terminal-config.json`):

- `foot --check-config` del sysroot valida `foot.ini`; con una opción inválida falla.
- El zsh del sysroot, en un pseudoterminal, carga `zshrc`. Se comprobó el prompt con `$` en rojo tras un error, OSC 7 con la ruta codificada, las marcas OSC 133 (A, C y D con el código de salida), el título, la duración de una orden de 3,2 s y el completado con Tab. Sin `WAYLAND_DISPLAY`, el prompt es `usuario$ `.

Evidencias:

- `make test-graphics-image` pulsa el icono Terminal del dock. Exige `terminal_launched` (el shell lanza foot) y `terminal_mapped` (el compositor mapea una ventana con `app_id` `org.cairnos.Terminal`).
- `terminal.png`: foot del sysroot dentro del compositor anidado con el shell y la configuración Cairn.

## Archivos

- Thunar usa el tema GTK `Cairn` (`/usr/share/themes/Cairn/gtk-3.0/gtk.css`, sobre Adwaita oscuro) y los iconos `Cairn` (`/etc/xdg/gtk-3.0/settings.ini`).
- fontconfig asigna Onest a sans-serif y JetBrains Mono a monospace (`/etc/fonts/conf.d/55-cairn-familias.conf`).
- `/etc/xdg/xfce4/xfconf/xfce-perchannel-xml/thunar.xml` define la vista de iconos, sin barra de menús, con panel de accesos.
- GTK3 pide el marco por `org_kde_kwin_server_decoration`; el compositor responde siempre «servidor», así que Thunar lleva el marco Cairn.
- `cairn-session` arranca un bus D-Bus de sesión (xfconf lo necesita) y usa `LANG=es_CO.UTF-8`; Thunar sale en español.
- Carpetas personales: en la primera sesión, `cairn-session` crea Escritorio, Descargas, Plantillas, Público, Documentos, Música, Imágenes y Vídeos, junto con `~/.config/user-dirs.dirs`. También pone accesos a Documentos, Descargas, Imágenes, Música y Vídeos en el panel lateral (`~/.config/gtk-3.0/bookmarks`). Después respeta lo que cambie el usuario.
- Menú contextual: **Abrir Terminal aquí** abre foot en la carpeta (complemento `thunar-uca`, `/etc/xdg/Thunar/uca.xml`). Además de mover a la papelera, se ofrece **Eliminar**, porque aún no hay servicio de papelera (gvfs).
- Tema: barra de ruta en pastillas, selección por arrastre en el acento, pestañas y barras de progreso con los tokens de Cairn.

Evidencias:

- `make test-graphics-image` pulsa Terminal y luego Archivos. Exige `files_launched` y `files_mapped` (`app_id` `thunar`).
- `apps-drm.png`: segunda captura DRM del banco de pruebas con las dos ventanas abiertas.

## Navegador

- `/usr/bin/brave` lanza `/opt/brave/brave` nativo en Wayland (`--ozone-platform=wayland`) y con el idioma de `LANG` (`es-419` para español). Cada usuario puede añadir opciones en `~/.config/brave-flags.conf`.
- El sandbox de Chromium usa user namespaces: el kernel activa `CONFIG_USER_NS`, `CONFIG_PID_NS` y `CONFIG_NET_NS`. No hay ningún binario setuid y la raíz sigue montada con `nosuid`.
- Brave pide decoración de servidor y lleva el marco Cairn.
- El dock, el lanzador y las vistas previas muestran el icono propio de Brave, no un mosaico Cairn: `build_apps.py` copia los `product_logo_{16,24,32,48,128}.png` del zip firmado a `/usr/share/icons/hicolor/<tamaño>/apps/brave-browser.png` (clave `icons` del manifiesto), y la entrada `org.cairnos.Browser` usa `Icon=brave-browser`.

Evidencias:

- `make test-graphics-image` pulsa también Navegador y exige `browser_launched` y `browser_mapped` (`app_id` `brave-browser`). `apps-drm.png` muestra las tres ventanas.

Pendiente:

- En el banco de pruebas el proceso GPU de Brave no consigue un contexto ES 3.0 con virgl y dibuja por software; comprobarlo en la Iris Xe física.
- Sin bus del sistema (`/run/dbus/system_bus_socket`) ni UPower: Brave lo avisa en `shell.log`.

Pendiente en Archivos:

- Miniaturas (tumbler), montaje de unidades (gvfs/udisks) y vista de la papelera.

- Desenfocar el fondo translúcido de las ventanas: foot no implementa `ext-background-effect-v1`, así que el compositor tendría que hacerlo por su cuenta.
- Esquinas inferiores redondeadas del marco.
