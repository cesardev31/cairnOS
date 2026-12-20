# Energía

El compositor apaga la pantalla y suspende el equipo tras un rato sin usarlo,
atiende la tapa del portátil y el botón de encendido, y cuida la batería. Se
configura en Ajustes → Energía; lo que el equipo no tiene (batería, tapa,
suspensión, perfiles) no aparece.

## Qué hace

| Situación | Por omisión | Opciones |
| --- | --- | --- |
| Sin usar el equipo, enchufado | Pantalla a los 10 min; no suspende | Pantalla: 2, 5, 10, 15, 30 min o nunca. Suspender: 15, 30, 60, 120 min o nunca. |
| Sin usar el equipo, con batería | Pantalla a los 5 min; suspende a los 15 | Igual, por separado. |
| Tapa cerrada (enchufado / con batería) | Suspender | Suspender, apagar la pantalla o no hacer nada. |
| Botón de encendido | Preguntar (abre el menú de energía) | Preguntar, suspender, apagar o nada. |
| Batería por debajo del 20 % | Perfil Ahorro hasta enchufar | Se puede apagar en Ajustes. |
| Batería por debajo del 5 % sin cargador | Suspender | Suspender o apagar. |

- **Inactividad**: cuenta desde la última vez que se usó el teclado, el ratón o
  la pantalla táctil. Con la pantalla apagada, un clic o la rueda solo la
  encienden; no llegan a la app de debajo.
- **Vídeos y juegos**: las apps que piden mantener la pantalla encendida
  (`zwp_idle_inhibit_manager_v1`, como hacen navegadores y reproductores) la
  mantienen mientras su ventana se vea.
- **Apagar la pantalla** es apagarla de verdad: el compositor quita los planos y
  la pone en DPMS apagado, no la pinta de negro.
- **Suspender** lo pide el compositor a `cairn-power`, que contesta antes de
  dormir el equipo. Al despertar la inactividad empieza de cero; durante unos
  segundos se ignora el botón de encendido, que suele ser el que lo despertó.
- Enchufado o con batería sale de `/sys/class/power_supply`; las baterías de
  ratones y auriculares no cuentan.

Todo vive en `desktop.conf` (`screen_off_ac`, `screen_off_battery`,
`suspend_ac`, `suspend_battery`, `lid_ac`, `lid_battery`, `power_key`,
`critical`, `auto_saver`) y el compositor lo relee cuando Ajustes lo cambia.

## Pendiente

- Pantalla de bloqueo al volver de la suspensión: sin ella, quien abra la tapa
  entra en la sesión. Hasta que exista, Ajustes no ofrece «pedir la contraseña
  al despertar».
- Hibernar: no hay partición de intercambio, así que con la batería casi vacía
  se elige entre suspender y apagar.

## Prueba

```
./scripts/in_builder.sh python3 scripts/build_compositor.py
make test-energy
```

En la máquina de prueba la pantalla se apaga a los 2 minutos sin tocarla, una
tecla la enciende, el botón de encendido de la máquina (ACPI) abre el menú de
energía y se abre Ajustes → Energía. La máquina no tiene batería, tapa ni
suspensión (virtio-gpu pierde la imagen al despertar): lo cubren las pruebas de
`cairn-compositor` (`wayland::power`) y `cairn-shell` (`settings::energy` y
`energy_shows_what_the_computer_has_and_saves_choices`) con un `/sys` de
portátil. Resultado en `testbed.json`, registro en `testbed.log` y capturas en
esta carpeta.

## Consumo en hardware real

Medición de tres minutos con batería en el portátil: **10,91 W de media**.
Datos originales, método y límites en [battery/README.md](battery/README.md).
Esta captura no valida todavía tapa ni suspensión en hardware.
