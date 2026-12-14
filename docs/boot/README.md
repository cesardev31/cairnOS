# Arranque mínimo

El kernel Linux 7.3.8, initramfs, PID 1 Rust y GRUB EFI se reconstruyen desde fuentes verificadas con las recetas del repositorio. `make bootstrap`, `make verify-bootstrap` y `make boot-images` usan el builder Debian x86_64 de Colima en macOS; `make test-boot` ejecuta el banco de pruebas en el anfitrión.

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

`make test-boot` valida el arranque y la consola; comandos, parámetros y evidencias están en [docs/testbed/README.md](../testbed/README.md). La prueba del sistema persistente, incluidas resolución DNS y sincronización del reloj, se documenta en [docs/base/README.md](../base/README.md).
