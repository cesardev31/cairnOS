# Modo consola

Un modo del sistema, no una app: mientras dura, una pantalla es para jugar desde el sofá con el mando. La portada ocupa el sitio del escritorio y el compositor coloca lo que se abre. Es `cairn-console` (`crates/cairn-shell/src/console/`) con el **escenario** del compositor (`crates/cairn-compositor/src/wayland/stage.rs`).

![La portada en la máquina de prueba](consola.png)

## Cómo se entra y se sale

- **Botón central del mando**, **Súper + G** o **Modo consola** en la app Juegos. El escritorio se funde con la **portada**: lo abierto y lo último jugado, la biblioteca y el sistema (volumen, brillo, medidor, energía, pantallas, apagar).
- Con algo delante, **tocar** el botón central saca un **panel** a un lado: volumen, brillo, medidor, modo de energía, ir a la portada y cerrarlo. El mismo botón lo quita.
- **Mantenerlo** saca lo que hay abierto, juegos y programas, para cambiar de uno a otro. El primero elegido es el anterior: mantener y A alterna entre dos.
- En la portada, tocarlo vuelve al juego. Si no hay ninguno, lleva a **Volver al escritorio**, que es como se sale. B no sale del modo.
- Al salir, las ventanas vuelven a su sitio y los juegos abiertos se quedan en el dock. Si la consola se cayera, el compositor hace lo mismo.

| Mando | Teclado | Qué hace |
| --- | --- | --- |
| Cruceta o palanca | flechas | moverse; en una fila, cambiar su valor |
| A | Intro | elegir |
| B | Esc | atrás |
| Y | Supr | cerrar lo elegido, si está abierto |
| LB, RB | Re Pág, Av Pág | pestañas |

Las ayudas de la pantalla cambian según lo último que se usó. Cerrar un juego, reiniciar y apagar piden una segunda pulsación.

![Lo abierto, al mantener el botón central](consola-abierto.png)

## Las ventanas

Se ve una cosa cada vez, y la coloca el compositor:

- Los juegos, a pantalla completa aunque no la pidan. Los demás programas, enteros y sin cabecera. Los diálogos y los lanzadores pequeños, a su tamaño y en el centro.
- Un juego no se ve hasta que su ventana tiene el tamaño de la pantalla (400 ms como mucho): no hay saltos.
- Lo que se abre sin que nadie lo pida, como la tienda que arranca antes que su juego, espera detrás: sigue viéndose «Abriendo…». B lo enseña, y también sale al mantener el botón central.
- Un aviso sin la ventana de su programa, como los errores de un juego que está arrancando, sale sobre la portada oscurecida: lo que toca es contestarlo.
- Si una ventana de Windows no dice de qué juego es («Error»), se busca qué juego se está ejecutando por su carpeta y cuenta como suya. Solo se mira al aparecer una así.
- Cuando se cierra lo que se ve, vuelve la portada.
- Si un juego no se cierra 5 segundos después de pedírselo, se avisa y, hasta el minuto, su botón pasa a **Forzar cierre**, que pide una segunda pulsación. Termina solo lo de ese juego: lo que se ejecuta desde su carpeta y lo que Windows abrió para él (`games/closing.rs`). Primero se le pide salir y, 2 segundos después, se corta. Steam, los lanzadores, Xwayland y los demás juegos no se tocan.
- Ni barra ni dock. Los avisos se guardan para después; la isla sale sobre el juego al cambiar el volumen.

## Con otra pantalla

- La consola ocupa una. La otra sigue siendo el escritorio: se puede ver un vídeo o chatear sin que el juego se vaya, y el mando sigue siendo del juego y de la consola.
- En **Sistema** se elige en qué pantalla va la consola, y se muda con lo que tenga abierto. Se recuerda por su conector. Sin elegir, va a la del juego o a la del puntero.
- La otra se puede dejar **en negro** mientras dura el modo.
- Súper + Mayús + flecha mete una ventana en la consola o la saca.
- Si se desenchufa la pantalla de la consola, vuelve el escritorio.

![Las pantallas, en Sistema](consola-pantallas.png)

## Cuánto gasta

Menos que antes de ser un modo, porque lo que no se ve no se dibuja: con una ventana que tapa la pantalla, ni el fondo, ni lo de detrás, ni los avisos de cuadro a la portada. Esto vale también para los juegos a pantalla completa fuera del modo consola. El aro de espera redibuja solo su hueco.

Porcentaje de un núcleo de todo lo de CairnOS, con un juego a 60 imágenes por segundo en la máquina de prueba con GPU virtual ([consumo.json](consumo.json), `docs/games/consumo.sh`):

| | Antes | Ahora |
| --- | --- | --- |
| Portada quieta | 2,4 | 0,1 |
| Jugando | 17,2 | 15,5 |
| Panel sobre el juego | 17,5 | 15,3 |
| Portada con un juego abierto | 17,3 | 1,9 |
| Abriendo un juego | 74,0 | 5,4 |

## El botón central es del sistema

Steam lee el mando directamente: con el botón central abría su Big Picture, y dentro de un juego su superposición, aunque se quite en sus ajustes. Por eso se lo queda el núcleo:

- `patches/linux-boton-central-del-mando.patch` (`CONFIG_INPUT_GUIDE_BUTTON`) lo aparta antes de que llegue a ningún programa y lo entrega como la tecla `KEY_GAMES` en un aparato propio, pulsada mientras lo esté el botón. El resto del mando no pasa por ningún intermediario: ni retraso ni un segundo mando que confunda a los juegos.
- `guide_button.enabled=0` en la línea de arranque, o en `/sys/module/guide_button/parameters/enabled`, se lo devuelve a los programas.
- Hasta la compilación 21 de `cairn-kernel` el filtro soltaba la tecla al instante: tocar funciona, mantener no.
- Con un núcleo sin el filtro, el compositor lee ese botón por su cuenta y la consola se abre igual, pero Steam también lo ve.
- Los mandos que Steam lee por `hidraw` (PlayStation, Nintendo, Steam) no pasan por ahí: con ellos puede verlo también Steam.

## Lo que se pulsa no llega al juego

Mientras se ve, la consola se queda el mando (`EVIOCGRAB`). Lo coge cuando no hay nada pulsado, para que el juego no se quede con un botón a medias, y lo devuelve al quitarse. Como el resto del sistema tampoco lo ve, avisa al compositor de que se está usando para que no se apague la pantalla, y distingue por sí misma tocar y mantener el botón central.

El compositor mira el botón con una máscara (`EVIOCSMASK`): no se despierta con cada movimiento de palanca mientras se juega.

## Piezas

- `gamepad.rs`: mandos por evdev, repetición de las direcciones y el botón central.
- `console/mod.rs`: qué se puede hacer y qué pasa; `draw.rs`: cómo se ve; `surface.rs`: la capa, el mando y las ventanas.
- `stage.rs`, en el compositor: el escenario. Empieza cuando la capa `cairn-console-home` tiene imagen y termina cuando se va.
- El escritorio la arranca y la llama por su entrada estándar. Mientras se juega sigue viva sin enseñar nada, sin imágenes y sin mirar el mando.
- Canal del compositor: `game` (tiempo e imágenes por segundo de la partida), `pad` (se está usando el mando) y `stage` (`home`, `leave`, `expect`, `calm`, `screens`, `dark on|off`).

## Pruebas

- `cargo test -p cairn-shell --features wayland-layer-shell console gamepad`.
- `CONSOLE_SHOTS=<carpeta> cargo test … --release -- --ignored --nocapture consola_dibujada`: cada pantalla con los juegos de la cuenta y cuánto tarda en dibujarse.
- `KERNEL=<vmlinuz> docs/games/consola.sh sysroot/usr/bin`: el recorrido entero con un mando de Xbox de mentira (`cairn-wayland-check --xbox`) y un programa que apunta lo que recibiría un juego (`--pad-log`). Con `SECOND=1024x768`, también la segunda pantalla. Resultado en [consola.json](consola.json).
- `docs/games/consumo.sh <binarios>`: cuánto gasta cada situación. Necesita una GPU con `virgl`.
