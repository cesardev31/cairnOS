# Gráficos, entrada y sesión Wayland

El compositor usa Smithay 0.7 y un espacio de ventanas `xdg-shell`. Los backends comparten el renderizado GLES/Glow y la entrada del seat. El destino es un PC UEFI; las decisiones de dispositivos virtuales permanecen en el banco de pruebas.

## Presentación

- `backend/winit.rs`: ventana anidada con tamaño solicitado, despacho de clientes antes de renderizar, comprobación de errores de bind/render/submit y salida limpia. Identifica GL_RENDERER, GL_VENDOR y GL_VERSION.
- `backend/drm.rs`: GPU primaria del seat, conectores conectados, modo preferido y CRTC compatible; buffers GBM de scanout, sincronización, page flips y reciclado de buffers tras VBlank. Vuelve a explorar esa GPU al recibir hotplug o reactivar la sesión, y compone cada pantalla por separado (ver «Varias pantallas» en `docs/desktop/README.md`).
- `backend/render.rs`: dibuja ventanas, cursor del cliente con hotspot, ocultación y cursor de reserva. Los errores de renderizado se propagan; no se notifican cuadros exitosos tras un fallo.
- `wayland/input.rs`: teclado XKB, ratón relativo/absoluto, botones y ejes. El hit test incluye subsuperficies y sus coordenadas. Super+Tab cambia el foco y Super+Q termina la sesión. En DRM, Ctrl+Alt+F1..F12 solicita el cambio de VT mediante libseat.

`--frames N` limita la ejecución a N submits anidados o page flips DRM confirmados. Sin el argumento la sesión continúa hasta cerrarla.

Las métricas JSONL separan `winit`/`drm` (tiempo de renderizado y submit) de `winit-interval`/`drm-interval` (intervalos entre submits o page flips). Solo estos últimos describen la cadencia observada. El contador por encima de 16.667 ms es una comparación estricta con el presupuesto, no una medida de cuadros perdidos en el kernel. Los percentiles no certifican por sí solos 60 FPS ni una sesión de escritorio completa.

## Construcción desde fuentes

`config/graphics-sources.json` fija versiones y hashes; `sources.lock.json` y `licenses/` conservan la verificación y las licencias. Incluye zlib, libffi, eudev, expat, libelf, libdrm, Wayland, protocolos, xkeyboard-config, libxkbcommon, mtdev, libevdev, libinput, seatd, FreeType, HarfBuzz, Fontconfig, Mesa y las fuentes del contrato visual. gperf es una herramienta compilada para el builder y no se instala en el invitado.

Mesa incluye `iris`, `radeonsi` con ACO, `virgl` y `softpipe`. La imagen no enlaza LLVM; el builder sí necesita LLVM/Clang, SPIRV-Tools y SPIRV-LLVM-Translator para compilar los generadores mesa_clc y vtn_bindgen2 desde la misma fuente verificada de Mesa. Esas herramientas permanecen en build/graphics/native y nunca se copian al invitado. `softpipe` permite comprobar funcionalidad sin aceleración; nunca se presenta como resultado acelerado. Se deshabilita la biblioteca legacy libdrm_intel, que no es necesaria para iris; se conservan libdrm y amdgpu.

El contenedor de herramientas usa Debian trixie x86_64 fijado por digest, LLVM 19 y versiones fijadas de Meson y sus dependencias Python. Linux nativo puede usar sus herramientas equivalentes; los registros identifican las versiones efectivas.

El runtime C++ se construye desde el mismo GCC firmado del bootstrap. `build_compositor.py` usa exclusivamente el sysroot para enlazar los binarios de destino, reconstruye Rust std desde rust-src verificado y comprueba dependencias ELF. Usa el compilador estable fijado y la opción experimental Cargo build-std mediante RUSTC_BOOTSTRAP; no se copian las bibliotecas Rust del anfitrión al sistema. Cargo valida los archivos de crates contra Cargo.lock; `cargo-sources.lock.json` y `licenses/cargo/` registran las dependencias gráficas.

En Linux nativo, tras preparar las herramientas Meson/Ninja/Python del builder:

```sh
make IN_BUILDER=1 graphics-system
```

En macOS Intel, o usando el contenedor Linux desde Linux:

```sh
make graphics-system
```

Las recetas conservan el target Cargo compartido y el presupuesto de 40 GiB. El resultado es `images/cairn-graphics.ext4`; una imagen existente se preserva. La construcción desde un árbol limpio requiere red para las fuentes verificadas. Las imágenes y cachés no se versionan.

udev y seatd son unidades opcionales de `cairn-init`: se activan cuando sus programas están instalados. El primero enumera dispositivos y espera al coldplug; el segundo facilita los descriptores del seat al grupo `seat`. La cuenta `cairn` pertenece a `seat` y `render`, tiene un directorio `/run/user/1000` de modo 0700 (dentro de `/run/user`, 0755) y lanza `cairn-session` sin root. No se otorga acceso general del usuario a los nodos de entrada. Los permisos del servicio están declarados en la tabla de unidades.

udev requiere `CONFIG_INOTIFY_USER`, `CAP_NET_ADMIN` para repartir eventos netlink a sus workers y escritura en `/sys` para `udevadm trigger`. `/sys` sigue siendo de solo lectura para todo el sistema: el init lo monta y aplica un remontaje bind de solo lectura, y solo la unidad `devices` recibe un espacio de montaje propio donde ese montaje es escribible. La prueba de seguridad base sigue exigiendo `/sys` ro.

Al cambiar de VT, seatd retira el maestro DRM antes de que el compositor reciba la pausa de sesión. Un page flip en ese intervalo falla con `EACCES`; el backend DRM lo trata como pérdida de maestro (no fatal) y reconstruye la salida al reactivar. Si el compositor terminara en ese intervalo, seatd 0.9.3 aborta en `vt_close(-1)` y el init lo reinicia; con el manejo anterior ese caso no se produce en las pruebas.

## Pruebas

```sh
# Prueba anidada con cliente propio y aceleración identificada
make test-graphics
# Añadir inyección XTest sobre una ventana X11/Xwayland y verificar la recepción
python3 scripts/test_graphics.py --input --egl-client
# Presentación DRM, entrada QMP y captura de píxeles dentro de la imagen
make test-graphics-image
```

`cairn-wayland-check` crea una ventana SHM con patrón conocido y dos buffers inmutables alternados que reemplaza al cambiar de tamaño, atiende configure/ping, registra entrada y termina tras 600 callbacks. La prueba anidada exige además liberación de buffers, salida limpia del compositor y renderer identificado como no software. XTest restaura el foco y la posición del puntero del anfitrión. Las pruebas anidadas usan bibliotecas del anfitrión y son pruebas de desarrollo, independientes de las del sysroot.

El banco de pruebas usa una copia temporal del disco, contraseña efímera, KVM en Linux o HVF en macOS y 4096 MiB. Arranca la imagen dos veces:

- `accelerated`: virtio-gpu con virgl (Linux). Exige renderer no software, 600 callbacks del cliente, métricas de page flip, teclado y ratón por QMP, pausa y reactivación por Ctrl+Alt+F2/F1, salida limpia y registro completo. En macOS permite comprobar funcionalidad con softpipe.
- `scanout`: virtio-gpu 2D. QEMU no puede capturar un scanout GL con `egl-headless`, así que la visibilidad del patrón del cliente en pantalla se comprueba aquí, con Mesa en softpipe. Esta pasada usa 300 callbacks y 900 cuadros del compositor para comprobar píxeles, incluido el menú del fondo, sin repetir la medición acelerada. No se cuenta como aceleración. Nunca usa TCG, modifica particiones físicas ni escribe sobre la raíz persistente original.

Los resultados anidados están en `nested-validation.json`, `nested-build.log`, `nested-session.log`, `nested-client.log` y `nested-frames.jsonl`. La compilación Linux con ambas features se registra en `linux-check.log`. Los resultados de la imagen corresponden a `drm-testbed.json`, `drm-testbed-accelerated.log`, `drm-testbed-scanout.log` y `drm-screen.png` cuando se ejecuta esa prueba; los fallos se conservan como fallos.

La validación directa en PC requiere una sesión TTY libre y acceso al seat: ejecutar `cairn-session`, conectar el cliente y guardar el renderer y los intervalos de page flip. No sustituir esa prueba por la anidada o por virgl. El único equipo disponible en esta sesión tiene Intel Iris Xe; no hay un equipo AMD disponible y no se declara validación física AMD.

## Cuadros sin daño

En DRM el compositor solo presenta un búfer cuando el rastreador de daño detecta cambios. Si la escena no cambió, no hay page flip ni se repite la composición hasta que pase el intervalo del modo. Los clientes siguen recibiendo sus avisos de cuadro a ese ritmo, y esos cuadros cuentan para `--frames` y para las capturas. Al salir se registra `{"backend":"drm-idle","frames":…,"idle_frames":…}`.

`make test-graphics-image` exige `idle_frames_skipped`. La prueba actual mantiene al cliente dibujando, redimensiona ventanas y abre aplicaciones y menús: su porcentaje de cuadros sin daño no representa el escritorio en reposo. El contador de cada ejecución y sus tiempos quedan en `drm-testbed-accelerated.log`; las medidas de reposo deben hacerse con una escena sin clientes animados.

## Comprobación del redimensionado y menús

El cliente adapta su buffer al tamaño de `xdg_toplevel.configure` y mantiene
un solo callback de cuadro pendiente, incluso si recibe varios configure entre
cuadros. La prueba exige tanto el tamaño observado por el compositor como el
buffer de 700 px del cliente (`window_resized`). Antes el cliente ignoraba el
tamaño y añadía callbacks por cada configure, terminando prematuramente.

La entrada inyectada comprueba los menús de Brave y Thunar, los menús del fondo
y del dock, cierre con clic fuera y Escape, y arranque de Terminal desde el
menú del dock. Detalles y captura en `docs/desktop/README.md` y
`docs/desktop/context-menu.png`. Las capturas QMP solo se solicitan en scanout
2D: `egl-headless` no permite capturar el scanout GL acelerado.
