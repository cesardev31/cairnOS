# Pestañas de ventanas

La Terminal abre pestañas como Ghostty: **Ctrl+T** (o Ctrl+Mayús+T) abre una
pestaña nueva en la misma ventana y en la carpeta del shell actual.

`cairn-terminal` incluye estos atajos en su configuración de sesión, además de
la transparencia, para que una actualización del escritorio funcione aunque
`/etc/xdg/foot/foot.ini` conserve una versión anterior. La configuración propia
en `~/.config/foot/foot.ini` sigue teniendo prioridad. Las terminales abiertas
conservan sus atajos hasta que se abren de nuevo. Validación de la configuración
generada con foot y dos pruebas unitarias en
[terminal-config.json](terminal-config.json) y [terminal-config.log](terminal-config.log).

Si `/etc/xdg/foot/foot.ini` ya tiene el pipe de `cairn-terminal --tab`, se hereda
en lugar de repetirlo: foot 1.28 falla al leer ese comando dos veces. La detección
ignora comentarios, pipes del ratón y atajos desactivados. La publicación prueba
la configuración antigua y la que ya contiene el atajo con el binario empaquetado.

- La Terminal conserva su cabecera y, al abrir una segunda pestaña, muestra
  debajo una fila de 30 px. No tiene botón «+»: los títulos se reparten el ancho
  disponible, con separadores finos, cierre individual y un acento discreto en
  la activa. Al quedar una sola pestaña, la fila desaparece.
- foot no tiene pestañas, así que el compositor agrupa sus superficies y reserva
  la fila dentro del marco existente: no tapa el contenido ni agranda la ventana.
  Las zonas de clic, el desenfoque, el redimensionado y la maximización usan la
  altura real de la cabecera más la fila (`terminal_tab_rects`, `hit_test_terminal`).
- `cairn-terminal --tab` (atajo `pipe-visible` de `foot.ini`) manda `tab` por
  `cairn-workspaces.sock` y abre otra Terminal; el compositor la une al grupo
  de la ventana con el foco en su primer commit (`wayland/tabs.rs`).
- Ctrl+Tab / Ctrl+Mayús+Tab y Ctrl+AvPág / Ctrl+RePág cambian de pestaña; clic
  elige, la × cierra. Las pestañas ocultas no salen en el dock ni en Alt+Tab.
- Al cerrar la visible se muestra la de al lado en el mismo sitio.

Pruebas: `cargo test -p cairn-shell --features wayland-layer-shell --lib pestanas`
y la batería del compositor (33 pasan), en `tests.json`.

## Barra de Terminal

Vistas del renderizador con [una](terminal-1-tabs.png), [dos](terminal-2-tabs.png)
y [tres pestañas](terminal-3-tabs.png). Son vistas generadas por el mismo dibujo
del compositor; no son capturas de la sesión instalada.

`scripts/test_terminal_tabs.py` abre un compositor anidado acelerado por la
Iris Xe y clientes foot reales. Comprueba abrir dos y tres pestañas, cerrar una
oculta y la activa, y recuperar el tamaño y posición al volver a una sola,
también cerrando la última pestaña oculta. Resultado inicial: seis comprobaciones
correctas en [nested-terminal.json](nested-terminal.json), registro en
[nested-terminal.log](nested-terminal.log).

La prueba cubre también abrir una pestaña maximizada, conservar ese estado al
cerrar la activa y recuperar la geometría anterior al desmaximizar. Las pestañas
copian el estado y los rectángulos de restauración del marco, además del tamaño.
Durante la apertura, el foco se conserva hasta que llega el primer buffer:
el commit inicial sin imagen no retira la pestaña anterior. Así no hay un
intervalo sin ventana activa maximizada que haga reaparecer las islas.

`window_state_probe` consulta el mismo protocolo foreign-toplevel que recibe el
shell. Comprueba el estado activo/maximizado durante la transición completa,
además de la geometría. La batería ampliada pasa doce comprobaciones.

El grupo conserva el último rectángulo válido: cuando el cliente retira su
buffer antes de destruir la superficie, la siguiente pestaña recupera ese
tamaño en lugar de heredar una altura de cero.

Cinco pruebas de dibujo y clic, y dos de composición del marco (incluido el
estiramiento de la plantilla con la fila adicional), pasan. Comandos y límites
en [tabbar-validation.json](tabbar-validation.json). El compositor instalado
requiere una actualización del paquete y otra sesión para mostrar el cambio;
la prueba anidada no reemplaza el escritorio en uso.
