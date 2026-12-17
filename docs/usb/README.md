# Probar CairnOS desde un USB

`images/cairnos-usb.img` es un disco completo para grabar en una memoria USB
y arrancar CairnOS en un PC con UEFI, sin instalar nada y sin tocar los discos
del equipo. Se publica comprimido (`cairnos-usb.img.xz`) en la release
[`usb-live`](https://github.com/cesardev31/cairnOS/releases/tag/usb-live).

## Construir

```sh
./scripts/in_builder.sh python3 scripts/build_install_media.py   # medio live
./scripts/in_builder.sh python3 scripts/build_usb.py             # imagen USB
```

`build_usb.py` crea un disco GPT con dos particiones:

| Partición | Contenido |
| --- | --- |
| EFI, FAT32, 128 MiB (`CAIRN_USB`) | GRUB (`EFI/BOOT/BOOTX64.EFI`), kernel, initramfs y `cairn.cfg`, escritos por `cairn-boot sync` igual que en un sistema instalado. |
| Sistema, ext4 | `images/cairn-live.ext4` tal cual: una sola copia de CairnOS. La sesión live lo monta en solo lectura con una capa en memoria encima (overlayfs) y el instalador copia esta misma partición. |

El sistema viaja una sola vez: antes el medio llevaba la raíz live y, dentro,
otra imagen para instalar. Ahora el cargador pasa al kernel `cairn.live=1` con
la suma y el tamaño de la partición (`cairn.livehash=`, `cairn.livebytes=`); el
instalador la verifica con esa suma antes de copiarla y borra la marca del medio
en el sistema instalado.

GRUB encuentra la partición EFI por su archivo `EFI/BOOT/cairn.cfg` y el kernel
encuentra la raíz por UUID (`cairn.rootuuid=`), no por el nombre del USB: en un
portátil con NVMe y SATA el USB suele ser `sdb` o `sdc`. El init espera hasta
30 s a que termine de enumerarse el bus USB.

Las sumas SHA-256 quedan en `images/cairnos-usb.img.sha256`,
`images/cairnos-usb.img.xz.sha256` y [image.json](image.json), con los tamaños.

## Grabar

Hace falta una memoria de 4 GB o más. **Se borra todo lo que tenga.**

balenaEtcher graba el `.img.xz` directamente. Con `dd`, descomprimiendo al vuelo:

```sh
sha256sum -c cairnos-usb.img.xz.sha256
xzcat cairnos-usb.img.xz | sudo dd of=/dev/sdX bs=4M conv=fsync oflag=direct status=progress
```

O con la imagen sin comprimir:

En Linux, con la memoria conectada, localiza su nombre (por tamaño y modelo):

```sh
lsblk -o NAME,SIZE,MODEL,TRAN
sha256sum -c images/cairnos-usb.img.sha256
sudo dd if=images/cairnos-usb.img of=/dev/sdX bs=4M conv=fsync oflag=direct status=progress
```

`/dev/sdX` es la memoria entera (sin número de partición). En Windows o macOS
sirve balenaEtcher, o Rufus en modo «DD».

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

Arranca una copia de la imagen en la máquina de prueba como memoria USB (xHCI
y `usb-storage`), con firmware UEFI y sin `-kernel`, `-initrd` ni `-append`,
junto a un disco NVMe interno con datos. Comprueba que GRUB arranca desde el
USB, que aparece el asistente, que «Probar sin instalar» abre el escritorio y
que el disco interno no cambia. Resultado en [testbed.json](testbed.json),
transcripción en [testbed.log](testbed.log) y capturas `usb-*.png`.

## Límites

- Sin Secure Boot.
- La sesión live guarda sus cambios en RAM: lo que se descargue ocupa memoria.
- Probado en la máquina de prueba; la prueba en el PC real es la siguiente.
- La sesión live comparte el UUID de raíz de las imágenes de desarrollo; el
  instalador da a cada instalación un UUID nuevo.
