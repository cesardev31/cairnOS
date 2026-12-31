# Bluetooth

BlueZ 5.88 (con SBC 2.2 para el audio) se construye desde fuentes verificadas y
arranca con el equipo: el init levanta el bus del sistema (`system-bus`) y
`bluetoothd` (`bluetooth`). El núcleo trae `btusb`, `btintel`, `btrtl`, `btmtk`
y `btqca` con su firmware (Intel `ibt-*`, Realtek `rtl_bt`, MediaTek y Qualcomm).

## Paquete `cairn-bluetooth`

Los equipos instalados antes de Bluetooth lo reciben al actualizar:
`cairn-desktop` depende de él, así que `pacman -Syu` (Ajustes →
Actualizaciones → Actualizar) lo instala solo. Lleva `bluetoothd`,
`libbluetooth`, SBC, el módulo de BlueZ de PipeWire, la política de D-Bus y el
firmware. Su guion de instalación:

- añade el usuario y grupo `messagebus` (81) si faltan;
- cambia un `/var/run` que sea carpeta por el enlace `../run` (BlueZ y zbus
  buscan ahí el bus del sistema);
- crea `/var/lib/bluetooth` (modo 700);
- da a los navegadores de Flathub que lo admiten (Chrome, Chromium, Edge, Brave,
  Vivaldi) acceso a BlueZ, para usar el teléfono como llave de acceso.

Las unidades del init llegan con el initramfs nuevo de `cairn-kernel`: Bluetooth
funciona tras reiniciar.

## Cuántos programas aguanta el bus del sistema

`dbus-daemon` gasta cuatro archivos abiertos por cada programa conectado. El init daba a
todos los servicios un tope de 64, así que con 13 o 14 programas (el escritorio,
PipeWire, bluetoothd y unas cuantas apps) el bus dejaba de aceptar conexiones y quien
llamaba se quedaba esperando sin error. Se notaba lejos de aquí: Proton tardaba 30 s en
abrir cualquier cosa, porque Wine pregunta por los mandos a ese bus.

El tope es ahora de cada servicio (`open_files` en `crates/cairn-init/src/services.rs`):
16384 para el bus, 1024 para bluetoothd y 64 para los demás. Si el bus se reinicia, el
escritorio abre otra conexión en vez de seguir con la muerta.

[system-bus/run.sh](system-bus/run.sh) arranca una copia del sistema instalado y abre 100
conexiones; el resultado está en [system-bus/result.json](system-bus/result.json).

## El teléfono como llave de acceso (passkeys)

Al iniciar sesión en Google u otros sitios, «Usar un teléfono o tableta» enseña
un código QR; el teléfono lo lee y confirma por Bluetooth que está cerca (FIDO2
CTAP «hybrid»). El navegador necesita hablar con BlueZ:

- **Chrome, Chromium, Edge y Brave** de Flathub ya piden `org.bluez` en el bus
  del sistema; Brave pide además `--allow=bluetooth`. El guion de
  `cairn-bluetooth` aplica las dos cosas a todos para que no dependa del
  manifiesto.
- **Firefox** en Linux aún no implementa el transporte híbrido: con Firefox el
  teléfono como llave no aparece. Hay que usar un navegador basado en Chromium.
- El Bluetooth tiene que estar encendido (Ajustes → Bluetooth o el panel
  rápido). No hace falta emparejar el teléfono.

En la máquina de prueba no hay radio Bluetooth real, así que el flujo con un
teléfono solo se puede comprobar en el equipo físico.

## Pruebas

`scripts/testbed_bluetooth.py` (adaptador virtual de BlueZ): encender, buscar,
emparejar y olvidar desde Ajustes. Resultado en [testbed.json](testbed.json) y
capturas en esta carpeta. `scripts/testbed_update_from_published.py` comprueba
que un equipo con la versión publicada anterior recibe `cairn-bluetooth` al
actualizar (ver `docs/updates/README.md`).
