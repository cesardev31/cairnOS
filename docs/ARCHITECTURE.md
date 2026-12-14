# Arquitectura de CairnOS

Los componentes se nombran por responsabilidad. La organización de PLAN.md no determina módulos, comandos, parámetros de arranque ni nombres de archivos del sistema.

## Init

`crates/cairn-init` es un único binario Rust sin std ni dependencias externas. Mantenerlo dentro de un workspace evita duplicar toolchains y directorios target. Los límites internos son:

| Módulo | Responsabilidad |
| --- | --- |
| main | Entrada ABI, consola de rescate y selección de arranque |
| linux | Llamadas al kernel x86_64 y operaciones mínimas con descriptores |
| rootfs | Cambio de raíz, montaje y transición final a solo lectura |
| process | Sesiones, descriptores y exec; sin decidir políticas de reinicio |
| security | Bounding set, capacidades y NoNewPrivs |
| services | Definiciones de unidades: programa, argumentos, capacidades y política de reinicio |
| supervisor | Orden de inicio, sesión principal, recolección de hijos, reinicios y apagado |
| journal | Diario del init, límites y ciclo de vida de su descriptor |

```mermaid
flowchart TD
  main --> supervisor
  supervisor --> rootfs
  supervisor --> services
  services --> process
  process --> security
  rootfs --> journal
  process --> linux
  security --> linux
  journal --> linux
```

Añadir una unidad se hace en `services::UNITS`; el supervisor itera sobre esa tabla, sin añadir casos al bucle de eventos. Unidades persistentes, sesiones de usuario y tareas de comprobación tienen ciclos de vida distintos. En el futuro podrán añadirse dependencias, notificaciones de disponibilidad y cgroups sin introducir módulos nombrados según la organización del plan.

## Construcción y pruebas

| Herramienta | Responsabilidad |
| --- | --- |
| bootstrap.py / verify_bootstrap.py | Toolchain cruzada y auditoría del sysroot |
| build_boot.py | Kernel, initramfs y cargador EFI, con perfiles rescue/base |
| build_base.py | Fuentes verificadas y paquetes de la base |
| root_image.py | Empaquetado ext4 y actualización offline de credenciales |
| accounts.py | Contraseñas locales, hashes y almacenamiento privado |
| in_builder.sh | Builder Linux x86_64 en Colima y montaje del worktree |
| testbed.py / testbed_base.py | Arranque, sesión autenticada, persistencia y pruebas de seguridad |
| platform_tools.py | Utilidades ext4 y compilador cruzado en el builder Linux |
| inspect_host.py | Inventario del equipo anfitrión |
| prepare_references.py / record_reference_motion.py | Referencias del diseño original |

`config/base` contiene configuración del invitado. `build/` contiene cachés regenerables; `images/` contiene discos e imágenes de arranque. Ninguno se versiona. `docs/bootstrap`, `docs/boot`, `docs/base` y `docs/design` conservan evidencias por subsistema. Los directorios antiguos de compilación que permanezcan en build son cachés locales históricas, no interfaces del proyecto.

## Contratos actuales

- El sistema de rescate es temporal. El perfil base monta una raíz ext4 persistente y usa autenticación; ambos comparten kernel e init.
- La raíz se localiza por el UUID ext4 declarado en `config/resources.toml`; PID 1 busca entre dispositivos SATA, virtio, NVMe y MMC.
- Las imágenes existentes se conservan. Actualizar paquetes en sysroot no reescribe un disco con datos del usuario; la instalación transaccional y el repositorio tendrán su propio componente.
- Los servicios reciben capacidades declaradas, no permisos globales del supervisor. Seccomp y Landlock están disponibles en el kernel, pero no se afirma que haya políticas completas para todas las aplicaciones.
- El escritorio futuro usará Wayland y respetará el contrato visual de docs/design; no se mezclan sus dependencias con el PID 1.

## Gráficos y sesión

`cairn-compositor` comparte renderizado de ventanas y cursor entre los backends anidado y DRM. El backend DRM mantiene un único scanout activo en la GPU del seat, recicla GBM tras page flip y reconfigura la salida al recibir hotplug o reactivar la sesión. Los clientes DMA-BUF se validan con el renderizador antes de confirmar la importación; los formatos y el dispositivo se publican mediante feedback. La entrada se entrega al seat con coordenadas de subsuperficie.

`cairn-init` activa las unidades de dispositivos y seat solo si están instaladas. El helper sh de dispositivos ejecuta eudev y realiza coldplug; seatd entrega descriptores a usuarios autorizados del grupo seat. `cairn-session` prepara el entorno Wayland de la cuenta sin privilegios y ejecuta el compositor. El TTY de autenticación se obtiene de la consola activa del kernel, sin asumir puerto serie ni hardware virtual.

`build_graphics.py` separa herramientas nativas del builder, bibliotecas del sysroot y runtimes del compilador. `build_compositor.py` reconstruye Rust std desde fuentes verificadas y enlaza contra el sysroot. `cairn-wayland-check` es el cliente Rust de comprobación; `test_graphics.py` comprueba la ruta anidada y `testbed_graphics.py` la presentación DRM en una copia temporal de la imagen. Los registros y límites están en `docs/graphics/`.

El dock conoce las ventanas mediante `wlr-foreign-toplevel-management-v1`.
`wayland/toplevel.rs` conserva las ventanas minimizadas fuera del `Space`, con
su ubicación, y publica cambios de título, app_id y estado. El shell activa
los handles existentes o lanza una entrada de escritorio cuando no hay ventana.
El cierre de un handle no mata el proceso: solicita `xdg_toplevel.close` a la app.
