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

- foot no tiene pestañas, así que las gestiona el compositor: varias ventanas
  comparten un marco y la cabecera dibuja una pestaña por cada una
  (`cairn_shell::decoration::tab_rects`, `hit_test_tabs`).
- `cairn-terminal --tab` (atajo `pipe-visible` de `foot.ini`) manda `tab` por
  `cairn-workspaces.sock` y abre otra Terminal; el compositor la une al grupo
  de la ventana con el foco en su primer commit (`wayland/tabs.rs`).
- Ctrl+Tab / Ctrl+Mayús+Tab y Ctrl+AvPág / Ctrl+RePág cambian de pestaña; clic
  elige, la × cierra. Las pestañas ocultas no salen en el dock ni en Alt+Tab.
- Al cerrar la visible se muestra la de al lado en el mismo sitio.

Pruebas: `cargo test -p cairn-shell --features wayland-layer-shell --lib pestanas`
y la batería del compositor (33 pasan), en `tests.json`.
