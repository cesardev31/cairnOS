# Barra y selector de escritorios

La barra completa usa el selector de escritorios en el extremo izquierdo, con indicador del escritorio activo y acceso al panel. El panel se coloca encima de la barra. Se retiró el botón de marca y las lupas de la bandeja, tanto en barra como en islas.

Las miniaturas en la barra se colocan 8 px sobre su borde superior, sin reservar la ampliación del dock flotante ni mostrar a la vez su etiqueta.

Verificación: `cargo test -p cairn-shell --features wayland-layer-shell --lib` (116 pruebas); construcción con `./scripts/in_builder.sh python3 scripts/build_compositor.py`; prueba gráfica con `python3 scripts/testbed_bar.py`. Capturas y resultados de la VM en este directorio. Se usa una copia del sistema, sin tocar el disco instalado abierto por el usuario.

## Batería
En equipos con batería, la isla derecha muestra la pila con su nivel y el porcentaje, antes de los botones fijos: blanca, roja con 15 % o menos y del color de acento con un rayo mientras carga. Pulsarla abre el centro de control. Sin batería no ocupa sitio. Vista: `../topbar-battery.png` (prueba `topbar::render_tests::dibuja_la_bateria`).
