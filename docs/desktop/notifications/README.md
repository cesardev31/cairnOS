# Abrir notificaciones

El clic en una tarjeta compacta o en Avisos pasa por `open_notice`: restaura
la aplicación identificada con `desktop-entry` (o el nombre resuelto en el
catálogo) y emite `ActionInvoked(id, "default")` si la app anunció esa acción.
La aplicación es quien conoce el mensaje, conversación, pestaña o archivo que
originó el aviso y debe abrir ese destino al recibir la señal.

El servidor conserva si existe una acción default al recibir o reemplazar
cada aviso, y retira ese registro al cerrarlo. No inventa una acción para una
app que no la ofreció ni interpreta enlaces del texto de la notificación.
Sin acción default solo se abre/restaura la app; sin identificación de app,
la acción sigue pudiendo llegar al cliente que envió el aviso.

Validación:

```sh
cargo test -p cairn-shell --features wayland-layer-shell --lib notify_server::tests
```

Se comprueban el marcado del cuerpo y las acciones: clave default válida,
acción alternativa, etiqueta llamada default, pareja incompleta y lista vacía.
El registro está en `actions.log` y el resultado en `actions.json`.
Pendiente validación interactiva con Slack/Brave y una ventana minimizada:
las pruebas no demuestran que una app externa implemente su destino concreto.
El shell en ejecución aún no se ha sustituido con esta corrección.
