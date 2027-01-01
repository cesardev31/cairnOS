# Arranque mínimo

El kernel Linux 7.3.10, initramfs, PID 1 Rust y GRUB EFI se reconstruyen desde fuentes verificadas con las recetas del repositorio. `make bootstrap`, `make verify-bootstrap` y `make boot-images` usan el builder Debian x86_64 de Colima en macOS; `make test-boot` ejecuta el banco de pruebas en el anfitrión.

## Comandos

```sh
colima start --cpu 4 --memory 10 --arch x86_64
make sources
make bootstrap
make verify-bootstrap
make boot-images
make test-boot
```

`make builder` abre una shell dentro del contenedor. `scripts/in_builder.sh` monta el worktree en la misma ruta, limita el builder a 4 CPU y 10 GiB, y conserva las recetas, manifiestos, firmas y licencias del proyecto. El builder instala Rust estable para Linux y las herramientas de compilación, FAT y ext4; no reutiliza ejecutables del host macOS.

El fragmento `config/kernel-platform.fragment` integra virtio junto a NVMe, AHCI/SATA, Intel Ethernet, Wi-Fi Intel e i915. La raíz persistente se localiza por UUID ext4 configurado en `config/resources.toml`; PID 1 examina dispositivos conocidos y no depende del nombre ni la posición del disco.

`build_boot.py` aplica a la fuente verificada los parches propios `patches/linux-*.patch`, una sola vez, y su huella cuenta para saber si hay que recompilar. Hoy hay uno: el [botón central del mando](../games/consola.md#el-botón-central-es-del-sistema).

`make test-boot` valida el arranque y la consola; comandos, parámetros y evidencias están en [docs/testbed/README.md](../testbed/README.md). La prueba del sistema persistente, incluidas resolución DNS y sincronización del reloj, se documenta en [docs/base/README.md](../base/README.md).

## CairnOS en dos discos

El cargador ejecuta el `cairn.cfg` de su propia ESP, así que arranca el sistema del disco que eligió el firmware. Antes tomaba el primero que encontraba: con CairnOS en un SATA y un NVMe, elegir el NVMe arrancaba el SATA. GRUB solo sabe de qué partición salió si `part_gpt` y `part_msdos` van dentro de su núcleo (`--modules` en `build_boot.py`). Si esa ESP no tiene `cairn.cfg`, lo busca en los demás discos.

```sh
bash docs/boot/two-disks/run.sh images/BOOTX64.EFI
```

La prueba copia el sistema instalado a dos discos virtuales en RAM y arranca con cada uno de primero; el resultado, con el cargador anterior y el nuevo, está en [two-disks/result.json](two-disks/result.json).

## Reparto del disco

Una copia grande no debe congelar el escritorio. El kernel trae BFQ, que atiende antes a quien pide poco, y WBT, que frena la escritura en segundo plano. `config/desktop/60-cairn-disks.rules` pone BFQ en los discos SATA, USB y tarjetas; NVMe se queda en `none` con WBT.

Con tres copias a la vez en un disco virtual de 120 MB/s, guardar un archivo de 4 KB tardaba unos 3 s; con WBT son 1,5 s y con BFQ 0,55 s, sin bajar la velocidad de la copia. En reposo son 2 ms en todos los casos. Medidas: [disk-scheduler/result.json](disk-scheduler/result.json).

```sh
bash docs/boot/disk-scheduler/run.sh images/vmlinuz-7.3.10-cairn
cat /sys/block/sda/queue/scheduler   # en el PC: none [bfq]
```
