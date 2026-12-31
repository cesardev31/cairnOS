# Epic Games Launcher: ventana negra

Investigación en hardware real del 31 de diciembre de 2026. Epic 0.139.0,
Flatpak de Flathub, GNOME Platform 51 y WebKitGTK 2.54.4. Es la interfaz nativa
de Linux, no el launcher de Windows ejecutado con Wine.

## Resultado

El problema sigue sin resolver. Las seis configuraciones de results.json
quedaron negras según la comprobación visual del usuario. Desactivar DMA-BUF,
la composición de WebKit, solicitar renderizado por software o activar Skia
no ofreció una solución. La prueba solicitando X11 tampoco funcionó, pero el
launcher reescribe GDK_BACKEND a x11,wayland: no demuestra un fallo bajo X11 real.

Los registros muestran Ftue.Presented, React render/commit y Startup.Completed.
La traza Wayland muestra configure/ack_configure, buffers de 1280×720 y
1366×734, attach, release y callbacks de cuadro. Eso demuestra actividad de
presentación, no que los píxeles sean correctos. No basta para responsabilizar
al compositor ni descartar un problema de integración con WebKit.

Hay avisos de Secret Service y peticiones de biblioteca sin autenticar. Epic
indica que continúa sin DPoP; no está demostrada su relación con la ventana negra.

## Reproducción

```sh
flatpak info com.epicgames.launcher
flatpak kill com.epicgames.launcher
flatpak run com.epicgames.launcher
```

Para cada prueba se cerró solo Epic con flatpak kill y se volvió a ejecutar
con flatpak run --env=VARIABLE=valor. Las variables están en results.json.
No se borraron cachés, cuentas ni juegos, ni se añadieron overrides permanentes.
Al terminar se volvió a abrir con las opciones normales. Una prueba del inspector
local no produjo información aprovechable y se cerró al restaurar la aplicación.

Los registros completos quedan en build/epic-diagnosis, fuera de Git porque
pueden contener identificadores privados. Se conserva aquí el resultado depurado.
El próximo aislamiento útil es comparar esta misma versión y perfil bajo otro
compositor, o capturar el estado DOM/tamaño del WebView: todavía no se hizo.

Referencias consultadas:
- https://flathub.org/en/apps/com.epicgames.launcher
- https://tauri.app/develop/debug/linux-graphics/
- https://github.com/flathub/com.epicgames.launcher/issues
