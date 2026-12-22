# Inventario y recursos

> El prototipo web y los scripts que lo capturaban se retiraron el 2026-12-22. Las capturas y la grabación de `references/` se conservan; lo que sigue es el registro de cómo se hicieron.

Inventario, decisiones, referencias estáticas, grabación de movimiento y aceleración gráfica del host documentados. Los FPS del escritorio se medirán en el entorno gráfico nativo.

## Cierre

Grabación recibida: references/motion/cairn-motion.webm, 36.16 segundos, VP8, 1920×1080, aproximadamente 3.3 MiB. motion-report.json indica completed=true y errors=[] con siete grupos de interacciones registrados. FFmpeg decodificó el archivo completo sin errores; video-manifest.json conserva su SHA-256. La galería incorpora el reproductor. Esta verificación técnica no acredita fidelidad temporal exhaustiva ni rendimiento de la GPU: el navegador usó SwiftShader. La comparación perceptual y los tiempos de cuadro del port nativo siguen pendientes.

Se conservan los informes históricos de los intentos anteriores como contexto; las listas de pendientes siguientes describen el estado de cada intento, y este cierre determina el estado actual.

## Resultado de la captura local

El recorrido terminó con 36 PNG y cero errores JavaScript informados. Se verificaron firmas PNG, dimensiones (1920×1080 y una escena de 1366×768) y hashes SHA-256 en references/screenshots-manifest.json. Galería local: references/index.html. Se inspeccionaron visualmente escritorio oscuro, apariencia clara y Ajustes; no se afirma una revisión visual exhaustiva de las 36 escenas.

Las referencias ocupan unos 12 MiB; build/ ocupa unos 571 MiB. El navegador de captura usó SwiftShader por software. Esto no impide utilizar las imágenes como referencia, pero no acredita rendimiento gráfico.

El diagnóstico independiente del host sí confirma Mesa Intel Iris Xe, direct rendering Yes, Accelerated yes y OpenGL 4.6. EGL también detecta Iris Xe en Wayland y GBM. La enumeración de llvmpipe como dispositivo adicional no significa que el escritorio esté usándolo.

videoEnabled=false: no se generaron grabaciones. Los parámetros de animación están documentados en visual-contract.md; falta preservar referencias temporales antes de cerrar estrictamente ese objetivo.

Para completar movimiento, ejecutar `python3 scripts/record_reference_motion.py`. Reutiliza Chromium, el HTML construido, fuentes locales y FFmpeg del host, sin red ni reinstalaciones. Registra tema/dock, interruptor, magnificación, paneles, isla y ventanas (apertura/maximización/restauración/arrastre/snap/cierre). Guarda motion/cairn-motion.webm, motion-report.json y, si existe ffprobe, media-info.json. No sobrescribe las capturas estáticas. El informe debe indicar completed=true y el vídeo requiere revisión.

La ejecución del agente no pudo arrancar Chromium por una restricción de sockets (setsockopt: Operation not permitted). Por eso la primera grabación efectiva debe hacerse desde la terminal local. Se verificaron la sintaxis de los scripts y la disponibilidad del codificador VP8 de FFmpeg; aún no se afirma éxito del recorrido.

## Comprobación desde la terminal local

El inventario local confirma /dev/kvm accesible y KVM_GET_API_VERSION=12. Están visibles /dev/dri/card1 y /dev/dri/renderD128. El historial de validación del banco de pruebas está en `docs/testbed/`.

No aparecen grupos IOMMU en el informe local; el passthrough sigue pendiente y no es necesario para la ruta inicial de gráficos compartidos.

Node y npm no aparecen en el PATH de la terminal local, aunque sí estaban disponibles para el agente bajo ~/.nvm/versions/node/v26.15.0/bin. Resolver la carga de Node en esa sesión antes de construir el prototipo; no implica reinstalarlo. También faltan cmake, ninja, bc y meson en ese PATH.

## Equipo observado

Intel Core i5-1135G7, x86_64, 4 núcleos y 8 hilos, VT-x; 32 GiB de RAM (31 GiB mostrados por free), aproximadamente 25 GiB disponibles durante la consulta. Partición de 457 GiB con unos 416 GiB libres. Host CachyOS y arranque UEFI visible.

Una GPU PCI detectada: Intel Iris Xe 8086:9a49 con i915. Wi-Fi AX201 con iwlwifi, Ethernet Realtek con r8169, audio Intel con SOF. Estos datos orientan la futura configuración del kernel y firmware, no sustituyen pruebas en hardware.

El kernel previo mostraba i915 y los nodos DRM card1 y renderD128. El entorno del agente no exponía /dev/kvm ni /dev/dri y no mostraba grupos IOMMU; esto no demostraba que faltaran en la sesión del usuario. La configuración del invitado incluye i915 para el equipo objetivo; passthrough queda aplazado.

## Herramientas

Verificadas: Rust/Cargo 1.100.1 estable, único target x86_64-unknown-linux-gnu; Node 26.15.0; Python 3.14.10. Hay GCC, Clang, make, pkg-config, ld, bison, flex, cpio, gpg, xz, patch, sh y zsh.

No encontrados en PATH: cmake, ninja, meson y bc. Son pendientes según las recetas elegidas; no se instalaron. Las bibliotecas de desarrollo Wayland, EGL, GBM, libinput, libudev y xkbcommon responden a pkg-config. Esto acredita disponibilidad para compilar, no que el renderizador funcione.

Rustup ocupa aproximadamente 1.5 GiB, Cargo 21 MiB y el prototipo 420 KiB. No hay node_modules, dist ni lockfile en el prototipo; la caché npm consultada no contiene paquetes. Firefox está instalado, pero no hay navegador automatizado preparado. No se descargaron dependencias ni se generaron capturas.

El informe bruto del agente está en `docs/testbed/inventory-agent.json`; se puede regenerar sin dependencias externas:

```sh
python3 scripts/inspect_host.py > docs/testbed/inventory-local.json
```

Ejecutar ese comando desde la terminal local permitirá comprobar acceso a /dev/kvm mediante su API y visibilidad de /dev/dri. No instala nada ni cambia permisos. La comprobación de renderizado 3D seguirá requiriendo una sesión gráfica y posteriormente el invitado.

## Arquitectura decidida

- Sistema inicial x86_64 con UEFI y glibc; compilación desde fuentes upstream en sysroot aislado. El bootstrap usa herramientas del host, pero el sistema final no reutiliza sus paquetes ni bibliotecas.
- Kernel Linux estable: consulta de kernel.org el 13 de diciembre de 2026 indica 7.3.8. El bootstrap fija esa versión y valida su firma.
- Componentes propios preferentemente Rust. Compositor Wayland basado en Smithay, primero anidado y después DRM/KMS. Smithay aporta los bloques del compositor, no reproduce por sí solo la interfaz ni sus animaciones.
- Toolkit/renderizador de la interfaz pendiente de una prueba visual pequeña al implementar el entorno gráfico. No introducir un motor web permanente ni un toolkit pesado antes de medir fidelidad, accesibilidad y consumo.
- /bin/sh para scripts y rescate; zsh como opción interactiva. La terminal será una aplicación opcional, con interfaces gráficas para tareas habituales.
- Recursos iniciales del banco de pruebas: 4096 MiB, cuatro vCPU y almacenamiento dinámico de 24 GiB. Los parámetros y resultados vigentes se documentan en `docs/testbed/README.md`.

## Espacio y compilación

config/resources.toml define un presupuesto inicial de 40 GiB y un mínimo de 20 GiB libres en el host. Son umbrales de planificación: todavía no existe un supervisor que imponga cuotas o elimine cachés. Un qcow2 de 24 GiB puede crecer hasta su capacidad y romper el presupuesto si no se vigila.

.cargo/config.toml deja preparado un único build/cargo, 4 trabajos, incremental desactivado y perfiles dev/test sin símbolos. Release elimina símbolos de depuración; para investigar fallos se habilitarán explícitamente. No se creó un workspace vacío ni se compiló Rust.

## Pendientes para cerrar

- Completado: `docs/testbed/inventory-local.json` recibido; acceso a KVM API 12 y nodos DRM visibles.
- Completado: renderizado acelerado del host mediante Iris Xe verificado; falta comprobarlo en el invitado.
- Completado: dependencias bloqueadas, fuentes locales y 36 capturas reales guardadas.
- Completado: grabación del recorrido de movimiento y validación de integridad. Medición del coste de transparencias y objetivo de 60 FPS pendientes para el entorno gráfico.

## Herramienta de referencias preparada

Ejecutar desde la raíz del proyecto:

```sh
python3 scripts/prepare_references.py
```

Encuentra Node en PATH o en ~/.nvm sin modificar fish. Copia el prototipo a build/visual-reference/app, instala sus dependencias y genera un lockfile; las siguientes ejecuciones usan npm ci. Descarga las fuentes a esa copia, añade un arranque configurable por URL y prepara Playwright 1.57.0 con un único navegador Chromium. Dependencias, caché npm y navegador quedan dentro de build/, regenerables. No instala paquetes del sistema ni usa sudo. El coste esperado es de cientos de MiB, por medir en la primera ejecución.

Genera PNG, vídeo WebM del recorrido, lockfiles e informe en docs/design/references/. Incluye asistente claro/oscuro, los tres docks, escritorio pequeño, movimiento reducido, paneles, isla y apps Archivos/Ajustes. Solo se consideran generados después de una ejecución correcta y revisión visual. El vídeo es de un navegador headless y no sirve como benchmark de la Iris Xe. Se guarda también la salida local de glxinfo/eglinfo si están disponibles. La licencia y procedencia de las fuentes deben revisarse antes de distribuirlas.

Intento anterior: npm no pudo resolver registry.npmjs.org (EAI_AGAIN). No hay dependencias descargadas ni capturas nuevas en esa ejecución. La sintaxis Python/JavaScript sí fue comprobada. El script completo y sus selectores aún requieren una ejecución con acceso de red; cualquier error queda reflejado en sus informes.

Documentación de la herramienta: https://playwright.dev/docs/browsers

Recuperación de la primera descarga: el ZIP de Chromium 1200 llegó completo y pasó CRC, pero su extracción quedó parcial. Se extrajo con Python en build/recovered-chromium y el script reconoce esta copia mediante un marcador de finalización. En esta ruta se omite el vídeo para no depender de otra descarga de FFmpeg; sigue pendiente grabar las animaciones. Se imprimen los comandos para hacer visible la tarea activa. No se borraron el ZIP ni la instalación parcial del proceso original.

## Fuentes

- https://www.kernel.org/
- https://github.com/Smithay/smithay
