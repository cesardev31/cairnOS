# Fase 2 — primer arranque

Estado: construcción y pruebas en curso. No se afirma un arranque correcto hasta disponer de los informes de QEMU.

## Componentes

- Linux 7.3.8-cairn desde el archivo firmado de fase 1. Sigue siendo la versión estable indicada por kernel.org al iniciar esta fase. Configuración mínima orientada a QEMU: x86_64, SMP, ACPI, consola serie, ELF/scripts, proc/sysfs/devtmpfs/tmpfs y controladores virtio PCI, bloque, red y RNG, todos integrados.
- PID 1 propio en Rust estable, sin std, allocator, libc, crates externos ni descarga de otro target. Solo core/compilador ya instalados. Monta los pseudo sistemas de archivos, inicia sh, recolecta hijos y solicita sync/apagado al salir. No sustituye todavía a un supervisor completo de servicios.
- Initramfs newc generado sin root ni mknod en el host; contiene nodos /dev/console y /dev/null con UID/GID 0. Shell y utilidades proceden del sysroot de fase 1; las bibliotecas se incluyen según sus dependencias ELF. No se copian ejecutables del host al sistema objetivo.
- bc 1.08.2 y GRUB 2.14 desde fuentes GNU con firmas verificadas. bc solo sirve para construir el kernel; GRUB se construye para x86_64 EFI con el compilador cruzado propio. Fuentes, hashes y firmantes: sources.lock.json. Textos de licencia: licenses/.

El linker cruzado se aplica solo a la invocación rustc del binario; build.rs se ejecuta como herramienta del host. El resultado init es ELF estático sin intérprete dinámico ni NEEDED. El binario comprueba que es PID 1 antes de montar sistemas de archivos o apagar; al ejecutarlo desde una terminal normal sale con código 1.

## Comandos

```sh
make phase2       # herramientas, kernel, initramfs y rutas EFI
make test-boot    # arranque directo y UEFI; automático e interactivo
make run          # consola de rescate por arranque directo
make run-uefi     # consola de rescate a través de GRUB + OVMF
```

En la consola escribir `exit` para apagar limpiamente. Los archivos de esta raíz viven en RAM y se pierden al apagar. No hay todavía escritorio ni persistencia; corresponden a fases posteriores.

Subetapas disponibles: make boot-tools, make kernel, make initramfs y make efi. Logs de compilación: build/phase2/logs/. Configuración completa del kernel: kernel.config; fragmento editable: config/kernel-qemu.fragment. Cargo usa el target compartido build/cargo, cuatro trabajos e incremental desactivado.

## QEMU

KVM obligatorio, CPU host, 4096 MiB y cuatro vCPU. No hay fallback silencioso a TCG. Pruebas por consola serie, sin aceleración gráfica todavía. Un qcow2 de pruebas, dentro de images/, tiene 24 GiB de capacidad dinámica; no se formatea ni se monta en esta fase. Las rutas de arranque son:

1. Directa: QEMU carga vmlinuz e initramfs.
2. UEFI: OVMF del host carga EFI/BOOT/BOOTX64.EFI (GRUB construido desde fuentes) desde un directorio FAT virtual. GRUB carga kernel e initramfs. Variables UEFI copiadas a build/phase2/; no se tocan las variables del PC.

No se usa grub-install, no se escribe sobre particiones físicas y no se cambia el arranque de CachyOS. Las imágenes están en images/ y build/phase2/efi-rescue, junto a una variante efi-test para las pruebas automáticas.

## Validación

Cada prueba debe alcanzar PID 1, completar el shell y apagar QEMU con retorno 0 sin panic ni mensajes de fallo del init. La prueba automática comprueba versión de kernel, libc propia, cuatro CPU, memoria en el rango esperado para 4 GiB, consola serie, dispositivos virtio y operaciones básicas con archivos. La prueba interactiva espera el prompt, envía comandos y termina con exit; también rechaza errores de control de trabajos del shell.

Los informes JSON y las transcripciones están en este directorio. Los logs sirven para diagnosticar el primer arranque, no para acreditar rendimiento gráfico, seguridad de producción ni persistencia. La red virtio se enumera pero no se configura; el disco de prueba está vacío. El soporte del hardware físico se ampliará después.

## Referencias

- https://www.kernel.org/
- https://docs.kernel.org/admin-guide/initrd.html
- https://www.qemu.org/docs/master/system/invocation.html
- https://ftp.gnu.org/gnu/grub/
