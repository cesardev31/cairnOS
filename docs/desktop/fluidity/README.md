# Fluidez de la isla, los escritorios y la terminal

## Qué iba lento y por qué

| Causa | Arreglo |
| --- | --- |
| El elemento de vidrio de la biblioteca gráfica estrena identidad en cada cuadro: la pantalla se daba por cambiada siempre y se volvía a presentar sin parar | `GlassElement` (`cairn-compositor`) conserva la identidad |
| Cada vidrio eran unas 25 franjas horizontales, una figura cada una | Un solo rectángulo; las esquinas las redondea el sombreador (`shapes_from_bands`) |
| La escena se recomponía al ritmo de la pantalla aunque nada cambiara | Tras 100 ms sin actividad el compositor descansa y solo comprueba cuatro veces por segundo |
| Abrir los escritorios pinta la pantalla completa en CPU | `cairn-shell` se compila con `opt-level = 3`, no calcula bordes en los interiores y reparte las zonas grandes entre núcleos |
| La isla se repintaba con cada movimiento del puntero y con cada aviso de cualquier ventana | Solo si cambia lo que muestra, y solo se anuncia la zona cambiada |
| Un título que cambia seguido reiniciaba el fundido | El fundido en curso continúa con el título nuevo |

## Resultado

Con la GPU del anfitrión, 1920×1080 y dos ventanas abiertas (`gpu-comparison.json`):

| CPU del compositor | Antes | Ahora |
| --- | --- | --- |
| En reposo, 4 s | 2350 ms | 60 ms |
| Abrir y cerrar los escritorios cuatro veces, 11 s | 7810 ms | 1120 ms |

Pintar el panel de escritorios a 1920×1080 baja de 65 a 14 ms por cuadro, y la isla de 6,6 a 2. El resultado se comparó píxel a píxel con el anterior: la diferencia máxima es 1 de 255.

## Transparencia de la terminal

`cairn-terminal` abre foot con la transparencia de Ajustes. El archivo `$XDG_RUNTIME_DIR/cairn-terminal.ini` la pasa también a las ventanas que abre foot con Ctrl+Mayús+N. Al mover el deslizador, el shell la cambia en las terminales abiertas con OSC 11. Si la cuenta tiene su propio `~/.config/foot/foot.ini`, no se toca.

## Marco de las ventanas

El compositor recorta el contenido de cada ventana a la forma redondeada del marco (`backend/clip.rs`); los menús no se recortan. Donde la app no pinta se ve el relleno del marco:

| Ventana | Relleno |
| --- | --- |
| Apps de CairnOS | Vidrio |
| Apps de terceros | Vidrio en la cabecera, sólido debajo |
| Emergentes de terceros (con ventana madre o tamaño fijo) | Todo sólido |

Ejemplo: el aviso de compartir de Brave en `../media/navegador-compartido.png`.

## Pruebas

- `make test-fluidity`: cuadros y CPU sin GPU, y transparencia de la terminal (`fluidity.json`, `terminal-*.png`).
- `cargo run --release -p cairn-shell --features wayland-layer-shell --example frame_cost`: milisegundos por cuadro de la isla y el panel.

## Límites

- Sin medir en el equipo real.
