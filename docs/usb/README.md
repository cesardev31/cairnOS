# Probar e instalar CairnOS desde un USB

`images/cairnos.iso` es el medio de CairnOS: arranca en un PC con UEFI sin
instalar nada y sin tocar los discos del equipo, y desde ahí se instala. Es una
ISO híbrida, así que sirve con cualquiera de las herramientas habituales. Se
publica en la release
[`usb-live`](https://github.com/cesardev31/cairnOS/releases/tag/usb-live).

## Construir

```sh
./scripts/in_builder.sh python3 scripts/build_install_media.py   # medio live
./scripts/in_builder.sh python3 scripts/build_usb.py             # cairnos.iso
```

Contenido de la ISO:

| Ruta | Contenido |
| --- | --- |
| `EFI/BOOT/` | GRUB (`BOOTX64.EFI`), `cairn.cfg` y `grubenv`, escritos por `cairn-boot sync --live` igual que en un sistema instalado. |
| `cairn/` | kernel, initramfs y `root.img`: `images/cairn-live.ext4` tal cual, una sola copia de CairnOS. |

La misma carpeta `EFI/BOOT` y el kernel van también en una imagen FAT32 que
sirve de arranque El Torito para UEFI y de partición EFI en la tabla GPT de la
ISO (por eso arranca grabada en una memoria). El volumen se llama `CAIRNOS` y
su campo de aplicación dice `VENTOY COMPATIBLE`.

El cargador pasa al kernel `cairn.live=1`, el UUID de la raíz y su suma y
tamaño (`cairn.livehash=`, `cairn.livebytes=`). El init busca la raíz durante
30 s (el USB tarda en enumerarse) y escribe por la consola cómo la encontró
(`CAIRN_LIVE_MEDIUM=`):

| Cómo se usa la ISO | Cómo la encuentra el init (`crates/cairn-init/src/medium.rs`) |
| --- | --- |
| **Ventoy** (se copia el archivo) | Ventoy deja la variable UEFI `VentoyOsParam` con el disco (por su GUID), la partición, su sistema de archivos y la ruta del `.iso`. El init monta esa partición (exFAT, NTFS, ext4 o FAT32), la ISO y `cairn/root.img`. |
| **Grabada**: `dd`, balenaEtcher, GNOME Discos, Rufus modo DD | La memoria entera es ISO 9660: monta `cairn/root.img`. |
| **Copiada**: Rufus modo ISO | Los archivos en una FAT32: monta `cairn/root.img`. |

En los tres casos comprueba el UUID de la raíz antes de usarla, la monta en
solo lectura con una capa en memoria encima (overlayfs) y el instalador la
verifica con su suma antes de copiarla. El medio queda montado en
`/mnt/live/medium`, así que el instalador no ofrece esa memoria como destino.

El medio no lleva la cuenta de arranques de un sistema instalado (es de solo
lectura): `cairn_live=1` en el `grubenv` hace que GRUB no intente guardarla.

La suma SHA-256 queda en `images/cairnos.iso.sha256` y en [image.json](image.json).

## Usar la ISO

- **Ventoy**: copia `cairnos.iso` a la memoria de Ventoy, junto a las demás ISO.
  No se borra nada.
- **balenaEtcher, GNOME Discos o Rufus**: elige la ISO y la memoria. En Rufus
  sirven los dos modos (ISO o DD). **Se borra todo lo que tenga la memoria.**
- **dd** (Linux), con la memoria entera (sin número de partición):

```sh
lsblk -o NAME,SIZE,MODEL,TRAN
sha256sum -c cairnos.iso.sha256
sudo dd if=cairnos.iso of=/dev/sdX bs=4M conv=fsync oflag=direct status=progress
```

Hace falta una memoria de 2 GB o más.

## Arrancar

1. Conecta la memoria y enciende el PC pulsando la tecla del menú de arranque
   (en Dell, **F12**).
2. Elige la memoria USB en el apartado UEFI. Si no aparece, en la BIOS desactiva
   *Secure Boot*: el cargador aún no está firmado.
3. Se abre el asistente de CairnOS. **Probar sin instalar** abre el escritorio
   completo; **Instalar** sigue con el asistente, que no escribe nada hasta la
   confirmación final del último paso.
4. Desde el escritorio, el asistente vuelve con clic derecho en el fondo →
   «Instalar CairnOS».

Lo que se cambie en la sesión (ajustes, redes Wi-Fi, archivos, apps) vive en
la memoria RAM y se pierde al apagar; la memoria USB no se escribe. Los discos
internos no se montan.

## Qué mirar en el equipo

- **Wi-Fi**: centro de control → Wi-Fi, o Ajustes → Red y Wi-Fi. En la terminal,
  `cairn-wifi state`.
- **Pantalla y gráficos**: Ajustes → Acerca de; el registro del compositor está
  en `~/.local/state/cairn/`.
- **Sonido, brillo, batería y panel táctil**: centro de control y Ajustes.
- Si algo falla, en la terminal: `dmesg | tail -50` y `cat /var/log/messages`.

## Firmware gráfico

El initramfs y la raíz live incluyen el firmware de AMDGPU. El controlador
puede construir nombres al detectar el hardware, así que se incluye la sección
Radeon de `WHENCE` junto con los archivos declarados por el kernel.
La comprobación compara las copias del arranque y del sistema con las sumas
de [firmware.json](../base/firmware.json). También verifica que el initramfs
que se instalaría en el equipo coincide con el de la partición EFI.

```sh
python3 scripts/test_usb_firmware.py
```

La aceleración y las salidas de vídeo requieren una prueba en el equipo físico.

## Prueba

```sh
python3 scripts/testbed_usb.py
```

Arranca una copia de la ISO en la máquina de prueba por UEFI, sin `-kernel`,
`-initrd` ni `-append`, de cuatro formas:

1. **Como un PC**: grabada en una memoria USB. Nada sale por el puerto serie (ni
   errores de GRUB) y la pantalla muestra el asistente (`usb-como-pc.png`).
2. **Grabada**: además, «Probar sin instalar» abre el escritorio, el centro de
   control responde y ni el disco NVMe interno ni la memoria cambian.
3. **Rufus en modo ISO**: los archivos copiados a una memoria FAT32.
4. **Ventoy**: el firmware arranca la ISO como disco virtual (lo que hace
   Ventoy), Linux solo ve una memoria FAT32 con `cairnos.iso` dentro y la
   variable `VentoyOsParam` (con el formato que documenta Ventoy) está en el
   almacén de variables UEFI. El kernel no trae lector de CD, así que el init
   tiene que encontrar la ISO dentro de la memoria.

Desde la segunda, el banco pide la consola serie en el `grubenv` de su copia
(`cairn_console=ttyS0`) para leer las marcas. Resultado en
[testbed.json](testbed.json), transcripciones `testbed.log`, `rufus.log` y
`ventoy.log`, y capturas `usb-*.png`.

La prueba con Ventoy reproduce lo que documenta Ventoy, no ejecuta Ventoy: la
confirmación final es arrancar la ISO desde una memoria Ventoy real.

## Límites

- Sin Secure Boot.
- La sesión live guarda sus cambios en RAM: lo que se descargue ocupa memoria.
- Solo UEFI: sin arranque BIOS heredado.
- Probado en la máquina de prueba; la prueba en el PC real es la siguiente.
- La sesión live comparte el UUID de raíz de las imágenes de desarrollo; el
  instalador da a cada instalación un UUID nuevo.
