# Banco de pruebas de arranque y sistema

Este directorio guarda resultados del testbed, que valida el kernel y la raíz ext4 sin convertir su hardware virtual en requisito del sistema instalado.

## Ejecución

```sh
make test-boot
make test-base
```

`scripts/testbed.py` y `scripts/testbed_base.py` ejecutan QEMU nativo en macOS con HVF, o KVM en Linux. Si la aceleración solicitada no está disponible, abortan; TCG no se usa. Las pruebas usan 4096 MiB y 4 vCPU. En macOS, el firmware x86_64 instalado se copia al directorio de trabajo y las imágenes EFI del sistema se construyen desde las fuentes fijadas.

El kernel ofrece varios controladores de almacenamiento, red y gráficos: virtio para el testbed, además de NVMe, AHCI/SATA, i915 y controladores Intel de red para equipos reales. PID 1 encuentra la raíz por UUID ext4 y no asume una dirección PCI ni un nombre de dispositivo virtual.

## Resultados registrados

El 14 de diciembre de 2026 pasaron `direct-smoke`, `direct-interactive`, `uefi-smoke` y `uefi-interactive`. También pasaron `persistent-seed` y `persistent-verify`; ambas ejecuciones resolvieron DNS como usuario sin privilegios, leyeron la señal de sincronización de ntpd y apagaron con la raíz de solo lectura. Cada JSON registra comando, aceleración, recursos, marcadores y estado de salida; [build-report.json](build-report.json) resume los resultados. `firmware.json` registra el firmware utilizado y sus hashes; las transcripciones regenerables quedan bajo `build/boot/testbed-logs/`.

Los inventarios `inventory-agent.json` e `inventory-local.json` son datos históricos del host Linux previo. No describen la aceleración de gráficos en el equipo macOS actual.
