# Barra y selector de escritorios

La barra completa usa el selector de escritorios en el extremo izquierdo, con indicador del escritorio activo y acceso al panel. El panel se coloca encima de la barra. Se retiró el botón de marca y las lupas de la bandeja, tanto en barra como en islas.

Las miniaturas en la barra se colocan 8 px sobre su borde superior, sin reservar la ampliación del dock flotante ni mostrar a la vez su etiqueta.

Verificación: `cargo test -p cairn-shell --features wayland-layer-shell --lib` (116 pruebas); construcción con `./scripts/in_builder.sh python3 scripts/build_compositor.py`; prueba gráfica con `python3 scripts/testbed_bar.py`. Capturas y resultados de la VM en este directorio. Se usa una copia del sistema, sin tocar el disco instalado abierto por el usuario.

## Batería
En equipos con batería, la isla derecha muestra la pila antes de los botones fijos. En Ajustes → Energía → «Indicador de batería en la barra» se elige la forma (horizontal o vertical) y el porcentaje (al lado, dentro de la pila o sin él). La carga se ve siempre: roja con 15 % o menos, del color de acento con un rayo mientras carga. Pulsarla abre Ajustes → Energía. Sin batería no ocupa sitio. Las 12 variantes: `../topbar-battery.png` (prueba `topbar::render_tests::dibuja_la_bateria`).

## Marca de CairnOS: mostrar escritorio

Pulsar la marca de la isla izquierda minimiza las ventanas visibles del
escritorio activo. Pulsarla otra vez devuelve justo esas, con la que se usó
por última vez encima y con el foco; las que ya estaban minimizadas se quedan
así. Si entre medias se abre o se devuelve una ventana, el clic vuelve a
esconder. Prueba: `topbar::tests::la_marca_esconde_y_devuelve_las_ventanas`.
