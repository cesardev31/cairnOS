<p align="center"><img src="website/assets/mark.svg" width="88" alt="CairnOS"></p>
<h1 align="center">CairnOS</h1>
<p align="center"><strong>Tu PC. Tu ritmo.</strong></p>
<p align="center">[English](README.md) · [Español](README.es.md)</p>

Una distribución Linux independiente, construida desde fuentes upstream verificadas, con compositor Wayland y escritorio propios desarrollados en Rust. En desarrollo activo y utilizada a diario en hardware real.

<p align="center"><a href="https://cairnos.cesadev.workers.dev/">Web</a> · <a href="https://github.com/cesardev31/cairnOS/releases/tag/usb-live">Descargar ISO live</a> · <a href="docs/ARCHITECTURE.md">Explorar la arquitectura</a></p>

![Escritorio](docs/updates/shared-x11-desktop.png)

## Un escritorio con carácter propio

El dock, la isla dinámica, las notificaciones, los ajustes y la tienda forman parte del mismo escritorio. El destino de CairnOS es tu PC: arranque UEFI, almacenamiento físico y aceleración por hardware.

![Terminal con tres pestañas](docs/desktop/tabs/terminal-3-tabs.png)

<table><tr><td><img src="docs/apps/notes/notes.png" alt="Notas con carpetas y listas" width="520"></td><td><img src="docs/desktop/monitor/rendimiento.png" alt="Monitor del sistema" width="520"></td></tr></table>

*Capturas recientes del desarrollo: escritorio, pestañas de la Terminal, Notas y Monitor del sistema. La interfaz sigue evolucionando.*

## La experiencia empieza antes del escritorio

Un menú UEFI propio, escrito en **Tarn**, reúne CairnOS y los demás sistemas instalados con la misma identidad visual del escritorio. Busca los cargadores en las carpetas EFI de los discos al arrancar, sin mantener una lista manual ni escribir en los discos de otros sistemas.

![Menú de arranque múltiple de CairnOS mostrando CairnOS y CachyOS](docs/boot/menu.png)

Elige el sistema con el teclado; CairnOS arranca automáticamente a los cinco segundos si no pulsas una tecla. CairnOS conserva su recuperación mediante GRUB y los demás sistemas usan sus propios cargadores. Un pequeño puente en C conecta con la convención de llamada UEFI.

[Diseño, recuperación y validación del menú →](docs/boot/menu.md)

## Por dentro

| | |
| :--- | :--- |
| **Componentes del sistema** | Componentes en Rust dentro de un workspace Cargo común: init, compositor, shell y servicios del sistema. |
| **Herramientas y menú de arranque** | Las herramientas propias de compilación y publicación y el menú UEFI usan Tarn en `tools/`. C conecta con la ABI del firmware cuando hace falta. |
| **Base upstream** | Linux, Mesa, glibc y otros proyectos conservan sus lenguajes originales. CairnOS no pretende reescribir toda la pila en Rust. |
| **Actualizaciones del sistema** | pacman y el repositorio firmado `[cairn]` distribuyen la base. La recuperación del arranque y el rollback de aplicaciones tienen alcances distintos. |
| **Tus programas** | Apps con ventana de Flathub y herramientas de terminal de binarios firmados de Nixpkgs. Se gestionan por cuenta con `cairn`, fuera de la base. |

## Pruébalo desde un USB

La descarga es un prelanzamiento de desarrollo para PC x86_64 con UEFI, sin Secure Boot. La ISO publicada tiene comprobaciones de integridad y del sistema de archivos; **esa compilación concreta todavía no tiene prueba de arranque**. Usar una instalación a diario no valida una ISO recién generada. Lee las notas antes de instalar.

[**Descargar ISO live ↗**](https://github.com/cesardev31/cairnOS/releases/download/usb-live/cairnos.iso) · [Suma de comprobación](https://github.com/cesardev31/cairnOS/releases/download/usb-live/cairnos.iso.sha256) · [Guía de USB e instalación](docs/usb/README.md)

Grabar una imagen en un USB borra su contenido. Haz copia de tus datos y comprueba el dispositivo de destino.

## Una orden para tus programas

```sh
# Instala una herramienta de terminal
cairn install git

# Instala una app con ventana
cairn install org.mozilla.firefox

# Busca una aplicación
cairn search editor

# Actualiza tus programas
cairn update

# Actualiza CairnOS
cairn system

# Deshace el último cambio de programas de terminal
cairn rollback

# Libera espacio y olvida versiones anteriores; elimina el historial de rollback
cairn clean
```

[Órdenes de compilación y pruebas](docs/programs/README.md)

## Compilar y contribuir

Empieza por [PLAN.md](PLAN.md) y [la arquitectura](docs/ARCHITECTURE.md). Los componentes del sistema viven en `crates/`; las herramientas propias, en `tools/`.

En un equipo de desarrollo con CairnOS instalado:

```sh
make host-tools
make test-host-tools
build/host/bin/publish --check
```

Esto prepara la toolchain upstream y comprueba la publicación del escritorio sin subir una release. Compilar el kernel, las dependencias gráficas o una imagen completa requiere además los prerrequisitos documentados del builder.

[Guía de toolchain](docs/toolchain/README.md) · [Reglas del proyecto](AGENTS.md)

## Evidencia antes que promesas

Cada subsistema conserva comandos, registros y resultados JSON en `docs/`. El soporte de hardware y las validaciones se refieren al equipo registrado; una captura o una prueba unitaria no demuestran soporte universal.

[Gráficos y hardware](docs/graphics/README.md) · [Aplicaciones](docs/apps/README.md) · [Energía](docs/energy/README.md) · [Validación de la ISO](docs/usb/publication/README.md)

¿Encontraste un fallo? Incluye el hardware, la versión en ejecución y los pasos para reproducirlo en una [incidencia](https://github.com/cesardev31/cairnOS/issues).

## Licencias

Las licencias upstream se registran junto a los manifiestos de fuentes y en los directorios de licencias de cada subsistema dentro de `docs/`. Consulta los avisos del componente correspondiente.
