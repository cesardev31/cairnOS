# CairnOS — plan por fases

## Objetivo y decisiones iniciales

Distribución Linux independiente, construida desde fuentes upstream, con escritorio Wayland propio e identidad visual tomada de `cairn-desktop-src/cairn`. CachyOS será la máquina de construcción, no la base ni el repositorio de paquetes del sistema resultante.

Rust será el lenguaje preferido para componentes propios. Linux, libc, Mesa, firmware y otras piezas externas conservarán sus lenguajes originales. No se pretende reescribir todo el ecosistema.

Arquitectura inicial propuesta: x86_64, UEFI, glibc por compatibilidad con aplicaciones, compositor basado en Smithay y servicios propios en Rust donde aporte valor. Validar estas elecciones con una prueba pequeña antes de comprometer la interfaz completa. No sustituir React por un toolkit Rust sin comprobar fidelidad, accesibilidad y coste gráfico.

Kernel: usar la última versión estable de kernel.org al iniciar la construcción; fijar versión, firma y configuración en un manifiesto. La consulta del 13 de diciembre de 2026 indica 7.3.8. Actualizaciones posteriores entrarán por validación, no cambiarán silenciosamente una compilación.

## Fases e hitos

| Fase | Hitos | Condición para cerrar |
| --- | --- | --- |
| 0. Diseño y recursos | Inventariar CPU, GPU, KVM, RAM y disco; verificar herramientas instaladas; catalogar pantallas, tokens y animaciones; guardar capturas y referencias de movimiento; elegir presupuesto de almacenamiento. | Inventario y contrato visual documentados; arquitectura y límites de construcción definidos. |
| 1. Construcción independiente | Preparar toolchain de bootstrap y sysroot aislado; recetas versionadas, descargas verificadas y registro de licencias; compilar libc y utilidades base sin copiar binarios de CachyOS. | Construcción final sin enlaces accidentales a bibliotecas del host; receta repetible desde un árbol limpio. |
| 2. Primer arranque | Compilar kernel estable mínimo con virtio; preparar initramfs, PID 1 mínimo y consola de rescate con sh; arranque inicial directo en QEMU y después UEFI con cargador. | Arranque, consola y apagado limpios en QEMU con 4096 MiB. |
| 3. Sistema base persistente | Imagen de disco, raíz persistente, usuarios y permisos; /proc, /sys, /dev y /run; supervisión de servicios, registros, red, DNS y reloj; instalar zsh junto a sh. | Inicio sin root para uso normal, conectividad y persistencia tras reiniciar; scripts compatibles con sh y sesión interactiva zsh. |
| 4. Wayland y aceleración | Integrar Mesa, entrada, fuentes y gestión de sesión; compositor Rust basado en Smithay; probar primero anidado y luego DRM/KMS; usar virtio-gpu con aceleración del host en QEMU. | Ventanas Wayland reales, teclado y ratón funcionales; verificar renderizador acelerado y medir tiempos de cuadro. |
| 5. Escritorio Cairn | Prototipo vertical de una ventana, dock e isla; elegir renderizador tras comparar fidelidad y rendimiento; trasladar temas, transparencias, sombras, tipografías, animaciones, espacios y notificaciones. | Comparación visual con las referencias; objetivo inicial de 60 FPS a 1080p en el hardware de prueba, con percentiles de tiempos de cuadro y consumo registrados. |
| 6. Experiencia cotidiana | Conectar ajustes reales de red, audio, Bluetooth, energía y almacenamiento mediante servicios y autorización; archivos, terminal opcional y bienvenida; integrar portales, portapapeles y soporte de aplicaciones. | Completar tareas básicas desde la interfaz sin terminal; sh y zsh disponibles para quien los quiera. |
| 7. Paquetes y actualizaciones | Definir paquetes, dependencias y repositorio propio firmado; instalación y eliminación transaccionales; actualización del sistema y kernel con recuperación; tienda conectada al backend real. | Instalar, actualizar y revertir una actualización fallida sin dejar el sistema inutilizable. |
| 8. Imagen instalable y hardware | Crear imagen live e instalador con previsualización de cambios; probar exclusivamente sobre discos virtuales primero; integrar firmware y drivers del equipo objetivo; evaluar passthrough tras inventariar IOMMU y GPUs. | Instalación completa en VM; prueba live en hardware; instalación física solamente cuando se autorice expresamente. |
| 9. Primera versión | Revisar seguridad, accesibilidad, suspensión y recuperación; probar actualizaciones desde la versión anterior; publicar fuentes, licencias, manifiestos y sumas de verificación. | Imagen candidata reproducible mediante recetas, pruebas documentadas y problemas conocidos publicados. |

## Control del espacio

- Un workspace Cargo y un directorio target compartido por perfil y arquitectura; evitar targets duplicados por componente.
- Empezar con Rust estable, dependencias pequeñas y features explícitas. Node solo para trabajar con el prototipo, no como requisito del sistema final.
- Desarrollo habitual con cargo check; binarios de desarrollo sin símbolos completos e incremental desactivado si prima el espacio. Mantener un perfil de diagnóstico cuando haga falta.
- Compilar release en hitos; separar símbolos de depuración de imágenes distribuibles. Evitar varias versiones de toolchains y targets que no usemos.
- Cachés con límites y limpieza explícita de artefactos regenerables; conservar fuentes propias, manifiestos y versiones necesarias para reconstruir.
- Medir por separado fuentes, toolchain, compilación del kernel, Cargo, rootfs e imágenes. Propuesta inicial: techo de trabajo de 40 GiB, ajustable tras medir; no es una garantía ni incluye el entorno anfitrión ya instalado.
- Disco QEMU qcow2 de capacidad inicial propuesta de 24 GiB, asignación dinámica y número limitado de snapshots. Los 4 GiB de RAM de la VM son independientes de la RAM necesaria para compilar.

## QEMU y hardware real

CPU: KVM y modelo host, con número de vCPU elegido tras el inventario. Continúa siendo una VM aunque ejecute instrucciones mediante la CPU física.

GPU inicial: virtio-gpu con virgl y contexto OpenGL del host cuando esté disponible. Utiliza aceleración de la GPU real mediante un dispositivo virtual; verificar soporte en QEMU, Mesa y el invitado.

GPU directa: VFIO/passthrough requiere IOMMU, grupos adecuados y una GPU que pueda dedicarse al invitado. No asumir que la GPU del escritorio anfitrión puede compartirse por este método. Evaluarlo después, sin cambiar el arranque del PC durante la planificación.

## Referencias

- Kernel estable: https://www.kernel.org/
- QEMU virtio-gpu: https://www.qemu.org/docs/master/system/devices/virtio/virtio-gpu.html
- Referencia visual local: `cairn-desktop-src/cairn/src/App.jsx`, `styles.css`, `brand.mjs` e `islands/`.

## Alcance inmediato

Fase 0 completada: inventario, contrato visual y presupuesto documentados en `docs/phase-0/README.md`. KVM accesible (API 12), aceleración Iris Xe del host verificada, 36 capturas y vídeo de movimiento de 36.16 segundos guardados sin errores JavaScript informados. Vídeo decodificado íntegramente sin errores. Node se resuelve automáticamente mediante NVM para los scripts. Rendimiento del escritorio nativo y aceleración del invitado pendientes de sus fases correspondientes.

Fase 1 completada para el bootstrap C inicial: Binutils, GCC cruzado, cabeceras Linux 7.3.8, glibc, sh/Bash y Coreutils construidos desde fuentes con firmas verificadas. Auditoría de 449 ELF y pruebas funcionales dentro del sysroot aislado correctas. Recetas y manifiestos en `docs/phase-1/README.md`. Runtimes para Rust std/C++ y toolchain nativa del invitado pendientes de su integración posterior.

Fase 2 completada: Linux 7.3.8-cairn, PID 1 en Rust sin std, initramfs propio y GRUB EFI desde fuentes. Cuatro pruebas correctas con KVM, CPU host, 4096 MiB y cuatro vCPU: directo/UEFI, automático/interactivo, con apagado limpio. Cargo ocupa aproximadamente 1.25 MiB y el trabajo acumulado 6.22 GiB. Evidencia y comandos en `docs/phase-2/README.md`. La fase 3 todavía no comenzó.
