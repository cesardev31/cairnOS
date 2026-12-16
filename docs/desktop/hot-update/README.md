# Actualización en caliente durante el desarrollo

El disco de pruebas tiene habilitado expresamente `cairn-devsync`. Al abrirlo con `scripts/run_installed.py`, el banco de pruebas conecta un puerto de localhost con el servicio del invitado. No se activa en una imagen normal: el init exige `/etc/cairn/devsync.token`. El token del anfitrión y su registro de disco están en `build/secrets/`, fuera de Git.

Con la VM encendida, después de compilar:

```sh
./scripts/in_builder.sh python3 scripts/build_compositor.py
python3 scripts/testbed_hot_update.py
python3 scripts/testbed_hot_update.py cairn-monitor
```

La primera orden de actualización recarga el shell. El supervisor de `cairn-session` lo relanza como su usuario original y conserva el compositor y las aplicaciones abiertas. La segunda sustituye Monitor y su entrada de escritorio; una app ya abierta utiliza el ejecutable nuevo al volver a abrirse.

`cairn-compositor` se puede copiar por el mismo canal, pero se utiliza en la siguiente sesión gráfica: reiniciar un compositor Wayland cierra sus clientes. Kernel e initramfs conservan su actualización con arranque. Este canal es una herramienta de desarrollo; la distribución y actualización del sistema continúa usando pacman.

El servicio acepta exclusivamente una lista de componentes propios. Autentica antes de recibir, limita líneas/archivos/cantidad, comprueba SHA-256, prepara los archivos antes de sustituirlos y revierte cambios del lote si falla una sustitución. El Monitor mantiene su grupo y modo instalados. No recibe órdenes de shell. Se ejecuta con capacidades limitadas y NoNewPrivs; quien relanza el escritorio es el supervisor de la sesión del usuario, para conservar su entorno y la capacidad de usar sudo.

## Validación

- `cargo test -p cairn-devsync`: lista de componentes, límite de cabeceras, rechazo de hash incorrecto antes de modificar y sustitución correcta.
- `python3 scripts/testbed_hot_update_check.py`: token incorrecto rechazado; shell sustituido con otro PID; compositor y terminal mantienen sus PID; Monitor instalado y capaz de consultar los procesos del sistema. JSON, registros y captura en este directorio.
- `python3 scripts/testbed_installed_boot.py --image images/cairn-manual.img --docs docs/desktop/hot-update --check-hot-update`: arranque UEFI del disco actualizado usando una superposición qcow2 temporal; pantalla de inicio lista y actualización autenticada de Monitor contra el servicio realmente instalado.

Instalación inicial: `python3 scripts/testbed_update_disk.py --image images/cairn-manual.img --enable-hot-update`, con el disco apagado. Respaldo conservado: `images/cairn-manual.antes-monitor.img`. El arranque habitual sigue siendo `python3 scripts/run_installed.py --image images/cairn-manual.img --fullscreen`.
