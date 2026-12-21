# Entrada y apertura de enlaces

Correcciones del 18 de diciembre de 2026:

- Al conectar un touchpad se habilitan tap y arrastre, desplazamiento de dos
  dedos (o de borde si no lo admite) y zonas de botones donde existen.
  Los fallos de configuración se registran; no se configuran ratones como touchpads.
- Un deslizamiento de tres dedos hacia arriba abre la vista de ventanas
  (`crates/cairn-shell/src/window_overview.rs`, `../window-overview.png`): todas las
  ventanas del escritorio activo en miniatura; clic para ir a una, × para cerrarla,
  clic en el fondo, Esc o tres dedos hacia abajo para salir. Se descartan gestos
  cancelados, cortos y predominantemente horizontales. Super + ↑ abre la misma vista
  sin touchpad; Super + Mayús + ↑ abre el panel de escritorios.
- Alt + Tab y Super + Tab abren el selector de ventanas (`crates/cairn-shell/src/switcher.rs`,
  `../window-switcher.png`): miniaturas de las ventanas del escritorio activo, de la usada
  más recientemente a la más antigua, empezando por la anterior. Tab avanza, Mayús + Tab
  retrocede, soltar Alt/Super activa la elegida (el compositor envía `window-commit`) y Esc
  cancela (`window-cancel`).
- Antes de desplazar se actualiza el destino del puntero, igual que antes del clic:
  cerrar un menú sin mover el ratón no deja la rueda apuntando a una capa anterior.
- `xdg-open` abre el navegador mediante `cairn run`, la misma ruta del dock que
  prepara Wayland para Chromium y Brave. Ya no invoca Flatpak directamente.
  Esto corrige una diferencia que podía afectar enlaces de autenticación como los
  de `gh`; no se ha completado una autenticación real ni manejado credenciales.

## Comprobaciones

```sh
PKG_CONFIG_PATH=/usr/lib/pkgconfig:/usr/share/pkgconfig cargo check -p cairn-compositor --all-features -p cairn-shell --features cairn-shell/wayland-layer-shell
LANG=es_CO.UTF-8 cargo test -p cairn-shell --release --lib --test decoration_comparison -- --test-threads=1
cargo test -p cairn-compositor --all-features --lib
python3 scripts/test_open_links.py
```

Los registros se conservan en este directorio. Son comprobaciones de desarrollo:
no sustituyen la prueba de gestos, botones físicos, enlaces y dos pantallas en la
sesión instalada con paquetes firmados. El kernel y el hardware pueden imponer
límites adicionales a la detección de dedos o botones.

La instalación actual no incluye `/usr/lib/libc_nonshared.a`, al que apunta su
script de enlace `libc.so`. Para las pruebas del compositor se usó un script de
enlace de desarrollo en `build/dev-link/`, que selecciona la libc del compilador
Nix y no modifica `/usr`. El ejecutable de pruebas se ejecuta con
`LD_LIBRARY_PATH=/usr/lib` para encontrar las bibliotecas gráficas instaladas.
Ese enlace es solo de desarrollo: no produce un paquete distribuible de CairnOS.
La suite del shell se ejecutó fuera del sandbox por su prueba de sockets Unix,
y en secuencia porque algunas pruebas existentes cambian el idioma global.

Rendimiento de la vista de ventanas (4 ventanas a 1366×768, release,
`window_overview::timing::tiempo_por_cuadro`): 29,8 ms por cuadro con la sombra
difuminada recalculada en cada cuadro; 12,8 ms con la sombra calculada una vez por
miniatura y omitida durante el movimiento, y el velo escrito sin mezclar.

## Desplazamiento con dos dedos en apps con Chromium

Registro del protocolo de Brave (`WAYLAND_DEBUG=1`) en `scroll-before.log`:
antes de cada `axis` llegaba un `wl_pointer.frame()` vacío, microsegundos
antes, porque el compositor reenviaba el movimiento del puntero aunque no se
hubiera movido; y al levantar los dedos se paraban los dos ejes. Con esos
cuadros Chromium calculaba una inercia enorme y la página saltaba al principio
o al final. Ahora el movimiento solo se reenvía si bajo el puntero hay otra
superficie, y solo se para el eje que se movía, como hace wlroots.
