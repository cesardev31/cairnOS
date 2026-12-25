# Consumo del escritorio y los servicios en el portátil

Medición en hardware real con Linux 7.3.10-cairn, 8 CPU lógicas, sesión
habitual abierta y Monitor ejecutándose. Dos ventanas de 60 segundos, con 13
muestras separadas por 5 segundos: una con la cuenta de usuario y otra con sudo.
No se cambiaron ajustes, no se cerraron aplicaciones ni se impuso reposo.

## Resultado con acceso a los procesos de root

| Grupo | PSS media | CPU media, un núcleo = 100 % |
| --- | ---: | ---: |
| Escritorio (compositor, shell, sesión, login y portal propio) | 127,8 MiB | 13,65 % |
| Servicios seleccionados (red, audio, D-Bus, dispositivos y servicios Cairn) | 38,6 MiB | 0,05 % |
| Otros hijos de root (bash y observador de actualizaciones cairn) | 1,6 MiB | 0,00 % observado |
| Apps propias abiertas en la selección (Monitor) | 22,4 MiB | 1,42 % |
| Muestreador, separado de los componentes | 1,1 MiB | 0,30 % |

Dentro del escritorio: compositor **96,7 MiB PSS / 9,03 % de un núcleo**;
shell **26,2 MiB / 4,62 %**. Son subconjuntos de la primera fila, no cantidades
para volver a sumar. Escritorio y servicios seleccionados suman **166,4 MiB PSS**
y alrededor del **1,71 % de la capacidad de las ocho CPU lógicas** durante
esta ventana. Ese porcentaje no describe la actividad de todo el ordenador.

Se usa PSS de smaps_rollup para repartir las páginas compartidas, no la suma
RSS como si fueran asignaciones exclusivas. RSS de /proc/pid/stat se conserva
como referencia y puede ser aproximado. Los picos por proceso/grupo y la
cobertura PSS están en system/results.json; todas las muestras seleccionadas de
esa ejecución tenían PSS legible.

## Método y límites

El programa Rust cairn-resource-sample vive en el workspace común. Solo lee
/proc y /etc/os-release y escribe los archivos de evidencia solicitados. No
lee argumentos, títulos, notas, variables de entorno ni contenido de memoria.
Los registros técnicos identifican el ejecutable, PID, UID, grupo, ticks de
CPU, RSS y PSS. El namespace se comprobó desde el anfitrión; el de la app
encerrada es distinto. El usuario ejecutó la captura privilegiada en Terminal
y devolvió sus archivos a cesar para guardarlos en Git.

CPU: diferencia de utime+stime entre muestras del mismo PID y starttime,
dividida por CLK_TCK (100) y el intervalo real. La primera muestra es una base,
no un intervalo de CPU. El tamaño de página comprobado fue de 4096 bytes.
La selección se hace por nombre del ejecutable, no representa todos los
procesos del ordenador. Los hijos de root sin categoría explícita se separan.

**La captura archivada no incluye PID 1** (init), ni procesos breves que nacen
y terminan entre muestras. El muestreador se corrigió después para reconocer
también el nombre init en próximas capturas. Las mediciones archivadas no se
han rellenado ni recalculado con datos inventados. Tampoco atribuyen memoria
de GPU, asignaciones del kernel, caché de archivos ni aplicaciones externas.
No se midió GNOME o KDE en condiciones equivalentes: no es una comparativa.

user/ conserva la medición sin privilegios: los procesos ocultos por permisos
no aparecen, aunque su cobertura PSS entre los visibles sea completa. system/
conserva la medición privilegiada usada para la tabla. No mezclar los intervalos.

## Repetición

```sh
cargo build -p cairn-resource-sample
getconf CLK_TCK
getconf PAGESIZE
sudo build/cargo/debug/cairn-resource-sample docs/desktop/resources/system 100 4096
sudo chown -R "$(id -u):$(id -g)" docs/desktop/resources/system
cargo test -p cairn-resource-sample
```

Ejecutar desde una Terminal del anfitrión CairnOS; dentro de una app aislada,
se puede usar cairn host para la captura de usuario. La repetición sobrescribe
el directorio de salida: elegir otro si se quiere conservar esta referencia.
Comprobaciones de clasificación en tests.log y resultados originales en JSON.
