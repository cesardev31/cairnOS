# Modo consola

Los juegos a pantalla completa, para manejarlos desde el sofá con el mando. Es `cairn-console` (`crates/cairn-shell/src/console/`).

![La portada en la máquina de prueba](consola.png)

## Cómo se entra y se sale

- **Botón central del mando**, **Súper + G** o **Modo consola** en la app Juegos.
- En el escritorio abre la **portada**: lo abierto y lo último jugado, la biblioteca y el sistema (volumen, brillo, medidor, energía, apagar).
- Con un juego delante saca un **panel** a un lado, sin salir de él: volumen, brillo, medidor, modo de energía, otros juegos abiertos, ir a la portada y cerrarlo. El mismo botón lo quita.
- Al cerrar un juego abierto desde la portada, vuelve la portada.

| Mando | Teclado | Qué hace |
| --- | --- | --- |
| Cruceta o palanca | flechas | moverse; en una fila, cambiar su valor |
| A | Intro | elegir |
| B | Esc | atrás; en la portada, ir al escritorio |
| Y | Supr | cerrar el juego elegido, si está abierto |
| LB, RB | Re Pág, Av Pág | pestañas |

Las ayudas de la pantalla cambian según lo último que se usó. Cerrar un juego, reiniciar y apagar piden una segunda pulsación.

## El botón central es del sistema

Steam lee el mando directamente: con el botón central abría su Big Picture, y dentro de un juego su superposición, aunque se quite en sus ajustes. Por eso se lo queda el núcleo:

- `patches/linux-boton-central-del-mando.patch` (`CONFIG_INPUT_GUIDE_BUTTON`) lo aparta antes de que llegue a ningún programa y lo entrega como la tecla `KEY_GAMES` en un aparato propio. El resto del mando no pasa por ningún intermediario: ni retraso ni un segundo mando que confunda a los juegos.
- `guide_button.enabled=0` en la línea de arranque, o en `/sys/module/guide_button/parameters/enabled`, se lo devuelve a los programas.
- Con un núcleo sin el filtro, el compositor lee ese botón por su cuenta y la consola se abre igual, pero Steam también lo ve.
- Los mandos que Steam lee por `hidraw` (PlayStation, Nintendo, Steam) no pasan por ahí: con ellos puede verlo también Steam.

## Lo que se pulsa no llega al juego

Mientras se ve, la consola se queda el mando (`EVIOCGRAB`). Lo coge cuando no hay nada pulsado, para que el juego no se quede con un botón a medias, y lo devuelve al quitarse. Como el resto del sistema tampoco lo ve, avisa al compositor de que se está usando para que no se apague la pantalla.

El compositor mira el botón con una máscara (`EVIOCSMASK`): no se despierta con cada movimiento de palanca mientras se juega.

## Piezas

- `gamepad.rs`: mandos por evdev, repetición de las direcciones y el botón central.
- `console/mod.rs`: qué se puede hacer y qué pasa; `draw.rs`: cómo se ve; `surface.rs`: la capa, el mando y las ventanas.
- El escritorio la arranca y la llama por su entrada estándar. Mientras se juega sigue viva sin enseñar nada, sin imágenes y sin mirar el mando.
- Canal del compositor: `game` (tiempo e imágenes por segundo de la partida) y `pad` (se está usando el mando).

## Pruebas

- `cargo test -p cairn-shell --features wayland-layer-shell console gamepad`.
- `CONSOLE_SHOTS=<carpeta> cargo test … --release -- --ignored --nocapture consola_dibujada`: cada pantalla con los juegos de la cuenta y cuánto tarda en dibujarse.
- `KERNEL=<vmlinuz> docs/games/consola.sh sysroot/usr/bin`: el recorrido entero con un mando de Xbox de mentira (`cairn-wayland-check --xbox`) y un programa que apunta lo que recibiría un juego (`--pad-log`). Resultado en [consola.json](consola.json).
