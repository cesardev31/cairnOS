# Cambios de estilo del dock

Prueba: `python3 scripts/testbed_dock.py` sobre `images/cairn-dock-test.ext4`, construida desde el sysroot actualizado con `scripts/root_image.py` dentro del contenedor Linux.

QEMU con KVM, 4 CPU y 4096 MiB. Terminal abierta; 18 cambios entre lateral, barra y flotante mediante desktop.conf (la preferencia que guarda Ajustes). Se espera cada confirmación dock-mode antes de capturar. Los 18 cambios mantuvieron vivo el shell y al final abrió el panel de escritorios. Revisión visual de las tres capturas: posición y visibilidad correctas; barra sin islas superiores. No verifica clics en las tarjetas de Ajustes ni hardware físico.

Resultados en results.json; registros en session.log y shell.log; capturas por estilo y del panel de escritorios.

## Ajustes y disco instalado

`python3 scripts/testbed_dock_ui.py`: 18 cambios mediante clics en las tarjetas de Apariencia, con revisión visual de los tres estilos y apertura final del panel de escritorios. Evidencia en ui/.

`python3 scripts/testbed_update_disk.py --image images/cairn-manual.img`: escritorio y zonas horarias actualizados. La copia individual inicial de zonas superó el límite de tiempo; se cambió a copia del árbol y se repitió con éxito. Respaldo: images/cairn-manual.antes-dock.img. Arranque UEFI del disco actualizado hasta CAIRN_GREETER_READY, sin iniciar sesión ni cambiar credenciales. Registros en update-disk.log e installed-boot.log; resultado en installed-boot.json. No se añadieron sonido ni portales al disco antiguo.
