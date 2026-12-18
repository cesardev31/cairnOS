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


## Renderizado del marco y del vidrio

La segunda optimización conserva una plantilla de 256×192 píxeles de contenido,
con sus márgenes. Un shader estira únicamente las bandas uniformes, sin deformar
esquinas, sombras ni cabecera. Hay una textura y una llamada de dibujo para el
marco; la cabecera sigue independiente. Las ventanas pequeñas conservan su tamaño
real en cada eje. Los fundidos mantienen la composición completa para aplicar
la opacidad una sola vez. Si el shader no compila se usa el dibujo completo.

La caché del marco depende del tamaño de la plantilla y del aspecto, no de cada
píxel que crece una ventana. El desenfoque también conserva su
`OutputDamageTracker` y su textura entre cuadros con edad de búfer 1. Así solo
recompone las regiones modificadas o descubiertas; si el cambio queda totalmente
tapado, conserva el resultado. La clave de caché incluye opacidad, transformación
y región de origen, además del identificador, commit y geometría.

Referencias consultadas: [seguimiento de daño de Smithay](https://smithay.github.io/smithay/smithay/backend/renderer/damage/struct.OutputDamageTracker.html),
[escenas de wlroots](https://wlroots.pages.freedesktop.org/wlroots/wlr/types/wlr_scene.h.html)
y [programación de repintados de niri](https://github.com/niri-wm/niri/blob/main/src/niri.rs).
Se aplicó la reutilización de texturas y seguimiento de regiones modificadas;
no se sustituyó el backend por el de otro compositor ni se implementó scanout directo.

### Pruebas y alcance de las cifras

`renderer-results.json` y los registros `renderer-*.log` conservan:

- Comparación de 24 marcos CPU, con ambos temas, tres rellenos, varios tamaños
  y maximización: diferencia por canal menor que 0,0001.
- Comparación en la Iris Xe mediante un render node, sin tomar DRM/KMS:
  seis marcos y cuatro cuadros de vidrio (movimiento, opacidad y reposo), con
  **cero diferencias de píxeles** frente a la composición completa de referencia.
- Doce redimensionados, sin texto ni subida GPU: 379,251 ms para redibujar el
  marco completo y 3,575 ms para una plantilla más las doce cabeceras.
- Búfer ARGB de 1366×768 de contenido: 5.480.368 → 520.384 bytes, sin contar
  la cabecera. Es una reducción del 90,5 % del búfer del marco.

Estos factores describen operaciones concretas, no la velocidad del escritorio
entero. La sesión de `2026.12.18.1745-1`, tras volver a entrar, está registrada en
`after-update-sample.json`: compositor 17,58 % de una CPU y motor render 3,95 %.
No fue la misma carga que la muestra anterior y todavía no incluye esta segunda
optimización. El perfil de esa sesión está en `compositor-profile.json`.

Para repetir las pruebas GPU, usando el ejecutable de pruebas de desarrollo:

```sh
cargo test -p cairn-compositor --all-features --lib --no-run
LD_LIBRARY_PATH=/usr/lib build/cargo/debug/deps/cairn_compositor-ab1f6b407019dda3 --ignored --nocapture --test-threads=1
cargo test -p cairn-shell --release --test decoration_comparison -- --ignored --nocapture
```

El nombre del ejecutable de pruebas puede cambiar; Cargo lo muestra al compilar.
Se aplica la preparación del enlace de desarrollo descrita en `../input/README.md`.
El enlace del paquete distribuible se construye por separado con `build_compositor.py`.

### Perfil de CPU sin perf instalado

```sh
python3 scripts/profile_desktop.py PID RUTA_AL_MISMO_ELF_SIN_STRIP --seconds 5
```

La herramienta usa `perf_event_open` de x86_64 con reloj CPU y muestras de IP de
usuario, sin kernel ni lectura de datos de las aplicaciones. Perfila el hilo
principal, no los trabajadores. Tiene en cuenta los segmentos ELF al convertir
las direcciones PIE. Necesita permisos perf del kernel y los símbolos del mismo
binario que esté ejecutándose. `inspect_desktop.py` complementa esas muestras con
CPU de todo el proceso y contadores DRM deduplicados.


La optimización se publicó como `cairn-desktop 2026.12.18.1803-1`, con fuentes en
`0fc3e53`. Sus firmas y bytes descargados de GitHub se comprobaron, y el cliente
instalado detectó el paso desde `2026.12.18.1745-1`. El cambio se activa en el
compositor al volver a entrar, sin necesidad de reiniciar el PC. La medición de
la segunda versión en una sesión interactiva sigue pendiente.
Evidencia de publicación en `../../updates/optimized-desktop.json`.

También se revisó la [caché de sombras y nine-patch de KWin](https://github.com/KDE/kwin/blob/master/src/scene/shadowitem.cpp),
que conserva texturas y ajusta geometría al estado de la ventana. La implementación
de CairnOS usa un shader propio de una sola llamada y pruebas de equivalencia de
píxeles; no se copió el código de KWin.
