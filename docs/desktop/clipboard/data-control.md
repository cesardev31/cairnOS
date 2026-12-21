# Portapapeles para programas sin ventana (data-control)

Algunos programas copian sin tener una ventana con el foco. Usan el protocolo **data-control**:

- `wl-copy` y `wl-paste`;
- los gestores de portapapeles;
- el ayudante `orca-wayland-clipboard` de Orca.

El compositor no lo ofrecía, así que Orca fallaba con `Error: Wayland clipboard write failed` al copiar un enlace o un código.

`cairn-compositor` ofrece ahora las dos versiones, las de Smithay 0.7:

- `ext_data_control_manager_v1`, la estándar;
- `zwlr_data_control_manager_v1`, la de wlroots, que todavía usan muchos programas.

Las dos van también con la selección primaria. Lo que se copia así entra en el historial del portapapeles como cualquier otra copia.

Igual que en los escritorios wlroots y en KDE, cualquier cliente Wayland puede usarlo. Un programa encerrado que comparte el socket Wayland también puede leer el portapapeles, como ya podía con `wl_data_device` al tener el foco.

## Prueba

Tras iniciar sesión con el compositor nuevo, copiar el enlace de inicio de sesión en Orca deja de dar error y el texto se pega en otra app. Hay que comprobarlo en el PC (ver `docs/apps/notes/` para el registro de la sesión).
