# Aplicaciones del sistema

Cada aplicación del dock (`SYSTEM_APPS` del prototipo) es un programa independiente. No se reescriben desde cero: se usan proyectos libres, compilados desde sus fuentes verificadas y configurados con el aspecto Cairn.

| App | Programa | Licencia | Estado |
| --- | --- | --- | --- |
| Terminal | [foot](https://codeberg.org/dnkl/foot) 1.28.0 | MIT | integrada |
| Archivos, Navegador, Fotos, Código, Notas, Calculadora, Monitor, Ajustes | — | — | pendientes |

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

## Lanzamiento

- Cada app tiene una entrada de escritorio estándar: `/usr/share/applications/org.cairnos.<App>.desktop`.
- Al pulsar un icono del dock, `cairn-shell` lee la línea `Exec` de esa entrada y la lanza (`crates/cairn-shell/src/launch.rs`).
- Los errores de la app quedan en `~/.local/state/cairn/shell.log`.

## Terminal

`/etc/xdg/foot/foot.ini` reproduce la app Terminal del prototipo (`TerminalApp` en `App.jsx`):

- fondo `#0e102c` con alfa 0.88;
- texto `#e8eaff`;
- JetBrains Mono de 13 px con interlineado de 21 px;
- la paleta `T_C` en los colores ANSI;
- cursor de barra en el acento `#b8bcff`;
- tamaño inicial de 780x426, que con la cabecera de 44 px da los 780x470 del prototipo.

foot pide decoración de servidor, así que lleva el marco Cairn del compositor con el título «Terminal». Cada usuario puede sobrescribir la configuración en `~/.config/foot/foot.ini`.

foot exige un locale UTF-8. El sistema compila ahora `C.UTF-8` y `es_CO.UTF-8` desde las fuentes de glibc (`python3 scripts/build_base.py locales`, ver `docs/base/locales.json`) y usa `LANG=C.UTF-8` por omisión.

Evidencias:

- `make test-graphics-image` pulsa el icono Terminal del dock. Exige `terminal_launched` (el shell lanza foot) y `terminal_mapped` (el compositor mapea una ventana con `app_id` `org.cairnos.Terminal`).
- `terminal.png`: foot del sysroot dentro del compositor anidado con el shell y la configuración Cairn.

Pendiente:

- Desenfocar el fondo translúcido de las ventanas: foot no implementa `ext-background-effect-v1`, así que el compositor tendría que hacerlo por su cuenta.
- Indicador de app abierta en el dock.
- Esquinas inferiores redondeadas del marco.
