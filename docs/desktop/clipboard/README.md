# Portapapeles con historial

Sigue `cairn-desktop-src/cairn/src/islands/ClipboardPanel.jsx`. Se abre con
**Super + V** o con el icono de la barra (bandeja derecha). Ctrl + Mayús + V no se
usa para esto porque es la forma de pegar en las terminales.

## Qué hace

- Guarda los últimos 40 textos copiados en cualquier aplicación Wayland. Si
  copias otra vez lo mismo, sube arriba y no se repite.
- Lo fijado (chincheta) va primero, no se borra con **Vaciar** ni al llegar a 40
  y se conserva al reiniciar (`~/.local/state/cairn/clipboard`). El resto vive
  solo en memoria.
- Al abrirlo se puede escribir directamente para buscar (sin distinguir
  mayúsculas ni tildes). Flechas o rueda para elegir, **Intro** o clic para
  volver a copiar; el panel se cierra, la isla dice «Copiado al portapapeles» y
  se pega con Ctrl + V (Ctrl + Mayús + V en la terminal). **Esc** cierra.
- Cada entrada muestra hasta tres líneas, cuándo se copió y cuántos caracteres
  tiene. La X la quita del historial.
- No se guarda lo que los gestores de contraseñas marcan como secreto
  (`x-kde-passwordManagerHint`, KeePassXC, Bitwarden…), ni lo que no es texto
  (imágenes) ni textos de más de 256 KiB.

## Cómo funciona

| Pieza | Qué hace |
| --- | --- |
| `cairn-compositor` (`wayland/clipboard.rs`) | Cuando una app pone algo en el portapapeles (`new_selection`), en el siguiente ciclo le pide el texto como lo haría quien pega, lo lee en un hilo (2 s y 256 KiB como máximo) y lo deja en `$XDG_RUNTIME_DIR/cairn-clipboard/`, un archivo por copia con escritura atómica. |
| `cairn-shell` (`clipboard.rs`, `control_panel.rs`) | Recoge esos archivos (inotify lo despierta), guarda el historial y dibuja el panel con el mismo vidrio y animación que los paneles de la isla derecha. |
| Volver a copiar | El escritorio escribe `$XDG_RUNTIME_DIR/cairn-clipboard.set`; el compositor lo lee, pasa a ser el dueño del portapapeles (`set_data_device_selection`) y entrega el texto a quien pegue en un hilo aparte. |
| Super + V | El compositor intercepta la tecla y la anota en `cairn-keys` (`Hotkey::Clipboard`), como las teclas Fn. |

## Pruebas

```sh
CARGO_TARGET_DIR=/tmp/cairn-target cargo test -p cairn-shell --offline --lib clipboard
CARGO_TARGET_DIR=/tmp/cairn-target cargo test -p cairn-shell --offline --lib control_panel
CARGO_TARGET_DIR=/tmp/cairn-target cargo test -p cairn-compositor --offline --lib clipboard
python3 scripts/testbed_clipboard.py
```

`testbed_clipboard.py` abre una terminal (`foot`) que copia dos textos con
OSC 52, comprueba que el compositor los recoge y el escritorio los recibe, abre
el historial con Super + V ([historial.png](historial.png)), busca «prim»
([busqueda.png](busqueda.png)), pulsa Intro y pega con Ctrl + Mayús + V en otra
terminal: lo pegado es exactamente la entrada elegida. La misma prueba cubre el
aviso de actualizaciones (ver `docs/updates/README.md`). Resultado en
[testbed.json](testbed.json) y [testbed.log](testbed.log).

## Pegar capturas en programas de terminal

Ctrl+V llega al programa para que Codex y Claude puedan leer imágenes del
portapapeles. Ctrl+Mayús+V pega texto mediante foot. Si foot consume Ctrl+V
como `clipboard-paste`, solo intenta pegar texto y el programa nunca recibe
el atajo para consultar el PNG.

El 22 de diciembre de 2026 se comprobó en la sesión física que el compositor
entrega `image/png` con 390.784 bytes y firma PNG válida. La configuración
corregida pasa `foot --check-config`. Registros en [image-paste.log](image-paste.log)
y límites en [image-paste.json](image-paste.json). Se puede repetir la lectura,
después de realizar una captura, con:

```sh
cargo build --offline -p cairn-shell --features wayland-layer-shell --example clipboard_probe
timeout 8 build/cargo/debug/examples/clipboard_probe
```

El cambio de configuración requiere abrir una terminal nueva. El historial
visual del escritorio continúa mostrando solo texto.

## Límites del historial

- Solo texto. Las imágenes copiadas se pegan con normalidad, pero no entran en
  el historial.
- Si la app que copió se cierra, lo copiado desaparece del portapapeles (como en
  cualquier Wayland), pero sigue en el historial: elegirlo lo vuelve a poner.
