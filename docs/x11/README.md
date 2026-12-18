# Compatibilidad con X11

CairnOS es un escritorio Wayland. Las apps que todavía solo hablan X11 abren con
una capa propia del sistema, el paquete `cairn-x11`:

| Pieza | Qué hace |
|---|---|
| Xwayland 26.1.0 | Servidor X11 que dibuja en el compositor (glamor con OpenGL ES sobre EGL/GBM). |
| xwayland-satellite 0.8.3 | Puente: cada ventana X11 es una ventana más del escritorio. |
| xkbcomp 1.5.0 | Compila el teclado para Xwayland. |
| libglvnd 1.7.1 (solo GLX) | `libGL` con la que enlaza la extensión GLX de Xwayland, en `/usr/lib/xwayland`. |
| libxkbfile, libfontenc, libXfont2, libxshmfence, libxcvt, xcb-util(-renderutil, -image, -cursor) | Dependencias que el sistema aún no tenía. |

## Sin duplicar

La capa se enlaza contra lo que el sistema ya compila: Mesa (EGL, GBM y los
controladores), libdrm, libxcb, libX11, libXau, pixman, epoxy, OpenSSL y
xkbcommon. libglvnd se compila sin EGL ni GLES, que son de Mesa. En total son unos
16 MB sin quitar los símbolos. Antes, la compatibilidad salía de Nixpkgs con su
propio Xwayland, su Mesa y su glibc: varios cientos de MB y la contraseña en el
primer inicio.

## OpenGL

Mesa se compila sin glvnd: da EGL, GBM y OpenGL ES, pero no un `libGL` de
escritorio. De ahí salen dos reglas:

- **libglvnd va aparte**, en `/usr/lib/xwayland`, y Xwayland la encuentra por su
  RPATH. Si estuviera en `/usr/lib`, libepoxy (la usa GTK) cargaría su
  `libGL.so.1`, que no tiene detrás ningún proveedor, y OpenGL de escritorio
  devolvería `NULL`.
- **El puente arranca Xwayland con `-glamor es`** (`cairn-programs/src/sandbox.rs`).
  Con OpenGL de escritorio, libepoxy resolvería `glGetString` en ese mismo
  `libGL` y glamor caería a dibujar por software. Con OpenGL ES lo resuelve en el
  `libGLESv2` de Mesa.

Las apps no notan nada. El GLX de Xwayland toma sus configuraciones de EGL y le
pide las funciones a `eglGetProcAddress`. Cada app dibuja con su propio Mesa,
que en Flatpak es el de su runtime.

## Qué app usa X11

`cairn run` lee los permisos de la app de Flathub:

- **Pide Wayland** (Firefox, Brave, Discord, Obsidian…): abre en Wayland, aunque
  también pida X11. Los navegadores basados en Chromium (Brave, Chrome, Chromium,
  Edge, Vivaldi, Opera) reciben `--ozone-platform-hint=auto`, sin la cual eligen
  X11. Las apps de Electron reciben `ELECTRON_OZONE_PLATFORM_HINT=auto`.
- **Solo pide X11** (Steam, muchos juegos): se arranca el puente con un `DISPLAY`
  propio para esa app.

Un equipo que todavía no tenga `cairn-x11` sigue usando el puente de Nixpkgs.

## Actualización

`cairn-desktop` depende de `cairn-x11`. Por eso un equipo ya instalado lo recibe
con la siguiente actualización del sistema (`pacman -Syu`), sin que su `cairn`
tenga que saber nada nuevo. Las imágenes nuevas lo traen instalado y registrado.

## Construcción

```sh
./scripts/in_builder.sh python3 scripts/build_x11.py sources
./scripts/in_builder.sh python3 scripts/build_x11.py packages   # sysroot y files.json
./scripts/in_builder.sh python3 scripts/package_repo.py build     # paquete firmado
```

- **Fuentes:** `config/x11-sources.json`, con SHA-256 y SHA-512 fijados. Las de
  X.Org llevan además la firma de su mantenedor, comprobada al fijarlas
  (`signatures.txt`). Los crates del puente se verifican con su `Cargo.lock`, y
  sus licencias están en `cargo-sources.lock.json` y `licenses/`.
- **Lista de archivos:** `files.json` guarda los archivos del paquete, con su
  suma y las bibliotecas que enlaza cada programa.

## Prueba

`python3 scripts/testbed_x11.py` arranca el escritorio y comprueba:

- **sin GPU** (dibujo por software):
  - el paquete está instalado y `cairn-desktop` lo pide;
  - `cairn x11` no descarga nada de Nixpkgs;
  - libglvnd no está en `/usr/lib`;
  - un cliente X11 mínimo (`scripts/testbed_x11_probe.c`) se conecta y su ventana
    aparece en el escritorio;
  - `xkbcomp` compila el teclado.
- **con GPU** (virgl):
  - Xwayland usa glamor en la GPU con el Mesa del sistema;
  - el cliente ve GLX 1.4 con 580 configuraciones.
  - Memoria: Xwayland, unos 36 MB; el puente, unos 7 MB.

Resultado en `testbed.json` y `ventana-x11.png`.
