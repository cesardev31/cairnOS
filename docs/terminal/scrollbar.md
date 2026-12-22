# Barra de desplazamiento de la Terminal

foot no trae barra: al subir por el historial mostraba un rótulo con el número de
línea. `patches/foot-barra-de-desplazamiento.patch` lo cambia, con
`indicator-position=relative`, por una barra como la del tema GTK Cairn (pastilla
blanca al 22 %, 6 px).

- Va en el margen derecho y no tapa texto. Se ve si hay historial.
- Se aclara y crece al pasar el puntero; se arrastra, y pulsar fuera del tirador
  lleva a ese punto. La rueda y Mayús+RePág/AvPág siguen igual.
- No sale en la pantalla alternativa (vim, htop), que no tiene historial.

## Compilar y publicar

`scripts/build_terminal.py` compila solo foot, con la fuente y los parches de
`config/apps-sources.json`, y necesita `wayland-scanner` (o `WAYLAND_SCANNER`).
Hay que ejecutarla antes de publicar si cambia un parche. `cairn-desktop` lleva el
programa en `/usr/lib/cairn/foot` y su instalador cambia `/usr/bin/foot`, que en
los equipos instalados no tiene dueño, por un enlace.

## Prueba (2026-12-22)

foot real (`foot-build.json`) contra un compositor mínimo sin pantalla que le envía
eventos de ratón y guarda lo que dibuja, con `seq 1 300` en 780×400. En
`scrollbar.png`, de izquierda a derecha: reposo; puntero encima; arrastrar a la
mitad (línea 145); arrastrar más allá del borde (línea 1); puntero fuera; pulsar
en el carril; rueda hacia arriba; rueda hasta el final.

Con cinco líneas y en la pantalla alternativa no se creó la barra. No se ha
probado con escala fraccionaria ni con pantalla táctil.
