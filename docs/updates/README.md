# Actualización del arranque con recuperación

El kernel, el initramfs y el cargador UEFI se actualizan con pacman como cualquier otro paquete del repositorio `[cairn]`. Si la versión nueva no llega a arrancar, el sistema vuelve solo a la anterior, sin intervención y sin medios externos.

## Piezas

| Pieza | Qué hace |
| --- | --- |
| `cairn-kernel` | Kernel e initramfs versionados en `/usr/lib/cairn/boot` (`kernel-release` da el nombre de la versión). |
| `cairn-bootloader` | GRUB 2.14 UEFI (`BOOTX64.EFI`) construido desde fuentes verificadas. Su `grub.cfg` interno (`config/boot/loader.cfg`) solo busca y carga la configuración de la ESP. |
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
| `cairn system` | Ejecuta `sudo pacman -Syu`: actualiza CairnOS sin tocar los programas de la persona (`cairn update`). |
| Ajustes → Privacidad y seguridad | Muestra la versión instalada y el botón **Actualizar**, que abre la Terminal con `cairn system` para pedir la contraseña. |
| `scripts/publish_repo.py` | Sube a la release la base de datos, los paquetes y sus firmas, y borra los paquetes que ya no están en la base. |

Para publicar una versión nueva:

```sh
./scripts/in_builder.sh python3 scripts/build_compositor.py   # o lo que cambie
./scripts/in_builder.sh python3 scripts/package_repo.py build
python3 scripts/publish_repo.py
```

Los cambios del escritorio se ven al volver a entrar en la sesión; los del
kernel, al reiniciar, con la vuelta atrás de arriba si no arranca.

`scripts/testbed_system_update.py` arranca la imagen con red y la `mirrorlist`
de serie, descarga la base publicada, comprueba que una base alterada se
rechaza, actualiza `cairn-desktop` con `cairn system` desde una versión anterior
y abre el botón de Ajustes. Resultado en [system-update.json](system-update.json)
y [system-update.log](system-update.log).

## Límites

- La recuperación del cargador depende de él mismo. `BOOTOLD.EFI` aparece como entrada del menú, pero si el `BOOTX64.EFI` nuevo no llega a leer `cairn.cfg`, el firmware no tiene otra entrada a la que pasar. Para cubrirlo hace falta registrar una segunda entrada UEFI (`efibootmgr`), que aún no se construye.
- El arranque se considera correcto cuando llega a los servicios del init, no cuando se abre la sesión gráfica. Un fallo posterior (compositor, por ejemplo) no provoca la vuelta atrás.
- Tras volver a `previous`, la versión rota sigue instalada para pacman. La siguiente actualización la reemplaza; mientras tanto el sistema arranca la buena (`state=stable`).
- No hay instantáneas de la raíz: si un paquete de usuario rompe el sistema, se revierte con `pacman -U` desde la caché (ver `docs/packages/`), no desde el cargador.
- Probado con discos virtuales y OVMF; falta repetirlo en el equipo físico.
- El resto de la base (bibliotecas, Mesa, utilidades) aún va dentro de la imagen y no como paquetes: se actualiza con una imagen nueva, no con pacman.
