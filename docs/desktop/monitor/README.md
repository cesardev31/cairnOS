# Monitor del sistema

Organizado como el Administrador de tareas de Windows, con el estilo de CairnOS:

- **Procesos** (`procesos.png`): procesos con el mismo nombre y dueño en una fila
  (`brave (20)`), separados en «Tus apps y procesos» y «Procesos del sistema». Las
  columnas CPU, Memoria y Disco muestran arriba el total del equipo, ordenan al pulsarlas
  y tiñen cada celda según lo que gasta. «Finalizar tarea» envía SIGTERM por pidfd a
  todos los procesos de la fila, solo si son de la cuenta y no son de la sesión.
- **Rendimiento** (`rendimiento.png`): CPU, Memoria, Disco y Red con minigráfica a la
  izquierda; a la derecha, el gráfico del último minuto y sus datos (modelo de CPU,
  subprocesos, tiempo activo, caché, lectura/escritura, envío/recepción).

Datos: `/proc/stat`, `/proc/meminfo`, `/proc/cpuinfo`, `/proc/diskstats` (discos con
`/sys/block/*/device`), `/proc/net/dev` (sin `lo`) y `/proc/<pid>/io`, que el kernel solo
deja leer en procesos propios.

Pruebas: `cargo test -p cairn-shell --features fonts --lib monitor`; con
`CAIRN_MONITOR_PREVIEW=<dir>` la prueba `dibuja_procesos_y_rendimiento` guarda las dos
pantallas.
