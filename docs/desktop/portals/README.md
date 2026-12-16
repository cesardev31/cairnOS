# Portales

Una app (aislada o no) no abre archivos, enlaces ni ventanas del sistema por su cuenta: se lo pide a `xdg-desktop-portal`, que reenvía la petición al backend propio `xdg-desktop-portal-cairn`. La respuesta siempre depende de la persona.

```
app ── org.freedesktop.portal.* ──> xdg-desktop-portal ── impl.portal.* ──> xdg-desktop-portal-cairn ──> cairn-dialog
```

- `cairn-dialog` es un proceso por petición, dibujado con el mismo motor que Ajustes. Si la app cancela, su ventana se cierra; si falla, las demás peticiones siguen.
- Los archivos elegidos llegan a las apps aisladas por `xdg-document-portal` (FUSE): ven ese archivo y no la carpeta.

| Interfaz | Qué hace |
| --- | --- |
| `FileChooser` | Abrir (uno, varios, carpeta), guardar con aviso antes de reemplazar, filtros por nombre y tipo |
| `AppChooser` | «Abrir con»; «Usar siempre» se guarda en `~/.config/mimeapps.list` |
| `Access` | Pregunta de permiso; Intro no lo concede |
| `ScreenCast` | Compartir la pantalla o una ventana (`../media/README.md`) |
| `Screenshot` | Captura en Imágenes, con pregunta cada vez |
| `Notification` | Avisos en la isla dinámica; el clic vuelve a la app |
| `Settings` | Tema, acento y movimiento de Ajustes, con cambios en vivo |

## Programas setuid

`fusermount3` es, junto a `sudo`, el único setuid: monta FUSE sin privilegios. Lo comprueban `tests/guest/security-root.sh` y `security-user.sh`.

## Límites

- Las listas extra que una app puede añadir al selector (`choices`) no se muestran: se responde su valor inicial.
- El selector no muestra miniaturas de imágenes.
- `xdg-desktop-portal` se compila sin GStreamer, así que rechaza los avisos con sonido propio (`patches/xdg-desktop-portal-sin-gstreamer.patch`).

## Prueba

`cargo test -p xdg-desktop-portal-cairn` cubre el backend con un diálogo simulado. `python3 scripts/testbed_session.py --portals` abre el escritorio en la máquina de prueba y maneja los diálogos reales con ratón y teclado; resultado en `portals.json`, registro en `portals.log` y capturas junto a este archivo.
