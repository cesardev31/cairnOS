# Contrato visual Cairn

Este documento y las capturas de `references/` son la referencia. Salieron de un prototipo web que ya no está en el repositorio (queda en el historial de git).

## Identidad y superficies

Paleta de marca: night #14163f, indigo #5457d6, lavender #b8bcff, mist #f4eefc, sun #ffb877. Fondo CSS #0d0f26. Marca SVG de tres losas apiladas, cima iluminada. Fondos procedurales SVG: lago, alba, noche y bruma.

Tipografías: Bricolage Grotesque para títulos y Onest para cuerpo; tamaño base 14 px, interlineado 1.45. build.sh las carga desde Google Fonts: deben fijarse, revisar licencias y empaquetarse localmente antes de aceptar una referencia reproducible sin conexión.

Ventana: radio 26 px; tarjeta 18 px; popover 22 px. Vidrio: blur 38 px y saturación 1.9; popover: blur 40 px. Conservar bordes luminosos, sombra interior y sombras exteriores del CSS, además de la composición del fondo visible a través de cada superficie.

Acentos: indigo #5457d6, violeta #7c4ddb, azul #2f6fe0, turquesa #0f8f8a, rosa #d1408a, cobre #c9601a. Isla: blur 22 px y saturación 1.4. Puntos de corte de contenedor: sm 480 px, md 768 px, lg 1024 px, xl 1500 px.

Temas oscuro, claro y automático; seis acentos. themeVars() calcula alpha = 0.94 - transparencia/100 × 0.44. Transparencia inicial 45 → alpha 0.742. El tema oscuro usa texto #eef0ff y superficies RGB 22,24,54; el claro texto #1a1c3d y superficies RGB 250,250,255. Las fórmulas y los colores completos están en `crates/cairn-theme`; no deben sustituirse por una paleta aproximada.

Dock flotante, barra completa y dock lateral. Diseño compacto cuando el ancho disponible es menor que 768 px; la prioridad inicial del sistema será escritorio PC. Respetar foco visible, navegación por teclado y preferencia de movimiento reducido ya presentes en CSS y MotionConfig.

## Pantallas y estados inventariados

Bienvenida; idioma/región; apariencia; usuario; Wi-Fi; aplicaciones; privacidad; finalización. START_STEP=3 abre Tu cuenta por defecto: para referencias completas habrá que recorrer desde Bienvenida.

Escritorio: launcher, dock con magnificación, ventanas con movimiento/tamaño/snap, espacios, controles rápidos, notificaciones, portapapeles, islas, widgets y menús contextuales. Aplicaciones representadas: terminal, código, fotos, navegador, notas, calculadora, monitor, archivos y ajustes. Existe además vista móvil; queda fuera del primer objetivo de arranque de escritorio.

El prototipo contiene datos ficticios y simulaciones: tamaños de sistema/apps, catálogo, monitor, terminal y sistema de archivos. Notas/eventos/widgets emplean localStorage. No tratar esos comportamientos como servicios reales. El texto de Notas que menciona microkernel es contenido de ejemplo y no una decisión de arquitectura Linux.

## Movimiento que debe conservarse

| Elemento | Referencia exacta |
| --- | --- |
| Toggle | spring stiffness 600, damping 34 |
| Selector segmentado | spring 500 / 36 |
| Ventana de bienvenida/configuración | spring 260 / 28; entrada scale .97, y 12 |
| Paso del asistente | 220 ms; curva [.22,.8,.3,1] |
| Menú desplegable | 140 ms; entrada y -6, scale .98 |
| Paneles del escritorio | spring 420 / 32; entrada y -10, scale .94 |
| Isla dinámica | spring 380 / 34; altura 34 → 214, radio 17 → 28 |
| Contenido de isla | opacidad y blur 4–6 px; 160–180 ms |
| Banner de notificación | spring 380 / 34; entrada x 420, scale .96; salida 220 ms |
| Dock | mass .1, stiffness 170, damping 14 |
| Cambio de espacio | 280 ms; curva [.22,1,.36,1] |
| Hover de tarjeta | elevar 1 px; transiciones 180 ms |
| Pulsación de botón | scale .97; 120 ms |

Los parámetros spring son referencias del motor actual. Su traslado a otro integrador requiere comparar trayectorias y duración perceptible, no copiar números sin validar.

## Capturas y grabaciones pendientes

Guardar capturas reales a 1920×1080, escala 100%, con versiones de navegador y fuentes registradas. Matriz mínima: asistente en claro/oscuro; apariencia con los tres docks; escritorio claro/oscuro; archivos y ajustes; launcher; notificaciones; isla cerrada/abierta; espacios; teclado/foco y movimiento reducido. Añadir una referencia 1366×768 para el espacio de trabajo más pequeño.

Grabar apertura/cierre de ventanas y paneles, toggle, magnificación del dock, isla, cambio de espacio y snap. Registrar resolución, frecuencia de pantalla y renderizador. Ocultar o fijar reloj y datos variables mediante un harness de referencias antes de comparaciones automáticas.

Aceptar el primer port nativo cuando mantenga geometría, fuentes, paleta, composición y comportamiento de estas escenas. Medir tiempos de cuadro p50/p95/p99 a 1080p con objetivo de 60 FPS (16.67 ms por cuadro), especialmente al superponer vidrio; registrar los resultados sin prometer rendimiento antes de medirlo.
