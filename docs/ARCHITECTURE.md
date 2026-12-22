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

## Instalación

`crates/cairn-installer` separa el plan de instalación de la interfaz. El plan
comprueba el disco, calcula las posiciones y tamaños de la EFI y la raíz y
publica un token que liga la confirmación al diseño revisado. El servicio solo
se inicia cuando el medio contiene un manifiesto de instalación; escucha en un
socket propio con permisos de grupo `seat` y comprueba el UID del cliente.

`cairn-onboarding` es el cliente Wayland del asistente. No simula operaciones:
lista los discos reales, pide la cuenta y las preferencias, muestra el progreso
del servicio y finaliza con el UUID de la raíz instalada. La escritura incluye
GPT primaria y de respaldo, EFI FAT32, raíz ext4 con UUID nuevo, `fstab`,
cargador EFI y `cairn.cfg`. El medio live y lo que se instala son la misma
imagen: el init la monta en solo lectura con una capa en memoria
(`cairn.live=1`) y el servicio copia esa partición, verificada con la suma que
pasa el cargador, y borra en el destino la marca del medio y su entrada de
escritorio.

La validación usa solo discos virtuales. El disco instalado arranca por UEFI sin
el medio original, y la raíz se localiza por UUID. Las recetas, comprobaciones y
límites están en `docs/install/`.

## Red inalámbrica

`cairn-wifi` es un servicio del init con `CAP_NET_ADMIN` y `CAP_NET_RAW`. Lanza
y supervisa `wpa_supplicant` (nl80211) solo si hay adaptador y el Wi-Fi está
encendido, guarda las redes en `/var/lib/cairn/wifi/` (solo root) y ofrece un
protocolo de texto en `/run/cairn-wifi.sock` a root y a las cuentas de personas.
Ajustes, el centro de control, el asistente y la orden `cairn-wifi` son clientes
de ese socket; ninguno habla con `wpa_supplicant` ni guarda contraseñas.
`dhcpcd` da dirección y DNS a cada interfaz y su hook ordena los DNS (cable
primero). El firmware se elige a partir de los controladores compilados en el
kernel; el de `i915/` y la base reguladora viajan también en el initramfs.
Detalles y pruebas en `docs/wifi/`.

## Servicios opcionales (contenedores)

Algunos programas que se instalan con `cairn` necesitan un servicio de root
(Docker). No hay systemd: `cairn-services` es una unidad del init, la única sin
confinar, que arranca, vigila y relanza esos servicios. Un servicio se activa
cuando una cuenta de `wheel` tiene instalado el programa que lo trae; se ejecuta
el binario firmado de `/nix/store` (registrado por `cairn`), nunca algo de la
carpeta de la cuenta. `cairn` le avisa por `/run/cairn-services.sock` después de
instalar, quitar, actualizar o deshacer, así que el servicio arranca o se para al
momento, sin reiniciar ni cerrar sesión. El núcleo trae cgroups v2 (montados en
`/sys/fs/cgroup`), veth, puente y nftables con la capa de iptables. Detalles y
pruebas en `docs/containers/`.

## Paquetes y actualizaciones

`pacman` 7.1.0 con `libalpm` es el único gestor. El formato de paquete es el de
Arch y las recetas son `PKGBUILD` en `packages/`; no se mantiene un formateador
propio. `config/package-manager-sources.json` fija las fuentes de pacman, la pila
GnuPG, libarchive, curl, OpenSSL, xz y zstd, que se compilan en el sysroot.

El repositorio `[cairn]` se construye y se firma con `package_repo.py`: `makepkg`
crea y firma cada paquete y `repo-add` firma la base de datos. Al invitado solo
llega la clave pública dentro de `cairn-keyring`; la privada permanece en
`build/package-manager/signing/`. La imagen exige firma válida para paquetes y
para bases de datos (`SigLevel = Required DatabaseRequired`) y su base local se
llena al construirla, como en `pacstrap`, para que las actualizaciones sean
incrementales desde el primer arranque.

CairnOS no distribuye binarios de pacman del anfitrión: las herramientas del
builder se compilan aparte y se enlazan con `-Wl,-rpath,$ORIGIN/../lib` para no
cargar el `libalpm` del equipo de compilación, cuya versión puede escribir claves
que el de la imagen no entiende. El banco de pruebas arranca con
`cairn.selftest=packages` y comprueba instalar, actualizar, rechazar y revertir;
los límites y las evidencias están en `docs/packages/`.

## Construcción y pruebas

| Herramienta | Responsabilidad |
| --- | --- |
| bootstrap.py / verify_bootstrap.py | Toolchain cruzada y auditoría del sysroot |
| build_boot.py | Kernel, initramfs y cargador EFI, con perfiles rescue/base |
| build_base.py | Fuentes verificadas y paquetes de la base |
| root_image.py | Empaquetado ext4 y actualización offline de credenciales |
| accounts.py | Contraseñas locales, hashes y almacenamiento privado |
| build_installer_tools.py | Herramientas ext4 y FAT del instalador desde fuentes verificadas |
| build_install_media.py | Contenido del instalador con manifiesto y medio live |
| testbed_install.py / run_installed.py | Instalación sobre discos virtuales y arranque UEFI del disco instalado |
| build_usb.py / testbed_usb.py | Imagen GPT para memoria USB (EFI + raíz live) y su arranque UEFI como usb-storage |
| testbed_wifi.py | Wi-Fi con radios simuladas (`mac80211_hwsim`, solo en el kernel del banco de pruebas) |
| publish_repo.py / testbed_system_update.py | Publicación del repositorio `[cairn]` y actualización desde el propio sistema |
| in_builder.sh | Builder Linux x86_64 en Colima y montaje del worktree |
| testbed.py / testbed_base.py | Arranque, sesión autenticada, persistencia y pruebas de seguridad |
| build_package_manager.py | pacman y su pila desde fuentes verificadas; herramientas del builder |
| package_repo.py | Paquetes y base de datos firmados, anillo de confianza e instalación en la imagen |
| testbed_packages.py | Instalación, actualización, rechazo, vuelta atrás y eliminación en la VM |
| platform_tools.py | Utilidades ext4 y compilador cruzado en el builder Linux |
| inspect_host.py | Inventario del equipo anfitrión |
| build_host_tools.py / test_host_tools.py | Compilador, Rust y herramientas para compilar CairnOS dentro de CairnOS (ver `docs/toolchain/`) |
| update_desktop.py y `tools/publish` | Actualización de `cairn-desktop` desde un equipo instalado: compilar, firmar, comprobar y publicar |
| prepare_references.py / record_reference_motion.py | Referencias del diseño original |

`config/base` contiene configuración del invitado. `build/` contiene cachés regenerables; `images/` contiene discos e imágenes de arranque. Ninguno se versiona. `docs/bootstrap`, `docs/boot`, `docs/base`, `docs/design`, `docs/graphics`, `docs/desktop`, `docs/apps`, `docs/install`, `docs/packages`, `docs/updates`, `docs/wifi` y `docs/usb` conservan evidencias por subsistema. Los directorios antiguos de compilación que permanezcan en build son cachés locales históricas, no interfaces del proyecto.

## Contratos actuales

- El sistema de rescate es temporal. El perfil base monta una raíz ext4 persistente y usa autenticación; ambos comparten kernel e init.
- La raíz se elige por el UUID que el cargador pasa en `cairn.rootuuid`; PID 1 busca durante 30 s entre dispositivos SATA y USB (`sda`–`sdf`), virtio, NVMe y MMC. `config/resources.toml` conserva el UUID de las imágenes de desarrollo, no el de cada instalación.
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
