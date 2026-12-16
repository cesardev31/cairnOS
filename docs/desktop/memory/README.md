# Memoria del escritorio

El lanzador, menús y vistas previas cerrados usan un búfer transparente de 1×1, en lugar de retener superficies completas. Los búferes de otro tamaño se destruyen al recibir su liberación. Al terminar la animación de un panel grande se devuelven las páginas ya libres del asignador a Linux con malloc_trim; se conservan las cachés y los búferes vivos. No se ejecuta drop_caches ni se altera la memoria disponible de la VM.

Mismo recorrido de escritorios y lanzador antes de medir; VM 2D 1280×800, KVM, cuatro vCPU y 4096 MiB. Sin Brave ni Monitor abiertos. Shell: 47.4 → 15.7 MiB PSS. Shell y compositor juntos: 154.7 → 111.4 MiB PSS, 28.0 % menos. Memoria global en uso (MemTotal−MemAvailable): 243.9 → 215.7 MiB. Son muestras de esta VM, no una promesa para otros tamaños de pantalla o hardware.

Comandos, valores exactos y hashes en results.json; muestras de /proc en baseline.log y optimized.log. Se repitió la prueba de barra y escritorios tras el cambio (../bar/).

Para mantener el presupuesto del workspace se limpiaron objetos regenerables del bootstrap y artefactos Cargo de desarrollo; se conservaron fuentes verificadas, manifiestos, binarios instalados y los discos/respaldo del usuario.
