# Menú de arranque

Elige entre CairnOS y los demás sistemas instalados en los discos del equipo. Es un programa UEFI escrito en Tarn (`tools/boot-menu`), con un puente en C (`firmware.c`) porque el firmware usa otra convención de llamada.

![Menú](menu.png)

**Estado:** probado con un firmware simulado. Falta probarlo en un equipo desde una memoria USB; `cairn-boot` todavía no lo instala.

## Comportamiento

- CairnOS es la primera opción y arranca a los 5 segundos. Cualquier tecla detiene la cuenta atrás.
- Flechas, tabulador o el número eligen; Enter o espacio arrancan.
- Los sistemas se buscan en cada arranque, en las carpetas de `\EFI` de todos los discos. No hay lista que mantener ni se escribe nada.
- Si solo está CairnOS, no se pregunta.
- CairnOS arranca mediante su GRUB (`\EFI\cairn\grubx64.efi`), que conserva la vuelta a la versión anterior. Los demás, con su propio cargador.
- Sin pantalla, sin memoria o con un fallo del menú, arranca CairnOS. Si un cargador falla, se vuelve a preguntar.
- Si la pantalla es lenta, el fondo queda quieto y solo se repinta el centro.

## Construcción y prueba

```sh
python3 scripts/build_boot_menu.py       # build/boot-menu/menu.efi
python3 scripts/test_boot_menu.py
python3 scripts/build_boot_menu.py usb   # carpeta EFI para una memoria FAT32
```

`font.c` dibuja las letras al compilar; `build_boot_menu.py` convierte el ELF en PE32+ con su tabla de reubicaciones.

La prueba carga el `menu.efi` real y lo ejecuta en la CPU con tablas UEFI propias (`tests/boot-menu/firmware.c`), sin emulación: el kernel de CairnOS no trae KVM. El 2026-12-22 pasaron los 12 casos: cuenta atrás, teclas, un solo sistema, sin pantalla, cargador que falla, Windows, distribución desconocida, cargador genérico, otro CairnOS y resoluciones de 800×600 a 3840×2160. En el i5-1135G7 tardó de media 17 ms por cuadro en reposo a 1366×768, con el cuadro más lento de la entrada en 43 ms.
