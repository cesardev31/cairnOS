# Instalación de CairnOS

El medio live incluye un asistente gráfico que instala CairnOS en un disco
elegido. El asistente y el servicio de instalación comparten el mismo plan:
la interfaz muestra qué disco se borrará y el servicio rechaza cualquier
petición que no corresponda al disco y al diseño revisados.

Esta validación usa exclusivamente discos virtuales. Instalar en un disco
físico requiere autorización expresa.

## Flujo gráfico

`cairn-onboarding` es un cliente Wayland que se abre en la sesión live cuando
existe `/usr/share/cairnos/installer/manifest.json`. Ocupa toda la pantalla y,
en ese medio, `cairn-session` no inicia el escritorio: no hay dock, isla ni
fondo detrás del asistente (`CAIRN_SHELL=1` permite forzarlo para depurar). El
recorrido tiene nueve pasos:

1. Bienvenida.
2. Idioma y región.
3. Apariencia.
4. Disco de destino.
5. Cuenta.
6. Conexión.
7. Aplicaciones.
8. Privacidad y seguridad.
9. Revisar e instalar.

El diseño sigue las referencias `docs/design/references/setup-dark-*.png`: una
ventana flotante sobre el fondo Lago alpino, una barra lateral con los pasos y
una tarjeta de resumen del paso, y el contenido con encabezado, controles y una
barra inferior con «Atrás» y «Continuar». El asistente solo muestra opciones
que el sistema aplica de verdad: no hay redes Wi-Fi, telemetría ni tienda de
ejemplo. Cada paso se puede previsualizar sin Wayland:

```sh
cairn-onboarding --render-ppm paso.ppm --step 3 [--advanced] [--menu] [--widgets]
```

`--widgets` lista el centro de cada control a 1280x800; son las coordenadas
que usa la prueba de instalación.

El paso de disco lista los discos de bloque detectados en `/sys/class/block` y
bloquea el que usa el propio medio live, los montados, los de solo lectura, los
usados por LVM, RAID o cifrado y los que no tienen sectores lógicos de 512
bytes. Un botón **Actualizar** vuelve a leer la lista.

### Modo sencillo

- Usa el disco completo.
- Crea una partición EFI FAT32 de 512 MiB y una raíz ext4 con el resto.
- Exige al menos 8 GiB para la raíz.
- El resumen indica el espacio que se borrará y que no se conservan
  particiones anteriores.

### Modo avanzado

- Permite elegir EFI de 256, 512 o 1024 MiB.
- Permite fijar la raíz en incrementos de 1 GiB, con un mínimo de 8 GiB, o
  dejar `0` para usar todo el espacio restante.
- Muestra el espacio sin asignar cuando la raíz no ocupa el disco completo.
- No ofrece conservar particiones existentes: la tabla GPT se crea de nuevo.

### Protección antes de escribir

- El resumen exige marcar la confirmación de borrado.
- El servicio entrega un token calculado a partir del disco, los tamaños y las
  posiciones de las particiones.
- Antes de abrir el disco, el servicio vuelve a leer el disco y recalcula el
  plan. Si cambió el disco, el token o la confirmación no coinciden, la
  instalación se rechaza.
- La prueba comprueba que el disco de destino sigue intacto antes de pulsar
  **Instalar CairnOS**.

### Cuenta y preferencias

- El usuario debe empezar por una letra minúscula y usar solo letras, números,
  `_` o `-`; no se admiten `root`, `daemon` ni `nobody`.
- La contraseña necesita al menos 12 caracteres, como máximo 128 bytes y ningún
  carácter de control.
- La contraseña se guarda como hash SHA-512 con sal calculado por `cairn-login` (biblioteca Rust compartida con el inicio de sesión); no se
  escribe en claro en el disco, en los registros ni en la documentación.
- `root` queda bloqueado.
- Las preferencias de tema, acento, movimiento reducido y distribución de
  teclado se guardan en `~/.config/cairn/desktop.conf` de la cuenta instalada.
  `cairn-session` y `cairn-shell` aplican el teclado y el tema al iniciar.
- El asistente usa siempre el tema oscuro de Cairn con superficies opacas: su
  propio aspecto no cambia al elegir tema y no se mezcla con el fondo. La
  apariencia elegida se aplica al escritorio instalado.

Al terminar, el servicio escribe `/etc/cairn/installed` con el UUID de la raíz y
elimina la entrada `org.cairnos.Installer.desktop` del sistema instalado; el
contenido del instalador no forma parte de esa raíz.

## Servicio de instalación

`crates/cairn-installer` contiene el plan independiente de la interfaz y el
servicio que ejecuta el init solo en el medio de instalación. El servicio:

- escucha en `/run/cairn-installer/control.sock` con permisos `0660` y grupo
  `seat`; solo acepta clientes con UID 0 o 1000 mediante `SO_PEERCRED`;
- verifica el manifiesto y el hash SHA-256 de `root.ext4`, del cargador EFI, del
  kernel y del initramfs antes de escribir;
- escribe la tabla GPT primaria y su copia de respaldo con sus sumas CRC;
- copia el sistema a la partición de raíz y vuelve a leer la tabla de
  particiones del kernel;
- crea la EFI FAT32 con etiqueta `CAIRN_EFI`;
- asigna un UUID nuevo a la raíz ext4, ajusta su tamaño y escribe `/etc/fstab`
  por UUID;
- instala GRUB EFI y `cairn.cfg` con la raíz y los parámetros de arranque de esa
  instalación;
- espera a que el kernel publique las dos particiones antes de formatearlas y
  falla con un mensaje claro si no aparecen.

`cairn-init` lee `cairn.rootuuid=` de la línea de comandos del kernel. La raíz
se elige por UUID, no por la posición del disco ni por un valor compilado. El
mismo init arranca la sesión gráfica sin privilegios en el medio live y exige
autenticación en el sistema instalado.

## Construcción del medio

El contenido del instalador sale del sysroot y se empaqueta con manifiesto.
El medio se reconstruyó de punta a punta desde el anfitrión con:

```sh
make installer-media
```

La receta encadena el kernel, el initramfs, la pila gráfica, el compositor y las
herramientas del instalador antes de empaquetar el medio. Cada paso se ejecuta
dentro del contenedor del constructor. Si el sysroot y la pila gráfica ya
existen, los mismos pasos se pueden lanzar por separado:

```sh
./scripts/in_builder.sh python3 scripts/build_compositor.py
./scripts/in_builder.sh python3 scripts/build_install_media.py
```

`build_install_media.py` crea `images/cairn-live.ext4`: la raíz de CairnOS
con la marca del medio (`/usr/share/cairnos/installer/manifest.json`), encogida
con `resize2fs -M`. Es a la vez la sesión live y lo que se instala: con
`cairn.live=1` el init la monta en solo lectura con una capa en memoria
(overlayfs) y deja la partición en `/mnt/live/lower`. El instalador lee
`cairn.livehash=` y `cairn.livebytes=` de la línea del kernel, verifica la
partición con esa suma, la copia bloque a bloque al disco destino y borra la
marca del medio en el sistema instalado. La suma y el tamaño quedan en
[payload.json](payload.json). También copia las licencias y los manifiestos de
las herramientas.

El kernel incluye FAT32, VFAT y las tablas NLS necesarias para montar la EFI.
Las herramientas del instalador se compilan desde fuentes verificadas:

| Herramienta | Versión | Uso | Evidencia |
| --- | --- | --- | --- |
| e2fsprogs | 1.47.3 | `resize2fs`, `tune2fs` | `tools-sources.lock.json`, `licenses/e2fsprogs/` |
| dosfstools | 4.2 | `mkfs.fat` | `fat-tools-sources.lock.json`, `licenses/dosfstools/` |

Los hashes SHA-256 y la procedencia quedan en los manifiestos; las licencias se
copian a `docs/install/licenses/` y al medio.

## Prueba reproducible

```sh
make test-installation
```

La prueba instala primero en modo sencillo y después en modo avanzado. Cada
modo:

1. arranca el medio live en una VM con KVM o HVF;
2. recorre el asistente con teclado y ratón mediante QMP;
3. comprueba que el disco no cambia antes de confirmar;
4. instala y espera el apagado limpio;
5. arranca el disco instalado por UEFI, sin `-kernel`, `-initrd` ni `-append`,
   y sin el medio original;
6. inicia sesión con la cuenta creada, ejecuta el escritorio y apaga el sistema.

La prueba escribe `installation.json` y las capturas y registros de cada modo
en este directorio. Las imágenes de trabajo quedan en
`build/installer/testbed/`; la instalación sencilla se copia a
`images/cairn-installed.img`. La contraseña aleatoria se guarda solo en
`build/secrets/installation-<modo>.json`, que Git ignora.

Para arrancar el disco instalado a mano:

```sh
make run-installed
```

Para instalar a mano, como un usuario nuevo, sobre un disco vacío:

```sh
python3 scripts/run_installer.py --fullscreen
python3 scripts/run_installed.py --image images/cairn-manual.img --fullscreen
```

## Resultados

Validación del 14 de diciembre de 2026 en Linux con KVM, 4096 MiB y cuatro
vCPU. `scripts/testbed_install.py` pasó los dos modos con 20 comprobaciones
cada uno:

| Modo | EFI | Raíz | Resultado |
| --- | --- | --- | --- |
| Sencillo | 512 MiB | resto del disco | 20/20 |
| Avanzado | 1024 MiB | 8 GiB | 20/20 |

Cada instalación recibe un UUID nuevo. `installation.json` conserva los UUID
de la ejecución registrada.

Comprobaciones incluidas:

- el disco no cambia antes de la confirmación; el servicio exige que la
  confirmación coincida con el token del plan;
- las sumas CRC de la GPT primaria, la tabla y la GPT de respaldo coinciden;
- el sistema de archivos de la raíz ocupa exactamente su partición;
- la raíz arranca por UEFI desde el disco instalado y el UUID del kernel
  coincide con el escrito en `/etc/cairn/installed`;
- el medio de instalación no está presente en el arranque instalado;
- la cuenta nueva inicia sesión, las preferencias persisten y el escritorio se
  presenta;
- el apagado deja la raíz en solo lectura.

Evidencias:

- `installation.json`: resultado y comprobaciones de ambos modos.
- `simple-installer.log`, `advanced-installer.log`: recorrido y progreso.
- `simple-installed-uefi.log`, `advanced-installed-uefi.log`: arranque UEFI,
  inicio de sesión, escritorio y apagado.
- `simple-welcome.png`, `simple-disk.png`, `simple-review.png`,
  `simple-complete.png` y sus equivalentes `advanced-*.png`: capturas del
  asistente.
- `payload.json`, `payload-build.log`: manifiesto y empaquetado del sistema.
- `tools-sources.lock.json`, `fat-tools-sources.lock.json`,
  `tools-build.log`, `fat-tools-build.log`: procedencia y compilación de las
  herramientas.
- `unit-tests.log`: pruebas unitarias de los componentes.

Pruebas unitarias:

```sh
cargo test -p cairn-compositor -p cairn-installer -p cairn-shell \
  --features cairn-shell/wayland-layer-shell
```

Pasaron 49 pruebas: 8 del compositor, 3 del plan de instalación y 38 del shell.

## Número de archivos

ext4 fija los inodos al crear la raíz y el instalador hereda la proporción al ampliarla. La raíz se crea con uno por cada 16 KiB (`BYTES_PER_INODE` en `scripts/root_image.py`): 1,5 millones en 24 GiB. La proporción anterior daba unos 129 000 y se agotaba con pocos programas de Nixpkgs, con 20 GiB libres.

Un disco de prueba ya instalado se rehace, apagado, con `python3 scripts/testbed_recreate_root.py --image ORIGINAL --output NUEVO`. El original solo se lee; se comparan metadatos y contenido de todos los archivos. Resultado en `recreate-root.json`.

Un disco instalado antes de que existiera un componente del sistema (sonido, portales…) se pone al día, apagado, con `python3 scripts/testbed_sync_system.py --image DISCO` y después `python3 scripts/testbed_update_disk.py --image DISCO`. Copia todo `/usr`; de `/etc` añade solo lo que falta, sin tocar cuentas, contraseñas ni `/home`. Comprobado con una copia de un disco sin sonido: arranca, entra con su cuenta y el centro de control muestra volumen y micrófono.

El medio de instalación hay que reconstruirlo para que herede la proporción nueva; la ampliación se comprobó sobre la imagen raíz, sin repetir `make test-installation`.

## Límites conocidos

- Solo se probaron discos virtuales. La instalación física no está autorizada
  ni validada.
- La instalación borra el disco completo y no conserva particiones existentes.
- No hay cifrado, Secure Boot ni partición de intercambio.
- La selección de Wi-Fi desde el asistente todavía no está disponible; la
  instalación funciona sin conexión.
- El medio live se arranca en la prueba con kernel e initramfs externos; el
  disco instalado se arranca por UEFI con su propio cargador. Falta probar el
  medio live por UEFI en hardware real.
- La cuenta de prueba y su contraseña existen solo en archivos privados
  ignorados por Git y se sobrescriben al repetir la prueba.
