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

`make base-system` construyó ncurses 6.6, zsh 5.9.2 y BusyBox 1.38.0 desde las fuentes verificadas, creó la raíz ext4 con UUID y generó las imágenes EFI. La verificación de zsh registró una firma válida de la clave Dana; ncurses se validó con firma y BusyBox con los dos hashes fijados. `grep`, `awk`, `find`, `xargs`, `mount`, `umount` y `kill` ya no son applets de BusyBox: vienen de GNU grep 3.12, gawk 5.4.2, findutils 4.11.0 (firmas GNU) y util-linux 2.42.4 (firma de Karel Zak sobre el tar sin comprimir, huella fijada `B0C64D14301CC6EFAEDF60E4E4B71D5EEC39C284`). De util-linux solo se compilan libblkid, libmount, `mount`, `umount` y `kill`, sin setuid. BusyBox queda solo para registro y red, que se sustituirán por componentes propios. `make test-base` pasó las pruebas seed y verify, autenticación, aislamiento del usuario, persistencia entre dos arranques, y comprobación offline del sistema de archivos.

La sesión sin root resolvió `example.com` mediante `getaddrinfo` y estableció TCP en el puerto 443, registrando `CAIRN_DNS_RESOLUTION_OK` y `CAIRN_TCP_CONNECT_OK`. El usuario leyó la evidencia `/run/ntp.synced` creada después de que ntpd ajustara la hora; ambas ejecuciones registraron `CAIRN_NTP_SYNC_OK` con fecha UTC del 14 de diciembre de 2026. El apagado pasó al desmontar pseudo-sistemas y remount bind de solo lectura de la raíz.

## Evidencias

- [Validación del sysroot](../bootstrap/validation.json)
- [Arranques smoke directo y UEFI](../testbed/direct-smoke.json), [consola directa](../testbed/direct-interactive.json), [smoke UEFI](../testbed/uefi-smoke.json) y [consola UEFI](../testbed/uefi-interactive.json)
- [Prueba persistente inicial](../testbed/persistent-seed.json) y [persistencia en el siguiente arranque](../testbed/persistent-verify.json)
- [Salida de e2fsck](../testbed/filesystem-check.txt)
- [Registro completo de comandos y resultados](../testbed/README.md)

## Recorte de la raíz

`scripts/root_image.py` copia el sysroot y, antes de crear el ext4, quita lo que solo sirve para compilar: documentación, bibliotecas estáticas y símbolos de depuración (`strip --strip-unneeded` en los ELF de `/usr`). También quita las traducciones de idiomas distintos de español e inglés, incluidas las de Brave. El sysroot no cambia. La raíz baja de 829 MiB a 660 MiB y los bancos de pruebas base y gráfico siguen pasando (`rootfs-trim.json`).

## Inicio de sesión

`cairn-login` (crate `crates/cairn-login`, Rust, binario estático construido por `make initramfs`) sustituye a `busybox login`:

- El init lanza un `cairn-login` en cada consola de `/sys/class/tty/console/active` que exista de verdad: la pantalla (`tty0` → `/dev/tty1`) y el puerto serie si lo hay. Las comprobaciones de los arranques de prueba siguen en la consola principal.
- Verifica la credencial SHA-512 crypt (`$6$`) de `/etc/shadow` con comparación en tiempo constante; una cuenta inexistente cuesta lo mismo que una real, y las bloqueadas (`!`, `*`) nunca entran. La lectura de `/etc/passwd`, `/etc/shadow` y `/etc/group` no usa NSS.
- No hay límite de tiempo en la petición: dejar la pantalla sin tocar ya no apaga el equipo.
- La sesión corre en un proceso hijo con los grupos, el gid y el uid de la cuenta; la consola pasa a la cuenta y vuelve a root al cerrar. Solo el cierre de una sesión autenticada (salida 0) apaga el equipo; si la consola se cierra o el login falla antes (salida 2 u otra), el init lo relanza con una espera creciente.
- El instalador genera la credencial de la cuenta nueva con la misma biblioteca (`cairn_login::hash`, 200 000 rondas) en lugar de `mkpasswd`.
- Las pruebas unitarias comprueban los vectores de referencia de la especificación SHA-crypt.
