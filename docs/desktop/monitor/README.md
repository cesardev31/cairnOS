# Monitor del sistema

Aplicación nativa `cairn-monitor`, basada en el Monitor del prototipo de escritorio. Tarjetas y gráficas de CPU/memoria del último minuto, memoria disponible, caché, intercambio, tiempo activo y procesos reales. La pestaña Procesos permite buscar nombre/PID, ordenar por CPU o RAM y solicitar cierre con confirmación. Ctrl+F enfoca la búsqueda; Esc descarta una confirmación.

Lee `/proc` en un hilo independiente cada segundo. CPU de procesos se expresa como porcentaje de la capacidad total del equipo. La memoria global usa MemTotal menos MemAvailable; la columna por proceso es RSS y puede contener páginas compartidas, por lo que no se suma para calcular la memoria global.

El montaje de proc mantiene hidepid=2 y permite lectura de estadísticas al grupo procmon (26). Solo Monitor se instala setgid con ese grupo; no hay miembros adicionales. Así puede listar servicios del sistema sin ejecutar la interfaz como root. Cerrar procesos depende de su UID real y usa pidfd con comprobación de identidad para evitar reutilización de PID. Se protegen el propio monitor, PID 1 y componentes de la sesión; no se eleva para terminar procesos de otras cuentas.

Verificación: `cargo test -p cairn-shell --features wayland-layer-shell --lib`, con pruebas del análisis de stat (incluidos nombres con paréntesis) y unidades de memoria. `python3 scripts/testbed_monitor.py` abre la interfaz en la VM, obtiene una muestra real con más de 40 procesos, busca sleep y lo termina tras confirmar. Capturas y resultados en este directorio. La aplicación se distribuye con `org.cairnos.Monitor.desktop` y aparece en Aplicaciones.
