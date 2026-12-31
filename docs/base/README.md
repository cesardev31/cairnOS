# Sistema base persistente

## Construcción

En macOS Intel, inicia Colima en x86_64 y usa el contenedor aislado para las recetas Linux. El volumen del workspace debe ser sensible a mayúsculas porque las fuentes upstream contienen nombres diferenciados por capitalización.

```sh
colima start --cpu 4 --memory 10 --arch x86_64
make builder
make sources
make bootstrap
make verify-bootstrap
make boot-images
make test-boot
make base-system
make test-base
```

`make builder` abre una shell en el contenedor de herramientas. `scripts/in_builder.sh` monta el repositorio en la misma ruta, limita el contenedor a 4 CPU y 10 GiB, y aplica las recetas existentes con sus manifiestos, hashes, firmas y licencias. Las herramientas Linux para ext4 y FAT corren dentro de ese contenedor; el arranque de las imágenes se valida en el anfitrión por el banco de pruebas descrito en [docs/testbed/README.md](../testbed/README.md).

## Resultado

Construcción reproducida el 14 de diciembre de 2026 en macOS Intel con kernel Linux 7.3.8, 4096 MiB y 4 vCPU. `make verify-bootstrap` pasó el smoke test del sysroot y auditó 456 binarios ELF; `make test-boot` pasó las pruebas directa y UEFI, tanto smoke como consola interactiva.

`make base-system` construye la base desde fuentes con firma PGP verificada: ncurses 6.6, zsh 5.9.2, GNU grep 3.12, gawk 5.4.2 y findutils 4.11.0 (anillo GNU), util-linux 2.42.4 e iproute2 7.3.0 (firmas de kernel.org sobre el tar sin comprimir, con huella fijada) y dhcpcd 10.5.3. Con ellas crea la raíz ext4 con UUID y genera las imágenes EFI. De util-linux solo se compilan libblkid, libmount, `mount`, `umount`, `kill` y `logger`, sin setuid. Lo que era de BusyBox lo cubren componentes propios en Rust (`cairn-login`, `cairn-logd`, `cairn-timesync`) y estos paquetes. BusyBox ya no se descarga ni se compila: `build_base.py` lo borra del sysroot y `root_image.py` se niega a crear una imagen que lo contenga. Todas las fuentes de la base se verifican por firma; ya no hay ninguna verificada solo por hashes fijados. `make test-base` pasó las pruebas seed y verify, autenticación, aislamiento del usuario, persistencia entre dos arranques, y comprobación offline del sistema de archivos.

La sesión sin root resolvió `example.com` mediante `getaddrinfo` y estableció TCP en el puerto 443, registrando `CAIRN_DNS_RESOLUTION_OK` y `CAIRN_TCP_CONNECT_OK`. El usuario leyó la evidencia `/run/ntp.synced` creada después de que ntpd ajustara la hora; ambas ejecuciones registraron `CAIRN_NTP_SYNC_OK` con fecha UTC del 14 de diciembre de 2026. El apagado pasó al desmontar pseudo-sistemas y remount bind de solo lectura de la raíz.

## Evidencias

- [Validación del sysroot](../bootstrap/validation.json)
- [Arranques smoke directo y UEFI](../testbed/direct-smoke.json), [consola directa](../testbed/direct-interactive.json), [smoke UEFI](../testbed/uefi-smoke.json) y [consola UEFI](../testbed/uefi-interactive.json)
- [Prueba persistente inicial](../testbed/persistent-seed.json) y [persistencia en el siguiente arranque](../testbed/persistent-verify.json)
- [Salida de e2fsck](../testbed/filesystem-check.txt)
- [Registro completo de comandos y resultados](../testbed/README.md)

## Recorte de la raíz

`scripts/root_image.py` copia el sysroot y, antes de crear el ext4, quita lo que solo sirve para compilar: documentación, bibliotecas estáticas y símbolos de depuración (`strip --strip-unneeded` en los ELF de `/usr`). También quita las traducciones de idiomas distintos de los del escritorio (español, inglés, portugués, francés, alemán e italiano), incluidas las de Brave. El sysroot no cambia. La raíz baja de 829 MiB a 660 MiB y los bancos de pruebas base y gráfico siguen pasando (`rootfs-trim.json`).

## Inicio de sesión

`cairn-login` (crate `crates/cairn-login`, Rust, binario estático construido por `make initramfs`) sustituye al login de BusyBox:

- El init lanza un `cairn-login` en cada consola de `/sys/class/tty/console/active` que exista de verdad: la pantalla (`tty0` → `/dev/tty1`) y el puerto serie si lo hay. Las comprobaciones de los arranques de prueba siguen en la consola principal.
- Verifica la credencial SHA-512 crypt (`$6$`) de `/etc/shadow` con comparación en tiempo constante; una cuenta inexistente cuesta lo mismo que una real, y las bloqueadas (`!`, `*`) nunca entran. La lectura de `/etc/passwd`, `/etc/shadow` y `/etc/group` no usa NSS.
- No hay límite de tiempo en la petición: dejar la pantalla sin tocar ya no apaga el equipo.
- La sesión corre en un proceso hijo con los grupos, el gid y el uid de la cuenta; la consola pasa a la cuenta y vuelve a root al cerrar. Solo el cierre de una sesión autenticada (salida 0) apaga el equipo; si la consola se cierra o el login falla antes (salida 2 u otra), el init lo relanza con una espera creciente.
- El instalador genera la credencial de la cuenta nueva con la misma biblioteca (`cairn_login::hash`, 200 000 rondas) en lugar de `mkpasswd`.
- Las pruebas unitarias comprueban los vectores de referencia de la especificación SHA-crypt.

## Registro del sistema

`cairn-logd` (crate `crates/cairn-logd`, Rust, binario estático construido por `make initramfs`) sustituye a `syslogd` y `klogd` de BusyBox. Funciona como dos unidades del init:

| Unidad | Programa | Capacidades | Función |
| --- | --- | --- | --- |
| `logd` | `cairn-logd` | ninguna | Socket `/dev/log` (0666) → `/var/log/messages` (0640) |
| `kernel-log` | `cairn-logd --kernel` | `CAP_SYSLOG` | `/dev/kmsg` → `/dev/log` |

- Cada línea es `AAAA-MM-DDThh:mm:ssZ equipo facilidad.severidad [pid=N uid=N] texto`. El pid y el uid salen de las credenciales del socket (`SO_PASSCRED`), no del mensaje: un usuario no puede hacerse pasar por root. Los caracteres de control se sustituyen, así que nadie puede inyectar líneas falsas.
- Rotación a 256 KiB con dos copias anteriores (`messages.0`, `messages.1`), por debajo del límite de 1 MiB por archivo de la unidad.
- `logger` viene de util-linux (`--enable-logger`).
- El sello de cada paquete base incluye sus opciones de `configure`: cambiarlas recompila el paquete.

`make test-base` comprueba lo siguiente:
- tras matar `logd`, el init lo reinicia y el registro recibe un mensaje de root con `uid=0`;
- contiene `kernel: Linux version`, con permisos 0640;
- el usuario puede enviar mensajes pero no leer el registro;
- en el arranque de verificación sigue presente el mensaje con `uid=1000` del arranque anterior (`CAIRN_USER_LOG_PERSISTED`).

## Red y hora

- **Red: dhcpcd 10.5.3.** Firma de Roy Marples con la huella fijada `A785ED2755955D9E93EA59F6597F97EA9AD45549`. Se compila sin privsep, porque el init ya lo encierra, sin udev y sin OpenSSL.
  - La unidad `dhcp` ejecuta `dhcpcd -B -f /etc/dhcpcd.conf` con `CAP_NET_ADMIN`, `CAP_NET_RAW` y `CAP_NET_BIND_SERVICE`, y gestiona todas las interfaces (cable o wifi) sin nombres fijos.
  - Antes de los servicios, `cairn-init` levanta la interfaz local `lo` (ioctl `SIOCSIFFLAGS`, sin script) y el kernel le pone 127.0.0.1. Sin ella no funcionaba nada que se hable por `localhost`, como el servidor local de OpenCode. `tests/network-connect.c` lo comprueba como usuario: escucha en 127.0.0.1, se conecta y acepta (`CAIRN_LOOPBACK_OK` en `make test-base`, 17 de diciembre de 2026, arranque directo y UEFI). El kernel aún no tiene IPv6, así que no hay `::1`; `localhost` resuelve a 127.0.0.1 por `/etc/hosts`.
  - dhcpcd pone direcciones y rutas. El gancho `/etc/cairn/dhcpcd.hook` solo escribe `/etc/resolv.conf` y `/run/network.ready` (con el nombre de la interfaz), y lo anota en el registro.
  - Los ajustes de red de `hardening.sh` se aplican a todas las interfaces presentes, no a `eth0`.
- **Diagnóstico: iproute2 7.3.0.** Firma de Stephen Hemminger sobre el tar sin comprimir, con la huella primaria fijada `9F6FC345B05BE7E766B83C8F80A77F6095CDE47E`. Solo se instalan `ip` (direcciones, rutas, enlaces, vecinos) y `ss` (sockets).
- **Hora: `cairn-timesync`** (crate `crates/cairn-timesync`, Rust, estático). Cliente SNTP (RFC 4330) en la unidad `timesync`, con solo `CAP_SYS_TIME`.
  - Resuelve el servidor con su propia consulta DNS de tipo A (`nameserver` de `/etc/resolv.conf`), porque un binario estático no puede usar NSS.
  - Envía un nonce como marca de transmisión y descarta respuestas que no lo devuelvan, de otro origen, «kiss-of-death», no sincronizadas o de estrato > 15.
  - Un desfase > 128 ms se corrige con `clock_settime`; uno menor, con `adjtime`.
  - Reintenta de 2 a 64 s hasta sincronizar y después consulta cada 17 minutos. Servidores: `time.cloudflare.com` y `pool.ntp.org`.
  - Cada ajuste queda en el registro del sistema.
- Algunos paquetes instalan binarios de solo lectura; `root_image.py` les da permiso de escritura al dueño antes de quitarles los símbolos.

`make test-base` comprueba lo siguiente:
- las capacidades efectivas de `dhcp` (`0x3400`) y `timesync` (`0x2000000`);
- que el registro contiene `cairn-timesync: hora sincronizada con`;
- que `ip -4 addr` muestra la dirección y `ip route` la ruta por defecto en la interfaz que anunció dhcpcd;
- que `ss` funciona;
- que el usuario ve la red y la hora correctas.

## Discos adicionales

El init solo monta la raíz. `cairn-services` monta al arrancar los demás discos de `/etc/fstab` que lleven `nofail` (sin `noauto`), los espera hasta 20 s y crea su carpeta si no existe. Si un disco falta, el sistema arranca igual y el registro dice `CAIRN_DISK_MISSING`. Al apagar los desmonta.

```
LABEL=Juegos /mnt/juegos ext4 defaults,nosuid,nodev,noatime,nofail 0 2
```

La ESP no lleva `nofail`: la monta `cairn-boot` solo cuando la necesita. Prueba en [extra-disks/run.sh](extra-disks/run.sh), con su [resultado](extra-disks/result.json).
