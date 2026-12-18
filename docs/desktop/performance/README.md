# Tirones en el escritorio físico

El 18 de diciembre se muestreó la sesión instalada de CairnOS con ocho CPU
lógicas y dos salidas Intel (`eDP-1` y `HDMI-A-1`). El compositor consumió
180,21 % de una CPU durante 5,116 s (22,53 % de la capacidad global), mientras
su motor DRM render estuvo ocupado un 4,55 %. El hilo principal que sobrevivió
la muestra consumió 35,38 %; el total del proceso incluye los trabajadores que
terminaron durante ella. El shell consumió 2,74 % de una CPU.

Esto apunta a trabajo de CPU en el compositor durante esta muestra, sin probar
la causa de todos los tirones. La muestra se tomó durante compilaciones Rust:
no es una medición de reposo ni una comparación antes/después. Los contadores
DRM no miden ancho de banda, latencias ni clientes que la cuenta no pueda leer.

## Capturar CPU y GPU

```sh
python3 scripts/inspect_desktop.py --seconds 5 > muestra.json
```

Ejecutar cuando ocurra el tirón. La herramienta no necesita root para los
procesos de la cuenta. Deduplica los descriptores por dispositivo y cliente
DRM; no suma los motores render, copy y video como si fueran uno solo.
La muestra conservada está en `hardware-sample.json`.

## Cabeceras independientes del marco

Antes, cualquier cambio de título, foco o semáforo invalidaba un lienzo de toda
la ventana, incluidas sombras y relleno, con varios trabajadores CPU. Ahora cada
ventana conserva un búfer para el marco y otro para la cabecera. Solo cambios de
tamaño, tema, maximización o relleno invalidan el marco. Los elementos conservan
su orden, posición, escala y opacidad durante las animaciones.

Comparación inicial optimizada, sin fuentes ni subida GPU, doce iteraciones a
1366×768: marco anterior 27,784 ms; controles de cabecera 0,016 ms. La composición
nueva se comparó con el código de `f27d8ad` en tamaños 320×200 y 1366×768,
con foco, semáforo y maximización; diferencia máxima por canal menor que 0,00001.
Es una comparación del rasterizador, no una cifra de FPS del sistema.

Prueba permanente de invariantes y medición repetible:

```sh
cargo test -p cairn-shell --release --test decoration_comparison
cargo test -p cairn-shell --release --test decoration_comparison -- --ignored --nocapture
```

La validación pendiente es instalar un paquete firmado con estos cambios,
reabrir la sesión y repetir las muestras y las interacciones en ambos monitores.
No se ha cambiado el compositor de la sesión en ejecución.
