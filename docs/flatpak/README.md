# Apps de Flathub: `cairn` y Flatpak

La tienda muestra el catálogo completo de Flathub y `cairn install` instala sus apps con Flatpak. Quien usa CairnOS solo ve `cairn`: no hace falta conocer Flatpak.

| Orden | Qué hace |
| --- | --- |
| `cairn install firefox` | Nombre corto de la selección de CairnOS (`crates/cairn-programs/data/store.tsv`) |
| `cairn install org.gnome.Chess` | Cualquier app de Flathub, por su identificador |
| `cairn search ajedrez` | Busca en Flathub y en Nixpkgs |
| `cairn run`, `list`, `info`, `update`, `remove` | Igual que con el resto de programas; `remove --datos` borra también sus datos |
| `cairn clean` | Quita además las bibliotecas de Flatpak que ya no usa nadie |

## De dónde sale cada cosa

- **Apps con ventana:** Flathub. Ghostty no está publicada allí y sigue viniendo de Nixpkgs.
- **Programas de terminal** (`git`, `ripgrep`…): Nixpkgs.
- **Archivos descargados** (.deb, .rpm, AppImage): como antes.
- **Sistema:** pacman y `[cairn]`.

Lo que ya estaba instalado de otra fuente se queda en ella y se actualiza desde ella: `cairn` no instala dos copias de la misma app.

## Cómo funciona

- **Por cuenta:** todo vive en `~/.local/share/flatpak`. No se compila `flatpak-system-helper` y no se pide contraseña, con la excepción de X11 que se explica abajo.
- **Firma:** el repositorio se añade con la clave que publica Flathub y OSTree verifica cada descarga. `cairn` se niega a usar un remoto `flathub` con otra dirección o sin verificación.
- **Catálogo:** es el índice AppStream de Flathub (unos 15 MB, se renueva a diario). Trae nombre, resumen en el idioma del sistema si existe, categoría e icono. La tienda lo lee con `cairn __flathub`; por la red solo pide la ficha y las capturas de la app que se abre y el orden de popularidad.
- **Avance:** `cairn` lee el de Flatpak y lo pasa a la tienda (`@avance`, en milésimas del total de operaciones).
- **Accesos directos:** Flatpak los crea con `FLATPAK_BINARY=/usr/bin/cairn`, así que abrir una app desde el dock, Archivos o un enlace pasa siempre por `cairn run`.
- **X11:** CairnOS solo habla Wayland. Si una app pide `x11`, `cairn run` le da el `xwayland-satellite` de la sesión: lo arranca la primera que lo necesita, lo comparten todas las de Flathub y termina al cerrar la sesión. Su `DISPLAY` se publica en D-Bus una sola vez, así que abrir otra app no afecta a Steam. A cambio, las apps X11 de Flathub pueden ver las ventanas y el teclado de las demás apps X11; las de Wayland siguen aisladas y los programas encerrados tienen su propio servidor. La primera vez lo instala desde Nixpkgs, y eso sí pide la contraseña porque `/nix/store` es de root. El compositor anuncia `wp_viewporter`, sin el que el puente no arranca. Su Xwayland recibe las rutas del Mesa de `/nix/graphics` para ofrecer OpenGL (GLX); Steam lo necesita (ver `docs/steam/`).
- **Iconos:** el escritorio solo dibuja PNG. Para las apps que traen solo un SVG usa el PNG del índice.

## Construcción

`make flatpak` compila libseccomp, xdg-dbus-proxy, OSTree, libyaml, libxmlb, AppStream y Flatpak desde las fuentes de `config/flatpak-sources.json` (SHA-256 y SHA-512 fijados). Licencias en `licenses/`, versiones en `sources.lock.json`.

## Prueba

`make test-flathub` arranca la imagen con internet, abre la tienda, instala la calculadora de GNOME con el ratón, la abre, instala un juego que solo habla X11 y lo quita todo. Resultado en `testbed.json`, registro en `testbed.log` y capturas en esta carpeta.

## Límites

- La primera app descarga también su plataforma: entre 0,5 y 1 GB que comparten las siguientes.
- Los permisos se ven en la ficha antes de instalar, pero todavía no se pueden cambiar desde la tienda.
- `cairn rollback` solo deshace cambios de los programas de Nixpkgs.
- Los textos largos de las fichas llegan en el idioma en que los publica cada proyecto, casi siempre inglés.
