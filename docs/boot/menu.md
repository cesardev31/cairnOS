# Menú de arranque

Elige entre CairnOS y los demás sistemas instalados en los discos del equipo. Es un programa UEFI escrito en Tarn (`tools/boot-menu`), con un puente en C (`firmware.c`) porque el firmware usa otra convención de llamada.

![Menú](menu.png)

Llega con `cairn-bootloader`; `cairn-boot sync` lo copia a `\EFI\cairn\menu.efi`.

## Comportamiento

- CairnOS es la primera opción y arranca a los 5 segundos. Cualquier tecla detiene la cuenta atrás.
- Flechas, tabulador o el número eligen; Enter o espacio arrancan.
- Los sistemas se buscan en cada arranque, en las carpetas de `\EFI` de todos los discos. No hay lista que mantener ni se escribe nada en los discos de otros sistemas.
- Si solo está CairnOS, no se pregunta.
- Al elegir CairnOS, el menú termina y el mismo GRUB carga el kernel, con la vuelta a la versión anterior. Los demás arrancan con su propio cargador.
- El paisaje se queda en la pantalla mientras carga el kernel, en lugar del texto «Booting». Es una imagen quieta: animarla exigiría un programa propio en el initramfs.
- Sin pantalla, sin memoria o con un fallo del menú, arranca CairnOS. Si un cargador falla, se vuelve a preguntar.
- Si la pantalla es lenta, el fondo queda quieto y solo se repinta el centro.

## Logo, espacio e idioma

Se leen de las particiones, que solo se abren para lectura (`origin.tarn`, `ext4.tarn`):

| Dato | De dónde sale | Límites |
| --- | --- | --- |
| Nombre y logo | `os-release` del sistema y el SVG que nombra en `LOGO` | ext4 y SVG. Si falta o el dibujo no se entiende entero, queda la inicial |
| Espacio usado | Superbloque de la partición raíz | ext4 y btrfs. En NTFS y otros solo se ve el tamaño |
| Idioma | `desktop.conf` de la primera cuenta de CairnOS; si no, el del firmware; si no, inglés | Español, inglés, portugués, francés, alemán e italiano |

Un sistema se asocia a su partición buscándola en el mismo disco que su cargador. Los datos de otros discos se tratan como no fiables: toda lectura comprueba límites, y un sistema de archivos dañado deja la tarjeta sin esos datos.

## Si el menú falla

GRUB sigue siendo lo primero que arranca y es quien abre el menú. La variable `cairn_menu` de `grubenv` lleva la cuenta:

| Valor | Quién lo escribe | Qué hace GRUB en el siguiente arranque |
| --- | --- | --- |
| `usable` | `cairn-boot` al instalarlo; el menú cuando ya se ve | Anota `trying` y abre el menú |
| `trying` | GRUB antes de abrirlo | Se colgó: arranca CairnOS sin menú |
| `failed` | El menú, si detecta un fallo propio | Arranca CairnOS sin menú |
| `off` | `cairn-boot menu off` | Arranca CairnOS sin menú |

El menú reconoce la ESP de CairnOS porque tiene `\EFI\BOOT\cairn.cfg` y `\EFI\cairn\menu.efi`, no por el disco que le indique GRUB (`chainloader` pasa el de `root`, que puede faltar). Si no la encuentra, devuelve el control a GRUB.

Cuando el menú vuelve a GRUB con éxito se anota `usable`; si devuelve un error, `failed`.

Si se cuelga, basta con apagar y encender. Queda apagado hasta que llegue otra versión del menú o se pida con `sudo cairn-boot menu on`. `sudo cairn-boot status` enseña el valor.

## Construcción y prueba

```sh
python3 scripts/build_boot_menu.py       # build/boot-menu/menu.efi
python3 scripts/test_boot_menu.py
python3 scripts/test_boot_config.py      # decisiones de cairn.cfg.in
```

`font.c` dibuja las letras al compilar; `build_boot_menu.py` convierte el ELF en PE32+ con su tabla de reubicaciones.

La prueba carga el `menu.efi` real y lo ejecuta en la CPU con tablas UEFI propias (`tests/boot-menu/firmware.c`), sin emulación: el kernel de CairnOS no trae KVM. El 2026-12-23 pasaron los 15 casos (cuenta atrás, teclas, un solo sistema, sin pantalla, cargador que falla, Windows, distribución desconocida, otro CairnOS, resoluciones de 800×600 a 3840×2160) y la comprobación de logo, espacio e idioma. Además se arrancó con 240 discos y SVG corrompidos al azar, sin cuelgues ni fallos. Cada cuadro tarda unos 20 ms a 1366×768 en el i5-1135G7.

Los discos de la prueba son `tests/boot-menu/*.img.gz`; los genera `tests/boot-menu/roots.py`, que necesita `mke2fs`.

`test_boot_config.py` ejecuta con `sh` las decisiones de `cairn.cfg.in`. Ninguna de las dos pruebas ejercita GRUB ni el firmware de un equipo.
