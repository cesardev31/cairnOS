# Abrir enlaces desde los programas encerrados

Los programas de fuera de CairnOS (AppImage, `.deb`, `.rpm`) corren en su propio encierro con bwrap (`sandbox.rs`). Dentro no hay navegador. Electron y Chromium abren los enlaces con `xdg-open`, y no pasaba nada; por ejemplo, el «Iniciar sesión» de Orca.

`cairn run` pone ahora en el encierro de cada programa:

- un `xdg-open`, que es el propio `cairn` (`open.rs`), en `/run/host/open`, la primera carpeta del PATH;
- un socket `cairn-open.sock` en su `XDG_RUNTIME_DIR`.

El `xdg-open` de dentro manda el enlace por el socket. Fuera, `cairn run` lo abre con el `/usr/bin/xdg-open` del sistema, en el navegador elegido.

**Solo pasan `http://`, `https://` y `mailto:`**, sin espacios ni caracteres de control. El servidor de fuera vuelve a comprobarlo aunque alguien escriba en el socket directamente. Un programa no puede usarlo para ejecutar órdenes ni para abrir archivos del sistema.

## Pruebas

`cargo test -p cairn-programs open`:

- qué enlaces pasan: no pasan `file:`, `javascript:`, `smb:`, ni enlaces con espacios o saltos;
- un rechazo sin socket;
- el servidor rechaza `file:///etc/shadow` aunque llegue directo al socket.

## Programas que reordenan el PATH

Orca pone `/usr/bin` delante de `/run/host/open` en el PATH de su proceso
principal (`/proc/<pid>/environ`), así que usaba el `xdg-open` de xdg-utils
que trae su árbol, y ese no ve ningún navegador. Ahora el encierro monta el
propio `cairn` también sobre el `xdg-open` del programa. bwrap no monta sobre
un enlace («Can't mount on symlink destination»), así que se tapa el archivo
real en `/nix/store`.

Prueba con el árbol de Orca, montando `true` en su lugar:
`bwrap … --ro-bind /usr/bin/true $(readlink -f tree/usr/bin/xdg-open) /usr/bin/xdg-open`
devuelve 0. Prueba unitaria: `sandbox::tests::tapa_el_xdg_open_del_programa`.
