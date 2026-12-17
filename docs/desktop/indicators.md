# Indicadores de la isla derecha

Mientras hay tareas, cerrar la ventana de la Tienda deja su proceso y la cola en la sesión. Un clic en el indicador abre Descargas. Las tareas pausadas siguen en pausa. La Tienda vuelve a mostrar la ventana si necesita una contraseña o hay un error. Al terminar la cola sin una ventana abierta, el proceso sale. La cola vive en memoria y se pierde al terminar la sesión.

## Integrar una aplicación

Cairn reconoce un subconjunto de [StatusNotifierItem](https://specifications.freedesktop.org/status-notifier-item/latest-single/) en el bus de sesión. La aplicación conserva la conexión mientras mantenga su indicador.

1. Exporta un objeto con interfaz `org.kde.StatusNotifierItem` en una ruta propia, por ejemplo `/MiIndicador`.
2. Publica `Status` como cadena. Usa `Active` para mostrarlo, `NeedsAttention` para señalar actividad y `Passive` para ocultarlo.
3. Publica `Id` y `IconName` como cadenas. Para un icono personalizado ofrece `IconPixmap` de tipo `a(iiay)`, con ancho, alto y bytes ARGB en orden de red. Se prefiere una imagen de 24 px. Se admiten dimensiones de 1 a 256 px.
4. Llama a `RegisterStatusNotifierItem("/MiIndicador")` en el servicio e interfaz `org.kde.StatusNotifierWatcher`, objeto `/StatusNotifierWatcher`. Repite el registro cuando cambie el propietario del servicio.
5. Implementa `Activate(i x, i y)` para el clic. Si falla, el escritorio intenta `ContextMenu(i x, i y)`.

El escritorio consulta los cambios aproximadamente cada segundo y limita los iconos al espacio disponible. No interpreta árboles de menú DBusMenu ni carga código de terceros dentro del shell. Una aplicación aislada necesita acceso al servicio en el bus de sesión.

La prueba `indicator_lifecycle` en `crates/cairn-shell/src/indicators.rs` muestra el registro, la activación y la retirada con un cliente Rust y zbus.

## Tarjeta al señalar el indicador

La Tienda publica el nombre, el estado, el porcentaje, los bytes disponibles y la siguiente tarea mediante Snapshot en org.cairnos.Downloads. Cuando cambia, llama a Refresh en org.cairnos.Indicators y el shell despierta mediante un socket local. La consulta periódica queda como respaldo.

La tarjeta aparece bajo el icono con transición de escala, opacidad y un muelle para el progreso. Respeta Reducir movimiento. Los indicadores de terceros pueden publicar ToolTip con título y descripción. Las descripciones se convierten a texto plano.

## Controles de la tarjeta de descarga

La tarjeta conserva su región de entrada al mover el puntero desde el icono hasta los botones. Pausar, Reanudar y Cancelar llaman a Control en org.cairnos.Downloads con el identificador del proceso y la orden. La Tienda comprueba que sigue siendo la tarea activa antes de actuar. Estas órdenes no presentan la ventana. Los botones solo aparecen mientras la operación admite pausa o cancelación.
