# Maximizar arrastrando al borde superior

Mantener el botón izquierdo sobre la cabecera, arrastrar hasta los 8 píxeles superiores y soltar maximiza la ventana. Un clic sin movimiento no dispara la acción. Arrastrar una ventana maximizada hacia abajo conserva la restauración al tamaño anterior.

`python3 scripts/testbed_window_drag.py` comprobó el arrastre real con ratón en QEMU/KVM, la geometría de maximización y la restauración. Capturas y registros en este directorio. La isla multimedia respeta de nuevo la ocultación con una ventana maximizada: se revela al llegar al borde superior; sus controles continúan funcionando (evidencia en ../media-controls/).
