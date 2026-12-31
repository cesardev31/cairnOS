# Actualización del arranque con recuperación

El kernel, el initramfs y el cargador UEFI se actualizan con pacman como cualquier otro paquete del repositorio `[cairn]`. Si la versión nueva no llega a arrancar, el sistema vuelve solo a la anterior, sin intervención y sin medios externos.

## Piezas

| Pieza | Qué hace |
| --- | --- |
| `cairn-kernel` | Kernel e initramfs versionados en `/usr/lib/cairn/boot` (`kernel-release` da el nombre de la versión). Su `pkgrel` es el número de compilación de `config/boot/kernel-package.json`: `package_repo.py` lo sube solo cuando cambia la suma del kernel y el initramfs, que se construyen de forma reproducible, y cada compilación es una entrada de arranque propia (`7.3.8-cairn`, `7.3.8-cairn-2`…), de modo que la anterior queda de respaldo. Así un cambio en `cairn-init` llega por pacman. |
| `cairn-bootloader` | GRUB 2.14 UEFI (`BOOTX64.EFI`) construido desde fuentes verificadas. Su `grub.cfg` interno (`config/boot/loader.cfg`) solo carga la configuración de la ESP de la que salió; si no está ahí, la busca en los demás discos. |
| `cairn-boot` | Herramienta en Rust (`crates/cairn-boot`, binario estático), plantilla `cairn.cfg.in` y hook de pacman. |
| Hook `cairn-boot.hook` | Tras instalar o actualizar `cairn-kernel` o `cairn-bootloader` ejecuta `cairn-boot sync`. |
| Servicio `bootstatus` | El init ejecuta `cairn-boot mark-good` una sola vez cuando el arranque llega a los servicios. |

`root_image.py` instala los cuatro paquetes con pacman (como pacstrap), así que quedan registrados en `/var/lib/pacman/local` y se actualizan desde el repositorio. El instalador escribe la ESP con `cairn-boot sync`, y `build_boot.py efi` usa la misma herramienta para las ESP del banco de pruebas.

## Cómo funciona

La ESP guarda dos versiones del arranque:

```
EFI/BOOT/BOOTX64.EFI      cargador actual
EFI/BOOT/BOOTOLD.EFI      cargador anterior (tras actualizar el cargador)
EFI/BOOT/cairn.cfg        configuración generada desde cairn.cfg.in
EFI/BOOT/grubenv          estado (bloque de entorno de GRUB, 1024 bytes)
cairn/kernel-<versión>    current y previous
cairn/initramfs-<versión>
```

- La ESP se busca por el UUID de la FAT (`cairn.espuuid=` en la línea de órdenes del kernel o `/boot/efi` en `/etc/fstab`) y la raíz por `cairn.rootuuid=`. Nunca por la posición del disco.
- `cairn-boot sync` copia el kernel y el initramfs nuevos con escritura atómica (archivo temporal, `fsync` y renombrado), deja la nueva versión como `current` y conserva como `previous` la última versión que **arrancó bien** (`cairn_good`). Una versión instalada que nunca llegó a arrancar no desplaza a la buena. Borra las versiones que ya no son ni `current` ni `previous`.
- GRUB guarda el estado **antes** de cargar el kernel. Un corte de corriente o un cuelgue cuenta como intento fallido:

| `cairn_state` al arrancar | Entrada | Estado que guarda |
| --- | --- | --- |
| `current` | current | `second` |
| `second` | current | `previous` |
| `previous` | previous | `previous2` |
| `previous2` | previous | `rescue` |
| `rescue` | consola de recuperación | — |
| `stable` | la versión de `cairn_good` | — |

- `cairn-boot mark-good` lee `cairn.entry=` de la línea de órdenes, comprueba que es `current` o `previous` y deja `cairn_state=stable` y `cairn_good=<entrada>`.
- `cairn-boot status` muestra el estado sin cambiar nada.
- Cada proceso monta la ESP en su propio directorio (`/run/cairn/esp-<pid>`), así que el hook de pacman y `mark-good` no se desmontan la ESP el uno al otro.

## Pruebas

```sh
cargo test -p cairn-boot       # grubenv, UUID FAT y selección de current/previous
make test-updates
```

`cargo test -p cairn-boot` incluye el caso de instalar 3.0 sobre una 2.0 que nunca arrancó: `previous` sigue siendo 1.0.

`scripts/testbed_updates.py` construye un `cairn-kernel` 7.4.0 firmado cuyo initramfs es un gzip válido pero cuyo `/init` nunca llega a los servicios (`tests/packages/cairn-kernel-broken`). Lo publica en un repositorio de prueba dentro de una copia de la raíz y arranca por UEFI (OVMF) con una ESP FAT real. Los arranques son cuatro:

1. **instalación**: arranca 7.3.8 y `mark-good` deja `stable`. `tests/guest/updates-root.sh` espera ese registro, ejecuta `pacman -Syyu` y el hook deja `current=7.4.0-cairn`, `previous=7.3.8-cairn`, `state=current`.
2. **intento-1**: GRUB arranca 7.4.0 y guarda `second`. El init roto imprime `CAIRN_BROKEN_INIT` y la VM se corta, igual que un corte de corriente.
3. **intento-2**: otra vez 7.4.0; GRUB guarda `previous`.
4. **vuelta atrás**: GRUB arranca 7.3.8 (`cairn.entry=7.3.8-cairn`), `mark-good` deja `stable` con `good=7.3.8-cairn`, el selftest comprueba que la versión instalada sigue siendo 7.4.0 pero la que corre es la anterior, y el apagado es limpio.

Resultado del 15 de diciembre de 2026: las 11 comprobaciones pasaron. Las evidencias están en [testbed.json](testbed.json), con el `grubenv` antes y después de cada arranque, y en [testbed.log](testbed.log), con las transcripciones. También volvieron a pasar `make test-base` (directo y UEFI con la ESP generada por `cairn-boot`), `make test-boot` y `make test-packages`.

## Actualizar desde el propio sistema

El repositorio firmado `[cairn]` se publica como la release
[`cairn-x86_64`](https://github.com/cesardev31/cairnOS/releases/tag/cairn-x86_64)
del proyecto, y `/etc/pacman.d/mirrorlist` apunta ahí. GitHub solo sirve los
archivos: pacman exige la firma de la base de datos y de cada paquete con la
clave de `cairn-keyring`, así que una base alterada o un paquete de otra clave
se rechazan.

| Pieza | Qué hace |
| --- | --- |
| `cairn-desktop` | Paquete con el compositor, el shell, Ajustes, las apps propias, el asistente, el portal, `cairn-wifi` y `cairn`. Su versión es la fecha de compilación (`AAAA.MM.DD.HHMM`, UTC), así que cada construcción nueva es una actualización. La imagen lo instala con pacman, como el resto de la base. |
| `cairn system --check` | Mira si hay versión nueva sin pedir permisos: baja `cairn.db` y su firma del primer servidor de la `mirrorlist`, comprueba la firma con `gpgv` y la clave de `cairn-keyring` y compara cada paquete con el instalado (`vercmp`). |
| `cairn system` | Actualiza CairnOS sin tocar los programas de la persona (`cairn update`): pide la contraseña con `sudo` y ejecuta `cairn __system-update`, que lanza `pacman -Syu`, sigue su salida y dice al final si basta con volver a entrar o hace falta reiniciar (si cambió `cairn-kernel`, `cairn-boot` o `cairn-bootloader`). |
| Ajustes → Privacidad y seguridad | La tarjeta **Actualizaciones** mira sola, al abrirla, si hay versión nueva. **Actualizar** pide la contraseña de administrador en la propia ventana (Intro acepta, Esc cancela; una equivocada se vuelve a pedir), enseña el paso y la barra de descarga, y al terminar el escritorio ya es el nuevo, sin cerrar sesión. Solo si cambió el núcleo avisa de que se usará al reiniciar y ofrece **Reiniciar ahora**. No abre la Terminal. |
| Sesión live del USB | No se actualiza: la raíz es de solo lectura con los cambios en RAM, que se pierden al apagar. `cairn system` lo dice sin pedir contraseña y Ajustes lo explica en lugar del botón. |
| `scripts/publish_repo.py` | Sube a la release la base de datos, los paquetes y sus firmas, y borra los paquetes que ya no están en la base. |

Para publicar una versión nueva:

```sh
./scripts/in_builder.sh python3 scripts/build_compositor.py   # o lo que cambie
./scripts/in_builder.sh python3 scripts/package_repo.py build
python3 scripts/publish_repo.py
```

No hace falta cerrar sesión. Cuando cambia `/usr/bin/cairn-shell`, `cairn`
termina el shell de la cuenta (fondo, dock, barra) y `cairn-session` lo vuelve a
abrir con el programa nuevo; el compositor sigue, y con él todas las ventanas.
Las apps abiertas usan su versión nueva al volver a abrirlas; el compositor, la
próxima vez que se entre, y la pantalla de inicio, la próxima vez que aparezca.
El kernel nuevo se usa al reiniciar, con la vuelta atrás de arriba si no
arranca.

Ajustes habla con `cairn` como la Tienda: con `CAIRN_STORE=1`, `cairn` escribe
líneas `@paso buscar|comprobar|descargar|instalar|terminar`, `@descarga hecho
total`, `@clave` / `@clave-mal` cuando `sudo` pide la contraseña y `@listo
escritorio|reiniciar|nada`; `--check` responde `@nueva NOMBRE INSTALADA NUEVA`,
`@al-dia` o `@en-vivo`. La contraseña viaja por la entrada de `cairn` hasta la
terminal de `sudo`, que es quien la comprueba; Ajustes la borra de la memoria al
enviarla.

`scripts/testbed_system_update.py` arranca la imagen con red y la `mirrorlist`
de serie, con `cairn` y `cairn-settings` recién compilados. Descarga la base
publicada y comprueba que una base alterada se rechaza; `cairn system --check`
encuentra la versión nueva sin contraseña; Ajustes la encuentra solo, pide la
contraseña en la ventana, rechaza una equivocada, actualiza `cairn-desktop` con
pasos y barra de descarga y recarga el escritorio sin cerrar sesión: el shell
es otro proceso, el compositor es el mismo y Ajustes sigue abierto. Después
arranca la misma imagen como sesión live (`cairn.live=1`) y comprueba que ni
`cairn system` ni Ajustes intentan actualizar. Resultado del 17 de diciembre de
2026: 22 de 22 comprobaciones, en [system-update.json](system-update.json) y
[system-update.log](system-update.log), con capturas: versión nueva
([ajustes-version-nueva.png](ajustes-version-nueva.png)), contraseña
([ajustes-contrasena.png](ajustes-contrasena.png),
[ajustes-contrasena-mal.png](ajustes-contrasena-mal.png)), avance
([ajustes-actualizando.png](ajustes-actualizando.png)), final
([escritorio-recargado.png](escritorio-recargado.png)) y sesión live
([ajustes-sesion-live.png](ajustes-sesion-live.png)).

## El sistema avisa solo de las versiones nuevas

Nadie tiene que entrar a Ajustes a mirar.

| Pieza | Qué hace |
| --- | --- |
| Servicio `updates` del init | Ejecuta `cairn system --watch` como root sin capacidades. Al minuto de arrancar (la red tarda) baja `cairn.db`, comprueba su firma igual que `--check` y lo compara con lo instalado; después repite cada 6 horas (cada 15 minutos si no hubo red) y vuelve a comparar en cuanto cambia `/var/lib/pacman/local` (tras actualizar). En la sesión live no hace nada. |
| `/run/cairn-updates` | Lo que vio, legible por todos: `checked <segundos>` y una línea `nueva <paquete> <instalada> <nueva>` por paquete. Tras actualizar con `cairn __system-update` se vacía. |
| Barra superior | Si hay algo nuevo aparece un icono de descarga con un punto a la izquierda de la bandeja, y la isla dice una vez «Hay una versión nueva de CairnOS». Al pulsarlo se abre Ajustes → Actualizaciones. |
| Ajustes → Actualizaciones | Al abrirse lee ese archivo y enseña directamente «Hay una versión nueva» o «Al día», sin volver a consultar. |

`scripts/testbed_clipboard.py` comprueba que el servicio arranca con el equipo y
escribe `/run/cairn-updates` tras consultar la release publicada, que el aviso
aparece en la barra al haber una versión nueva
([aviso-actualizacion.png](../desktop/clipboard/aviso-actualizacion.png)) y que
al pulsarlo se abre Ajustes en Actualizaciones
([ajustes-actualizaciones.png](../desktop/clipboard/ajustes-actualizaciones.png)).

## Equipos instalados: el parche llega por pacman

Un equipo instalado con una versión anterior recibe Bluetooth, las teclas Fn,
varias pantallas, el portapapeles y el aviso de actualizaciones sin
reinstalar: Ajustes → Actualizaciones → **Actualizar**, contraseña y
**Reiniciar** (el núcleo y el init son nuevos). `cairn-desktop` depende del
paquete nuevo `cairn-bluetooth`, así que el `cairn` viejo, que solo ejecuta
`pacman -Syu`, lo instala sin saber que existe.

`scripts/testbed_update_from_published.py` lo reproduce: baja la imagen a los
paquetes de la release (sin `cairn-bluetooth`, sin usuario `messagebus` y con
`/var/run` como carpeta, como los equipos ya instalados), sirve el repositorio
recién construido por HTTP desde el anfitrión y actualiza con el `cairn` de ese
paquete viejo. Resultado en
[update-from-published.json](update-from-published.json) y
[update-from-published.log](update-from-published.log).

## Límites

- La recuperación del cargador depende de él mismo. `BOOTOLD.EFI` aparece como entrada del menú, pero si el `BOOTX64.EFI` nuevo no llega a leer `cairn.cfg`, el firmware no tiene otra entrada a la que pasar. Para cubrirlo hace falta registrar una segunda entrada UEFI (`efibootmgr`), que aún no se construye.
- El arranque se considera correcto cuando llega a los servicios del init, no cuando se abre la sesión gráfica. Un fallo posterior (compositor, por ejemplo) no provoca la vuelta atrás.
- Tras volver a `previous`, la versión rota sigue instalada para pacman. La siguiente actualización la reemplaza; mientras tanto el sistema arranca la buena (`state=stable`).
- No hay instantáneas de la raíz: si un paquete de usuario rompe el sistema, se revierte con `pacman -U` desde la caché (ver `docs/packages/`), no desde el cargador.
- Probado con discos virtuales y OVMF; falta repetirlo en el equipo físico.
- El resto de la base (bibliotecas, Mesa, utilidades) aún va dentro de la imagen y no como paquetes: se actualiza con una imagen nueva, no con pacman.

## Paquetes nuevos con el cliente viejo

Quien actualiza es el `cairn` que ya está en el equipo, no el que trae el paquete
nuevo. Un paquete no puede contar con opciones que el cliente instalado no pasa a
pacman, como `--overwrite` para un archivo que antes no era de ningún paquete:
pacman aborta con `conflicting files`.

Así pasó con `/usr/bin/cairn-session`. En los equipos instalados era un script sin
dueño. Ahora:

- la sesión va en `/usr/lib/cairn/cairn-session`, dentro de `cairn-desktop`;
- el script de instalación del paquete (`cairn-desktop.install`) cambia
  `/usr/bin/cairn-session` por un enlace a ella, de golpe;
- en las imágenes nuevas el enlace ya viene hecho.

`python3 scripts/testbed_system_update.py --cliente-de-la-imagen` actualiza con el
`cairn` de la imagen, sin inyectar uno nuevo. Resultado en
`image-client-update.json`. Con `CAIRN_TEST_MIRROR=http://10.0.2.2:PUERTO` usa un
repositorio local servido desde el anfitrión, para probar antes de publicar; la
firma se comprueba igual.


## El abridor de enlaces también se actualiza

`cairn-desktop` incluye `config/base/usr/bin/xdg-open` como
`/usr/lib/cairn/xdg-open`. Su hook cambia la entrada antigua sin dueño en
`/usr/bin/xdg-open` por un enlace, igual que hace con la sesión y el login.
Así la corrección que usa `cairn run` para abrir el navegador llega también a
los equipos instalados y evita un conflicto de archivos con clientes antiguos.
El empaquetador no pasa ese script por `strip` y lo tiene en cuenta al calcular
la versión del paquete.

`python3 scripts/test_package_desktop.py` comprueba el contenido y permisos del
tar y simula instalar y actualizar sobre una entrada antigua. Las dos pruebas
pasan; registro en `desktop-opener-tests.log` y resultado en
`desktop-opener-results.json`. Esta prueba no publica una release ni sustituye
la construcción y firma con el sysroot y la clave original.


## Publicación desde el equipo instalado

El 18 de diciembre se recuperó el builder de
`/mnt/cachyos/home/cesar/orca/workspaces/cairnOS/rudd`, con el disco ext4 de
CachyOS montado `ro,noload`. Se copiaron al checkout actual el sysroot, el
toolchain, las fuentes descargadas, la caché Cargo y la clave original dentro de
`build/` (ignorado por Git). La huella coincidió con el keyring instalado.

El compilador cruzado recuperado necesitó sus bibliotecas nativas auxiliares
(`libisl`, GMP, MPFR, MPC y las de readelf) en `build/host-libs`; son herramientas
del builder y no entraron en los paquetes. Rust 1.100.1 y rust-src se leyeron del
disco de CachyOS y `build_compositor.py` volvió a verificar hashes, licencias y
el enlace contra el sysroot. Los scripts portables de makepkg/repo-add 7.1.0 se
reutilizaron con `MAKEPKG_LIBRARY` apuntando al directorio recuperado; `PACMAN`
apuntó al pacman de CairnOS y fakeroot se preparó solo como herramienta del
builder. No se cambió el sistema de archivos de CachyOS.

Se reconstruyó solamente `cairn-desktop`; los demás paquetes conservaron sus
bytes y firmas. La publicación `2026.12.18.1745-1` se verificó descargándola otra
vez de GitHub, comprobando firmas y hashes, y ejecutando `cairn system --check`.
Comandos y resultado: `desktop-release-*.log` y `desktop-release.json`.
El usuario instaló la actualización y volvió a abrir la sesión. El autodiagnóstico
portable del paquete es sintético; no equivale a una prueba completa del escritorio.


## Publicación de `2026.12.22.1648-3`

Lleva el servidor X11 único por sesión, la identidad de ventanas con el mismo
título y el `.pacnew` de los ajustes de Archivos. Se compiló `main` en un clon
dentro de `build/` con copias del sysroot, el toolchain y las descargas del
builder; `libatomic` y Noto Emoji salieron del paquete publicado, con la firma
comprobada (la primera coincide con `docs/toolchain/libatomic.json` y la segunda
con `config/graphics-sources.json`). Solo se reconstruyó `cairn-desktop`: los
demás paquetes conservan sus bytes y firmas.

Tres cosas a tener en cuenta al repetirlo en otra carpeta:

- la clave se monta en solo lectura en el contenedor y se copia a su `/tmp`: en
  rutas largas no cabe el socket de `gpg-agent`, la clave no se ve y
  `package_repo.py` crearía otra, que los equipos instalados rechazan;
- `build/package-manager/native` lleva rutas absolutas: no se copia, se compila
  con `build_package_manager.py tools` antes de empaquetar;
- se sube primero el paquete, después `cairn.db` y su firma, y al final se borra
  el paquete anterior, para que la base nunca apunte a un archivo que no está.

Antes de publicar, una máquina de prueba pasó de `2026.12.22.0143-3` a esta
versión, abrió el escritorio, la calculadora y dos terminales. Después, el cliente
antiguo de la imagen la instaló desde GitHub. Resultados en
`shared-x11-desktop.json`, `shared-x11-desktop-check.log` e
`image-client-update.json`. Falta validarla en el equipo físico.

## Publicación de `2026.12.22.1800-3`

Incluye la barra de pestañas de la Terminal debajo de la cabecera: aparece con
la segunda pestaña, reparte el ancho disponible sin botón «+» y desaparece al
quedar una sola. También lleva Ctrl+V para pegar imágenes desde los programas
de terminal y los atajos de pestañas en equipos con la configuración antigua.
Cuando el sistema ya tiene el pipe de pestañas, lo hereda sin duplicarlo: la
validación previa detectó un fallo de foot al leerlo dos veces y se corrigió
antes de publicar.

Se construyó con Rust std desde fuentes verificadas, el toolchain cruzado y el
sysroot. Solo cambió `cairn-desktop`; los demás paquetes conservan bytes y firmas.
Pasaron tres pruebas de Terminal y la comprobación del paquete final: metadatos,
setuid del comprobador de contraseña, autodiagnóstico portable del compositor,
ausencia de rutas de bibliotecas incrustadas y configuración de foot tanto con
el archivo antiguo como con el atajo ya instalado. Las dos configuraciones se
probaron con el binario empaquetado; la antigua se montó en un entorno aislado
sin modificar `/etc` del equipo.

Se subieron primero el paquete y su firma; tras descargarlos y verificarlos,
la base firmada. Una segunda descarga confirmó hashes y firmas antes de retirar
el escritorio anterior de la release. El cliente instalado detecta
`2026.12.22.1711-3 → 2026.12.22.1800-3`. Resultado y límites en
[terminal-tabs-release.json](terminal-tabs-release.json), con registros
[del paquete](terminal-tabs-package.log), [de validación](terminal-tabs-validation.log),
[de publicación](terminal-tabs-publish.log) y [del actualizador](terminal-tabs-update-check.log).

No hay KVM disponible en este entorno y no se usó emulación. La prueba con
clientes foot reales en un compositor anidado está en
[nested-terminal.json](../desktop/tabs/nested-terminal.json). Queda instalar la
actualización y abrir otra sesión física para ver el nuevo compositor.

## Publicación de `2026.12.22.2016-3`

Corrige las pestañas creadas desde una Terminal maximizada: copian su estado
maximizado y la geometría de restauración, y no retiran el foco anterior hasta
recibir su primer buffer. El shell conserva una ventana activa maximizada
durante toda la apertura y las islas permanecen ocultas. Pasan doce comprobaciones
con clientes foot reales y el mismo protocolo foreign-toplevel que recibe el
shell; véase [nested-terminal.json](../desktop/tabs/nested-terminal.json).

La recuperación de Orca forma parte del binario `cairn` del paquete. El lanzador
comprueba el contenedor anterior, conserva los cerrojos vivos y aparta los
huérfanos como copia. Registra la identidad observada y la de la instalación
para reconocer el bloqueo tras un reinicio. No se modifica la app ni se retira
su aislamiento de PID. Ocho pruebas cubren esa recuperación y la batería de
`cairn` pasa 44 pruebas, con una de X11 real ignorada. Se abrió Orca en el equipo
con el lanzador corregido y se comprobó su registro persistente; el cambio de
arranque se probó de forma simulada, no reiniciando el PC. Detalle en
[orca-startup.json](../programs/orca-startup.json).

Solo se reconstruyó `cairn-desktop`, con el sysroot, fuentes verificadas y la
clave original. Los demás paquetes conservan sus bytes y firmas. El paquete
final pasó la auditoría ELF y las comprobaciones de metadatos, setuid,
autodiagnóstico del compositor, configuración de Terminal antigua y actual, y
presencia de la recuperación de Orca en el `cairn` empaquetado.

Tras publicar se descargaron de nuevo paquete, base y firmas: los hashes
coinciden y las firmas son válidas. El cliente instalado detecta
`2026.12.22.1800-3 → 2026.12.22.2016-3`. Resultados, hashes y límites en
[session-recovery-release.json](session-recovery-release.json), con registros
[del paquete](session-recovery-package.log), [de validación](session-recovery-validation.log),
[de publicación](session-recovery-publish.log) y [del actualizador](session-recovery-update-check.log).
Falta instalarla e iniciar otra sesión para validar el compositor en DRM físico.
