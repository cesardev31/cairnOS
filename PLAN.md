# CairnOS — plan por fases

## Objetivo y decisiones iniciales

Distribución Linux independiente, construida desde fuentes upstream, con escritorio Wayland propio e identidad visual tomada de `cairn-desktop-src/cairn`. En macOS Intel, la construcción se ejecuta en Debian x86_64 mediante Colima; Linux puede usar el mismo contenedor. El anfitrión no es la base ni el repositorio de paquetes del sistema resultante.

Rust será el lenguaje preferido para componentes propios. Linux, libc, Mesa, firmware y otras piezas externas conservarán sus lenguajes originales. No se pretende reescribir todo el ecosistema.

Arquitectura inicial propuesta: x86_64, UEFI, glibc por compatibilidad con aplicaciones, compositor basado en Smithay y servicios propios en Rust donde aporte valor. Validar estas elecciones con una prueba pequeña antes de comprometer la interfaz completa. No sustituir React por un toolkit Rust sin comprobar fidelidad, accesibilidad y coste gráfico.

Kernel: usar la última versión estable de kernel.org al iniciar la construcción; fijar versión, firma y configuración en un manifiesto. La consulta del 13 de diciembre de 2026 indica 7.3.8. Actualizaciones posteriores entrarán por validación, no cambiarán silenciosamente una compilación.

## Fases e hitos

| Fase | Hitos | Condición para cerrar |
| --- | --- | --- |
| 0. Diseño y recursos | Inventariar CPU, GPU, KVM, RAM y disco; verificar herramientas instaladas; catalogar pantallas, tokens y animaciones; guardar capturas y referencias de movimiento; elegir presupuesto de almacenamiento. | Inventario y contrato visual documentados; arquitectura y límites de construcción definidos. |
| 1. Construcción independiente | Preparar toolchain de bootstrap y sysroot aislado; recetas versionadas, descargas verificadas y registro de licencias; compilar libc y utilidades base sin copiar binarios del anfitrión. | Construcción final sin enlaces accidentales a bibliotecas del host; receta repetible desde un árbol limpio. |
| 2. Primer arranque | Compilar un kernel estable con controladores genéricos y específicos de las plataformas objetivo; preparar initramfs, PID 1 mínimo y consola de rescate con sh; validar directo y UEFI en el banco de pruebas. | Arranque, consola y apagado limpios con 4096 MiB en el testbed. |
| 3. Sistema base persistente | Imagen de disco, raíz persistente, usuarios y permisos; /proc, /sys, /dev y /run; supervisión de servicios, registros, red, DNS y reloj; instalar zsh junto a sh. | Inicio sin root para uso normal, conectividad y persistencia tras reiniciar; scripts compatibles con sh y sesión interactiva zsh. |
| 4. Wayland y aceleración | Integrar Mesa, entrada, fuentes y gestión de sesión; compositor Rust basado en Smithay; probar primero anidado y luego DRM/KMS en Intel y AMD; validar controladores de gráficos virtuales solo en el testbed. | Ventanas Wayland reales, teclado y ratón funcionales; verificar renderizador acelerado y medir tiempos de cuadro. |
| 5. Escritorio Cairn | Prototipo vertical de una ventana, dock e isla; elegir renderizador tras comparar fidelidad y rendimiento; trasladar temas, transparencias, sombras, tipografías, animaciones, espacios y notificaciones. | Comparación visual con las referencias; objetivo inicial de 60 FPS a 1080p en el hardware de prueba, con percentiles de tiempos de cuadro y consumo registrados. |
| 6. Experiencia cotidiana | Conectar ajustes reales de red, audio, Bluetooth, energía y almacenamiento mediante servicios y autorización; archivos, terminal opcional y bienvenida; integrar portales, portapapeles y soporte de aplicaciones. | Completar tareas básicas desde la interfaz sin terminal; sh y zsh disponibles para quien los quiera. |
| 7. Paquetes y actualizaciones | Usar pacman y un repositorio propio firmado compatible con Arch; instalación y eliminación transaccionales; actualización del sistema y kernel con recuperación; tienda conectada al backend real. | Instalar, actualizar y revertir una actualización fallida sin dejar el sistema inutilizable. |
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

CPU del testbed: KVM y modelo host en Linux; HVF y modelo host en macOS. La aceleración es obligatoria; nunca recurrir a TCG. Continúa siendo una VM aunque ejecute instrucciones mediante la CPU física.

El kernel debe incluir i915 para Intel y los controladores DRM de AMD aplicables al equipo objetivo. El compositor y sus servicios detectarán capacidades DRM/KMS reales; no asumirán GPU virtio ni una GPU virtual.

GPU directa: VFIO/passthrough requiere IOMMU, grupos adecuados y una GPU que pueda dedicarse al invitado. No asumir que la GPU del escritorio anfitrión puede compartirse por este método. Evaluarlo después, sin cambiar el arranque del PC durante la planificación.

## Referencias

- Kernel estable: https://www.kernel.org/
- Detalles del testbed: `docs/testbed/README.md`.
- Referencia visual local: `cairn-desktop-src/cairn/src/App.jsx`, `styles.css`, `brand.mjs` e `islands/`.

## Alcance inmediato

Fase 0 completada: inventario histórico de CachyOS, contrato visual y presupuesto documentados en `docs/design/README.md`. Ese inventario verificó KVM e Iris Xe; también se conservan 36 capturas y vídeo de movimiento de 36.16 segundos. La construcción también se validó desde macOS Intel con Colima y HVF. La sesión actual vuelve a ejecutarse en Linux con KVM; véanse las validaciones DRM físicas de Intel más abajo.

Fase 1 completada para el bootstrap C inicial: Binutils, GCC cruzado, cabeceras Linux 7.3.8, glibc, sh/Bash y Coreutils construidos desde fuentes con firmas verificadas. Auditoría de 456 ELF y pruebas funcionales dentro del sysroot aislado correctas. Recetas y manifiestos en `docs/bootstrap/README.md`. Runtimes para Rust std/C++ y toolchain nativa del invitado pendientes de su integración posterior.

Fase 2 completada: Linux 7.3.8-cairn, PID 1 en Rust sin std, initramfs propio y GRUB EFI desde fuentes. Las pruebas directas y UEFI pasaron con 4096 MiB y cuatro vCPU; aceleradores y evidencias del testbed están en `docs/testbed/README.md`. El sistema mantiene virtio como un conjunto de controladores entre SATA, NVMe, red y gráficos Intel/AMD reales.

Fase 3 completada: raíz ext4 localizada por UUID, userspace persistente con ncurses, zsh y BusyBox, permisos y aislamiento, registro, DHCP, DNS, ntpd y apagado de solo lectura. `make test-base` pasó seed y verify; ambas ejecuciones probaron resolución DNS, conexión TCP y reloj UTC para el usuario sin root, y preservación de datos entre reinicios. Comandos y resultados están en `docs/base/README.md` y `docs/testbed/`.

Entorno de construcción actual: Linux x86_64, con `/dev/kvm` disponible. La ruta macOS probada usa Colima con perfil `default`, arquitectura x86_64, cuatro CPU y 10 GiB para compilar. El trabajo del proyecto conserva un máximo de 40 GiB; el testbed usa 4096 MiB y cuatro vCPU.

## Estado de integración y trabajo adelantado

La fase 3 conserva sus pruebas de cierre en `docs/base/` y `docs/testbed/`. La fase 4 queda cerrada en Intel: criterios cumplidos en el banco de pruebas y en DRM/KMS físico sobre la Iris Xe. La validación física AMD queda pendiente por falta de equipo. La fase 8 tiene ya un medio live y un instalador gráfico probados sobre discos virtuales; eso no cierra la instalación física ni los criterios de seguridad. La existencia de código posterior no cierra criterios de otras fases.

| Fase | Avance existente | Pendiente para cerrar |
| --- | --- | --- |
| 4. Wayland y aceleración | Pila gráfica desde fuentes verificadas (Mesa iris/radeonsi/virgl/softpipe, libinput, seatd, eudev, fuentes) en `images/cairn-graphics.ext4`. Compositor con backend DRM/KMS completo (conector, modo, GBM, page flips, VT, DMA-BUF) y cliente propio `cairn-wayland-check`. `make test-graphics-image` pasa: virgl sobre Iris Xe, 600 cuadros, page flips medidos, teclado, ratón, pausa/reactivación de sesión y ventana visible en captura. Prueba anidada y pruebas base siguen pasando. | DRM/KMS físico en Intel validado (`docs/graphics/hardware-intel/`). Pendiente: AMD cuando haya un equipo, y el kernel propio en hardware real (imagen live, fase 8). |
| 5. Escritorio Cairn | `cairn-theme` y `cairn-shell`: tokens, tipografía, movimiento, dock, isla, ventanas, espacios y notificaciones; comparación de renderizadores documentada. En curso: el compositor implementa `wlr-layer-shell` y `cairn-shell` dibuja el fondo «Lago alpino», el dock con iconos lucide, la isla con reloj y el marco de ventana del servidor (`xdg-decoration`: cabecera, semáforo, mover, maximizar, minimizar y redimensionar por bordes y esquinas) dentro de CairnOS; menús contextuales de aplicaciones, fondo y dock, con cierre por clic fuera o Escape en el shell. Las apps del sistema son programas libres independientes lanzados desde el dock; la Terminal es foot Archivos es Thunar sobre GTK3 Wayland y Navegador es Brave (binario oficial firmado, excepción documentada) (`docs/apps/README.md`), con vidrio desenfocado en el compositor (`ext-background-effect-v1` y dual Kawase). El tema Cairn incluye 27 cursores, con variantes de texto, enlace, arrastre y redimensionado. El dock recibe ventanas y estados reales mediante `wlr-foreign-toplevel-management-v1`: activa y restaura ventanas existentes, conserva la opción de nueva ventana y actualiza los indicadores al cerrar. La captura DRM la verifica `make test-graphics-image` (`docs/desktop/README.md`). | Resto de apps del sistema (Fotos, Código, Notas, Calculadora, Monitor, Ajustes), completar el marco (recorte y esquinas inferiores del contenido), ventana de bienvenida, barra superior, widgets, espacios y notificaciones en pantalla; comparación con referencias y medición a 1080p en banco de pruebas y en la Iris Xe física. |
| 6. Experiencia cotidiana | `cairn-settingsd`, cliente del shell, bandeja, portapapeles, bienvenida, archivos y backend `xdg-desktop-portal-cairn` con configuración D-Bus. Recetas de fuentes de servicios de escritorio. | Construcción e integración de los servicios en CairnOS, autorización y tareas reales desde la sesión gráfica; validar portales con aplicaciones. Los mocks y pruebas P2P no sustituyen esta integración. |
| 8. Imagen instalable y hardware | Medio live con asistente gráfico de instalación (`crates/cairn-installer` y `cairn-onboarding`): nueve pasos, selección de disco en modo sencillo o avanzado, cuenta sin root, preferencias, confirmación con token y manifiesto verificado. Instala GPT con EFI FAT32 y raíz ext4 por UUID en discos virtuales, y arranca por UEFI sin el medio original. `make test-installation` pasa ambos modos con 20 comprobaciones cada uno (`docs/install/README.md`). | Instalación física cuando se autorice expresamente; cifrado, Secure Boot, conservación de particiones existentes y prueba del medio live por UEFI en hardware real. |

Orden inmediato: completar la fase 5, con estas entregas verificables:

1. **Gestión de ventanas y dock:** minimizar desde el semáforo, restaurar desde el icono, seleccionar una ventana en el menú del dock y reflejar apertura/cierre sin lanzar instancias duplicadas. Completado en el banco de pruebas; prueba de integración registrada en `docs/graphics/drm-testbed.json`. Ampliado: animaciones de minimizar, restaurar y maximizar; dock con apps fijadas, apps abiertas sin fijar, reordenar y quitar arrastrando; lanzador con buscador, y vistas previas de ventanas con `ext-image-copy-capture-v1` (`docs/desktop/README.md`).
2. **Ventana de bienvenida real:** convertir los modelos de `cairn-shell/src/welcome.rs` en un cliente Wayland ejecutable y accesible desde el escritorio. No presentar pasos de red, usuario o privacidad como efectivos hasta conectarlos a servicios reales.
3. **Marco y navegación:** recortar el contenido con esquinas inferiores, integrar la barra superior y sus menús y conectar espacios de trabajo reales al compositor. Los modelos de espacios aún no gobiernan las ventanas Wayland.
4. **Avisos y widgets:** dibujar notificaciones reales y conectarlas a D-Bus; integrar widgets e isla con datos de los servicios. Los modelos existentes no equivalen a una sesión integrada.
5. **Aplicaciones:** integrar Fotos, Código, Notas, Calculadora, Monitor y Ajustes, con fuentes verificadas, manifiestos y licencias; comprobar sus entradas del dock y tareas básicas.
6. **Validación visual y rendimiento:** comparar con las referencias, medir cuadros y consumo a 1080p en el banco de pruebas y en la Iris Xe física; repetir las interacciones nuevas en hardware real.

El escritorio sigue abierto: las entregas 2–6 no están cerradas. Las pruebas sobre bibliotecas del anfitrión son pruebas de desarrollo; no constituyen artefactos distribuibles de CairnOS.

En paralelo, el medio instalable ya cubre el recorrido completo sobre discos virtuales: el asistente explica el borrado, permite elegir el disco en modo sencillo o avanzado, crea la cuenta y las preferencias y solo escribe después de una confirmación ligada al plan revisado. La instalación física, el cifrado, Secure Boot y la conservación de particiones existentes siguen fuera de lo validado. Los detalles están en `docs/install/README.md`.

Validación del 14 de diciembre de 2026 en Linux: se corrigió la compilación de ambos backends y pasó `cargo check -p cairn-compositor --all-features`. Pasaron seis pruebas unitarias del compositor y la prueba anidada de ocho segundos con `es2gears_wayland`, buffers y callbacks reales. Evidencias y límites en `docs/graphics/nested-validation.json` y `docs/graphics/README.md`. Esta fue la primera validación funcional anidada; las validaciones DRM posteriores completaron los criterios de la fase 4 en Intel.

Validación DRM en el banco de pruebas, 14 de diciembre de 2026: la imagen gráfica arrancó con KVM, virtio-gpu y virgl sobre la Iris Xe del anfitrión. `cairn-session` presentó por DRM/KMS sin root a 1280x800, con intervalos de page flip p50 de 13,3 ms. El cliente propio recibió 600 callbacks, teclado y ratón, y la sesión sobrevivió a un cambio de VT. Una segunda pasada con scanout 2D capturó la ventana en pantalla. Para conseguirlo se corrigieron inotify y virtio-gpu KMS en el kernel, permisos de udev y `/run/user`, y la pérdida de maestro DRM durante el cambio de VT. Evidencias en `docs/graphics/drm-testbed.json` y `docs/graphics/README.md`.

Validación DRM física en Intel, 14 de diciembre de 2026: `scripts/hardware_drm.py`, desde un TTY libre del PC, ejecutó el compositor y el cliente del sysroot de CairnOS sobre la Iris Xe real (panel 1366x768). El renderer fue Mesa iris por hardware. El cliente completó 1200 cuadros y recibió teclado y ratón. Los page flips tuvieron p50 16,665 ms y máximo 16,868 ms, ligados al refresco de 60 Hz sin vblanks perdidos. El contador `dropped_frames` solo compara estrictamente con 16,667 ms. Esta prueba usa el kernel del anfitrión; el kernel propio en hardware real queda para la imagen live.

Validación de gestión de ventanas, 14 de diciembre de 2026: pasaron 43 pruebas unitarias, la prueba anidada con 600 callbacks y las dos pasadas de `make test-graphics-image`. En la acelerada se comprobó minimizar Terminal, restaurarla desde el dock, activarla de nuevo sin otra instancia, cerrarla y volver a abrirla; los indicadores siguieron cada cambio. La pasada 2D comprobó los píxeles de ventana y menú y el apagado limpio. Evidencias en `docs/desktop/input-unit-tests.json`, `docs/graphics/nested-validation.json` y `docs/graphics/drm-testbed.json`. Estas interacciones nuevas aún no se han repetido en hardware físico.

Validación del dock, el lanzador y las animaciones, 14 de diciembre de 2026: pasaron 79 pruebas unitarias del compositor y el shell, y `make test-graphics-image` superó 62 comprobaciones en la pasada acelerada y 6 en la de scanout 2D. En la acelerada se abrió el lanzador, se buscó y se cerró; se mostró la vista previa capturada de la Terminal y se activó con un clic; se reordenó el dock y se quitó Fotos arrastrando, y el orden quedó guardado; minimizar, restaurar y maximizar se animaron, y el navegador mostró el icono propio de Brave. Evidencias en `docs/desktop/README.md`, `docs/desktop/input-unit-tests.json` y `docs/graphics/drm-testbed.json`. Falta repetirlo en hardware físico.

Validación de instalación en disco virtual, 14 de diciembre de 2026: `make test-installation` recorrió el asistente en los modos sencillo y avanzado, instaló en un disco de 24 GiB y arrancó el disco instalado por UEFI sin el medio original. Cada modo pasó 20 comprobaciones: el disco permaneció intacto antes de confirmar, las tablas GPT y sus copias cuadraron, la raíz ocupó su partición, el UUID del kernel coincidió con el instalado, la cuenta nueva inició sesión, las preferencias persistieron y el apagado dejó la raíz en solo lectura. Pasaron 49 pruebas unitarias. La instalación física, el cifrado, Secure Boot y la conservación de particiones existentes siguen pendientes. Evidencias y límites en `docs/install/README.md`.
