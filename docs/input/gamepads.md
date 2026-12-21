# Mandos de juego

CairnOS reconoce los mandos por USB y Bluetooth y los deja usar a juegos y a Steam.

## Kernel (`config/kernel-platform.fragment`)

- `xpad`: mandos Xbox y compatibles (Xbox 360/One/Series, receptores 2.4G como
  el `045e:028e`). No son HID estándar: sin este controlador nadie los ve.
- `hid-playstation`, `hid-sony`: DualSense, DualShock 4 y 3.
- `hid-nintendo`: Switch Pro y Joy-Con. `hid-steam`: Steam Controller y Deck.
- `hid-microsoft`: Xbox por Bluetooth. Vibración (`*_FF`), luces, batería.
- `joydev` (`/dev/input/js*`), `hidraw` y `uinput` para Steam Input.

`build_boot.py kernel` falla si Kconfig descarta alguna de estas opciones.

## Permisos (`config/desktop/71-cairn-gamepads.rules`)

Sin logind no existe `uaccess`; la sesión pertenece al grupo `seat` (seatd).
La regla da a ese grupo los mandos (evdev/joydev), `uinput` (mando virtual de
Steam) y el `hidraw` de los fabricantes de mandos conocidos, por USB y Bluetooth.
Se instala con `cairn-desktop` en `/usr/lib/udev/rules.d`.

## Steam (Flatpak)

`cairn run` publica el `DISPLAY` de su servidor X11 en el entorno de activación
de D-Bus; sin él Steam se niega a abrir (ver `docs/flatpak/steam-display.json`).

## Prueba

Ver `gamepads.json`: con el kernel nuevo, el mando aparece en
`/proc/bus/input/devices`, con `/dev/input/js0` del grupo `seat`.
