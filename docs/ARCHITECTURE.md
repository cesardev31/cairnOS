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
