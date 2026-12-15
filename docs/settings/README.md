# Ajustes (`cairn-settings`)

App de ajustes del escritorio. Sigue `SettingsApp` del prototipo
(`cairn-desktop-src/cairn/src/App.jsx`, captura `docs/design/references/app-ajustes.png`):

- **Barra lateral**: buscador, tarjeta de la cuenta y los grupos «Personal» y «Sistema».
- **Cabecera**: icono, título y descripción de la sección.
- **Cuerpo**: columna de hasta 660 px.

Código: `crates/cairn-shell/src/settings.rs` (modelo y dibujo) y `settings_wayland.rs` (ventana xdg).
Entrada de escritorio: `config/base/usr/share/applications/org.cairnos.Settings.desktop`; el dock la abre como «ajustes».

## Qué hace cada sección

Todo lo que se puede cambiar se guarda al momento en `~/.config/cairn/desktop.conf` (`crates/cairn-shell/src/preferences.rs`). El archivo se escribe de forma atómica con un temporal y `rename`. Lo que el sistema todavía no sabe cambiar se muestra como estado real, sin interruptores de adorno.

| Sección | Qué cambia | Qué solo muestra | Cuándo se aplica |
|---|---|---|---|
| Tu cuenta | nombre visible (`name`) y color del avatar (`avatar`) | usuario, contraseña (se cambia con `passwd`) y rol (miembro de `wheel`) | en vivo |
| Red y Wi‑Fi | — | interfaces de `/sys/class/net`, IPv4 de `ip -4 -o addr` y adaptador Wi‑Fi | — |
| Apariencia | modo claro/oscuro/automático (claro de 7 a 19 h), acento, fondo (4), transparencia (0–100 %, pasos de 5), reducir movimiento | vista previa del escritorio | en vivo (shell y marcos del compositor) |
| Apariencia | panel y dock (flotante, barra, lateral) | — | al volver a iniciar sesión, porque cambia las capas |
| Idioma y región | teclado (latam, es, us, us-intl, br) y formato de 12 o 24 horas | idioma (solo español) y zona horaria (`/etc/localtime`) | hora en vivo; teclado al iniciar sesión (`cairn-session` → `--xkb-layout`) |
| Aplicaciones | — | paquetes de `/var/lib/pacman/local`, con buscador | — |
| Almacenamiento | vaciar la papelera (`~/.local/share/Trash`) | uso real del disco raíz (`statvfs`), paquetes, carpeta personal (medida en otro hilo, por bloques y sin cruzar montajes) | al momento |
| Privacidad y seguridad | — | firmas obligatorias de pacman, actualizaciones A/B, cifrado (dm-crypt) y telemetría (no hay) | — |
| Atajos de teclado | — | los atajos reales del compositor | — |
| Acerca de Cairn | — | versión, núcleo, equipo, procesador, memoria, disco y resumen de la configuración | — |

El shell vuelve a leer `desktop.conf` cuando cambia su fecha de modificación (`reload_preferences`). En modo automático también cambia de tema cuando llega la hora. El compositor guarda los marcos de ventana junto con esa fecha, así que se vuelven a dibujar con el tema nuevo.

## Teclado

- **Ratón**: clic, arrastre en la barra de transparencia y rueda para desplazar.
- **Teclado**:
  - escribir busca secciones, o edita el campo activo (Nombre, buscador de paquetes);
  - ↑/↓ cambia de sección;
  - Re Pág/Av Pág desplaza;
  - Esc cierra el menú, después borra la búsqueda y después cierra la ventana.

## Capturas

`cairn-settings --render-ppm RUTA --section S [--light] [--menu] [--search T] [--scroll PX] [--size AxB]` dibuja una sección en CPU con datos de ejemplo (no del anfitrión). Las PNG de esta carpeta salen de:

```sh
FONTCONFIG_FILE=… build/cargo/debug/cairn-settings --render-ppm docs/settings/red.ppm --section red
```

## Pruebas

`cargo test -p cairn-shell --features wayland-layer-shell,fonts --lib` comprueba lo siguiente:

- los clics de apariencia guardan;
- la barra de transparencia va en pasos de 5;
- el buscador filtra y sigue la coincidencia;
- el menú del teclado y el campo del nombre funcionan;
- todos los controles quedan dentro de la ventana;
- se lee la base de pacman;
- `desktop.conf` sale igual tras escribirlo y leerlo, y sigue siendo compatible con el formato del instalador.
