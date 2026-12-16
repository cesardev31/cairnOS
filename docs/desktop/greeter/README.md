# Pantalla de inicio de sesión

## Bucle de render al escribir y borrar la contraseña

Síntoma: al borrar la contraseña en la pantalla de inicio, todo el sistema se
volvía lento, como si hubiera una tarea pesada.

Causa: `cairn-greeter` confirmaba cada cuadro dañando la superficie completa y
`cairn-compositor` componía la pantalla entera con `softpipe` (unos 140–160 ms
por cuadro a 1280×800). Cualquier animación de los puntos o de la luz de fondo
encadenaba cuadros completos y dejaba el compositor en un núcleo entero incluso
en reposo, con la entrada retrasada (`libinput ... processing lagging`).

Corrección en `crates/cairn-shell`:

- `greeter_wayland.rs` compara el búfer nuevo con el último mostrado y solo
  envía `damage_buffer` de las franjas que cambiaron (`paint::changed_rects`,
  igual que el resto de capas del shell).
- `greeter.rs` deja la luz de la tarjeta fija: su respiración modificaba una
  zona enorme en cada cuadro y anulaba el daño parcial.

## Evidencia

`greeter.json` resume antes y después; `greeter.log` es la sesión serie de la
máquina de prueba; `escribiendo.png` y `vacia.png` son capturas tras escribir
`repropass12` y tras borrarla; `unit-tests.log` es la salida de las pruebas.

Antes, en la máquina de prueba (UEFI, `virtio-vga`, `softpipe`):

- reposo: `cairn-compositor` entre 190 y 300 jiffies cada 3 s (63–100 % de un
  núcleo);
- escribir o borrar: 90–113 jiffies en ~1 s (un núcleo saturado).

Después:

| Momento | `cairn-compositor` | `cairn-greeter` |
| --- | --- | --- |
| reposo | 0,7 % | 4,3 % |
| escribir 11 teclas | 7,5 % | 50,7 % (animación breve) |
| borrar la contraseña | 2,7 % | 8,2 % |
| reposo tras borrar | 0,3 % | 4,3 % |

Pruebas unitarias: `cargo test --offline --locked -p cairn-compositor -p cairn-shell --features cairn-shell/wayland-layer-shell`
— 19 pruebas del compositor y 144 del shell (1 ignorada), todas correctas.
