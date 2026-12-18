# Monitor del sistema

Organizado como el Administrador de tareas de Windows, con el estilo de CairnOS:

- **Procesos** (`procesos.png`): procesos con el mismo nombre y dueño en una fila
  (`brave (20)`), separados en «Tus apps y procesos» y «Procesos del sistema». Las
  columnas CPU, Memoria y Disco muestran arriba el total del equipo, ordenan al pulsarlas
  y tiñen cada celda según lo que gasta. «Finalizar tarea» envía SIGTERM por pidfd a
  todos los procesos de la fila, solo si son de la cuenta y no son de la sesión.
- **Rendimiento**: lista a la izquierda con CPU, Memoria, cada disco físico (`Disco 0
  (nvme0n1)`, `Disco 1 (sda)`) y cada adaptador de red (Wi-Fi, Ethernet), cada uno con su
  minigráfica. A la derecha, el gráfico del último minuto y sus datos:
  - CPU (`rendimiento.png`, `nucleos.png`): «General» o «Por núcleo» (un gráfico por
    procesador lógico, como «Procesadores lógicos» en Windows); uso, velocidad actual,
    procesos, subprocesos, temperatura y tiempo activo; velocidad base y máxima, sockets,
    núcleos, procesadores lógicos y cachés L1/L2/L3.
  - Memoria (`memoria.png`): en uso, disponible, en caché, intercambio y composición.
  - Disco (`disco.png`): tiempo activo, lectura, escritura, capacidad, tipo y dispositivo.
  - Red: envío, recepción, adaptador, estado y dirección IPv4.

Datos: `/proc/stat` (también por procesador), `/proc/meminfo`, `/proc/cpuinfo`,
`/sys/devices/system/cpu` (velocidad y cachés), `/sys/class/hwmon` (temperatura),
`getifaddrs` (IPv4), `/proc/diskstats` (discos con
`/sys/block/*/device`), `/proc/net/dev` (sin `lo`) y `/proc/<pid>/io`, que el kernel solo
deja leer en procesos propios.

Pruebas: `cargo test -p cairn-shell --features fonts --lib monitor`; con
`CAIRN_MONITOR_PREVIEW=<dir>` la prueba `dibuja_procesos_y_rendimiento` guarda las dos
pantallas.

Las capturas se generaron en el portátil de pruebas (i5-1135G7: 4 núcleos, 8 lógicos,
L1 320 KB, L2 5 MB, L3 8 MB; NVMe CT500P2SSD8 y SATA KINGSTON SA400S3). Su kernel no
tiene `coretemp`, así que la temperatura sale «—».
