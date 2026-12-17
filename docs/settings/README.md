# Ajustes (`cairn-settings`)

App de ajustes del escritorio. Sigue `SettingsApp` del prototipo
(`cairn-desktop-src/cairn/src/App.jsx`, captura `docs/design/references/app-ajustes.png`):

- **Barra lateral**: buscador, tarjeta de la cuenta y los grupos «Personal» y «Sistema».
- **Cabecera**: icono, título y descripción de la sección.
- **Cuerpo**: columna de hasta 660 px.

Código: `crates/cairn-shell/src/settings.rs` (modelo y dibujo) y `settings_wayland.rs` (ventana xdg).
Entrada de escritorio: `config/base/usr/share/applications/org.cairnos.Settings.desktop`; el dock la abre como «ajustes».

## Aspecto

Sobrio a propósito: iconos de un solo trazo sin mosaicos de colores, selección neutra, sin degradados y filas (título, explicación y control) agrupadas en tarjetas con líneas finas. El color de acento queda para lo elegido. Lo que cambia el aspecto del escritorio se elige sobre un dibujo del propio escritorio (`Mini`), con su fondo y su acento.

## Qué hace cada sección

Todo lo que se puede cambiar se guarda al momento en `~/.config/cairn/desktop.conf` (`crates/cairn-shell/src/preferences.rs`). El archivo se escribe de forma atómica con un temporal y `rename`. Lo que el sistema todavía no sabe cambiar se muestra como estado real, sin interruptores de adorno.

| Sección | Qué cambia | Qué solo muestra | Cuándo se aplica |
|---|---|---|---|
| Tu cuenta | nombre visible (`name`) y color del avatar (`avatar`) | usuario, contraseña (se cambia con `passwd`) y rol (miembro de `wheel`) | en vivo |
| Red y Wi‑Fi | — | interfaces de `/sys/class/net`, IPv4 de `ip -4 -o addr` y adaptador Wi‑Fi | — |
| Apariencia | modo claro/oscuro/automático (claro de 7 a 19 h), elegido sobre el escritorio propio en pequeño; acento, fondo (4) y transparencia (0–100 %, pasos de 5) | — | en vivo (shell y marcos del compositor) |
| Dock | estilo (flotante, barra, lateral), tamaño de los iconos (36–64 px), aumento bajo el puntero, ocultarlo siempre y rebote al abrir | — | en vivo |
| Caja de apps | vista (pantalla completa, compacta o solo buscador) y tamaño de los iconos (48, 64, 80 px) | — | al abrirla |
| Isla dinámica | abrir al pasar el puntero o con un clic, fecha, música y segundos que dura un aviso (3, 5, 8, 12) | la isla en reposo con lo elegido | en vivo |
| Animaciones | activarlas o no (`reduced_motion`) y su velocidad (calmada ×0,7, normal, rápida ×1,5) | — | en vivo, también en el compositor |
| Idioma y región | zona horaria, idioma (es, en, pt, fr, de, it), región de los formatos (56), teclados (hasta 4) y formato de 12 o 24 horas | hora del mundo, día y noche, muestra de los formatos | en vivo; las aplicaciones abiertas toman idioma y formatos al reabrirlas |
| Aplicaciones | — | paquetes de `/var/lib/pacman/local`, con buscador | — |
| Almacenamiento | vaciar la papelera (`~/.local/share/Trash`) | uso real del disco raíz (`statvfs`), paquetes, carpeta personal (medida en otro hilo, por bloques y sin cruzar montajes) | al momento |
| Privacidad y seguridad | — | firmas obligatorias de pacman, actualizaciones A/B, cifrado (dm-crypt) y telemetría (no hay) | — |
| Atajos de teclado | — | los atajos reales del compositor | — |
| Acerca de Cairn | — | versión, núcleo, equipo, procesador, memoria, disco y resumen de la configuración | — |

El shell vuelve a leer `desktop.conf` cuando cambia su fecha de modificación (`reload_preferences`). En modo automático también cambia de tema cuando llega la hora. El compositor guarda los marcos de ventana junto con esa fecha, así que se vuelven a dibujar con el tema nuevo.

## Idioma y región

`settings/region.rs`. Todas las listas usan el mismo selector con buscador.

- **Hora**: mapa de puntos (Natural Earth) con el día y la noche reales; con el color de acento, donde rige la misma hora. Un clic elige la ciudad de referencia más cercana; «Cambiar ciudad» busca por ciudad, país o desfase. Lo aplica `cairn-timezone` en `/etc/localtime`. Nada en la sesión define `TZ`: taparía ese archivo (era la causa de que elegir una zona no tuviera efecto).
- **Idioma**: `i18n.rs` traduce los textos de `data/messages.tsv` (la clave es el texto en español). Una prueba recorre el código y falla si falta una traducción. El asistente de instalación y la pantalla de inicio siguen solo en español.
- **Región**: `formats.rs` muestra fecha, número, moneda e inicio de semana leídos del locale de glibc, los mismos que reciben las aplicaciones en `LC_*`.
- **Teclado**: `keyboards.rs` lista las distribuciones de xkeyboard-config con su traducción. El compositor las aplica sin cerrar la sesión y Super + Mayús + Espacio cambia entre ellas; la isla dice cuál queda activa.

Los nombres de países y ciudades (Unicode CLDR) y el mapa se regeneran con `python3 scripts/update_places.py` (versiones y hashes en `places.lock.json`).

Las secciones del escritorio se prueban con el ratón en `python3 scripts/testbed_launcher.py` (`docs/desktop/launcher/results.json`).

Prueba en una sesión real: `python3 scripts/testbed_region.py` (`region/results.json` y capturas). Comprueba isla, `date`, navegador, terminal y escritura.

## Teclado

- **Ratón**: clic, arrastre en los deslizadores y rueda para desplazar.
- **Teclado**:
  - escribir busca secciones, o edita el campo activo (Nombre, buscador de paquetes);
  - ↑/↓ cambia de sección;
  - Re Pág/Av Pág desplaza;
  - Esc cierra el menú, después borra la búsqueda y después cierra la ventana.

## Capturas

`cairn-settings --render-ppm RUTA --section S [--light] [--pick zona|idioma|region|teclado] [--language en] [--search T] [--scroll PX] [--size AxB]` dibuja una sección en CPU con datos de ejemplo (no del anfitrión). Las PNG de esta carpeta salen de:

```sh
FONTCONFIG_FILE=… build/cargo/debug/cairn-settings --render-ppm docs/settings/red.ppm --section red
```

## Pruebas

`cargo test -p cairn-shell --features wayland-layer-shell,fonts --lib` comprueba lo siguiente:

- los clics de apariencia guardan;
- la barra de transparencia va en pasos de 5;
- el buscador filtra y sigue la coincidencia;
- el selector, el mapa, los teclados y el campo del nombre funcionan;
- todos los controles quedan dentro de la ventana;
- se lee la base de pacman;
- `desktop.conf` sale igual tras escribirlo y leerlo, y sigue siendo compatible con el formato del instalador.
