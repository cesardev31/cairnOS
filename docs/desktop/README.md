# Escritorio Cairn: tema, prototipo vertical y selección de renderizador

Este documento reúne las decisiones de diseño e implementación del escritorio Cairn (`crates/cairn-theme` y `crates/cairn-shell`), la comparativa de renderizadores y el protocolo para medir el objetivo de **60 FPS (16.67 ms por cuadro) a 1080p** con percentiles `p50`/`p95`/`p99`.

## Componentes implementados

### `crates/cairn-theme`

Extrae los tokens del contrato visual en Rust puro sin dependencias externas:

- Paleta de marca (`BRAND` y `--night #0d0f26`), los seis acentos y el cálculo exacto `theme_vars()` (`alpha = 0.94 - transparencia/100 × 0.44`, transparencia inicial `45 → 0.742`).
- Radios (`26 px` ventana, `22 px` popover, `18 px` tarjeta, `17 → 28 px` isla dinámica), parámetros de vidrio (`blur 38 px / saturate 1.9`, popover `40 px`, isla `22 px / 1.4`), sombras y puntos de corte de contenedor (`480`, `768`, `1024`, `1500 px`).
- Tipografías (`Bricolage Grotesque` para títulos, `Onest` para cuerpo, `14 px`, interlineado `1.45`).
- Especificaciones de movimiento (`MotionSpec`) e integrador de resorte (`SpringIntegrator`) que salta al estado objetivo cuando `reduced_motion` está activo.
- **Detección de deriva (`tests/contract_drift.rs`)**: compara los tokens compilados directamente contra `cairn-desktop-src/cairn/src/brand.mjs`, `styles.css`, `tailwind.config.js`, `App.jsx`, `islands/DynamicIsland.jsx` y `docs/design/visual-contract.md`.

### `crates/cairn-shell`

Prototipo vertical de una ventana, el dock (`flotante`, `barra`, `lateral`), la isla dinámica (`idle`, `media`, `timer`, `flash`, vista expandida `448×214`), los espacios virtuales y los banners de notificación, respetando `reduced-motion`.

#### Decisión de arquitectura: cliente Wayland de capa (`wlr-layer-shell`)

Se opta por implementar `cairn-shell` como un **cliente Wayland de capa (`wlr-layer-shell`)** separado de `cairn-compositor`, en lugar de incrustar la interfaz del escritorio dentro del proceso del compositor:

1. **Aislamiento de fallos**: un reinicio o actualización del shell no derriba el servidor Wayland ni cierra las aplicaciones abiertas del usuario.
2. **Separación de responsabilidades**: `cairn-compositor` se centra en DRM/KMS, entrada y gestión `xdg-shell`; `cairn-shell` consume `cairn-theme` y declara sus superficies (`cairn-dock` con zona exclusiva y `cairn-island` centrada en capa `Top`).
3. **Pruebas rápidas y portables**: el modelo de estado, la geometría y las animaciones compilan y pasan pruebas unitarias en macOS y Linux sin dependencias de GPU; la conexión `wlr-layer-shell` vive detrás de `#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]`.

## Comparativa de renderizadores

| Criterio | Smithay GLES directo | Rust 2D nativo (`tiny-skia` / `vello`) en `wlr-layer-shell` | Mantener React en WebView (WebKitGTK / Chromium) |
| --- | --- | --- | --- |
| **Fidelidad visual (vidrio 38–40 px, saturación 1.9, sombras, fuentes variables)** | Muy alta para desenfoque de fondo (Kawase multi-pasada en GPU) sobre superficies reales del compositor; alto esfuerzo manual para texto y layout complejo. | Alta en formas, radios, sombras y texto (con `harfbuzz`/`freetype`); `vello` ofrece vectorizado GPU y `tiny-skia` respaldo CPU; el desenfoque de fondo requiere cooperación del compositor (extensión/efecto backdrop). | Exacta respecto al prototipo HTML/CSS original; los resortes de Framer Motion ya existen, pero el `backdrop-filter` del WebView no desenfoca ventanas Wayland externas. |
| **Accesibilidad** | Nula de serie: exige construir árbol de foco y puente AT-SPI2 desde cero. | Buena si se integra `AccessKit` (puente nativo a AT-SPI2 en Linux), foco visible por teclado y `reduced-motion` desde el modelo `cairn-shell`. | Completa en DOM/ARIA dentro del navegador, pero con puente pesado y desalineado respecto al resto del escritorio Wayland. |
| **Coste gráfico, RAM y disco** | Mínimo (sin proceso extra ni motor de navegador; pocos MiB en disco y RAM). | Bajo–moderado (binario Rust pequeño, sin motor web; `vello` aprovecha GPU real y `tiny-skia` sirve como respaldo en software). | Muy alto: cientos de MiB en disco (rompe el presupuesto de espacio de `PLAN.md`), cientos de MiB de RAM en reposo y compilación/mantenimiento costosos. |
| **Acoplamiento y riesgo** | Un fallo de UI tumba todo el compositor y todas las sesiones de usuario. | Proceso aislado; si el shell se reinicia, el compositor y las apps siguen vivos. | Proceso aislado, pero introduce una superficie de seguridad enorme (motor JS/HTML completo). |

### Recomendación

**No adoptar WebView permanente.** El coste en disco, RAM y mantenimiento contradice el control del espacio de `PLAN.md` y no resuelve el desenfoque real sobre ventanas Wayland de terceros.

La arquitectura recomendada es **híbrida y escalonada**:

1. **Shell desacoplado (`cairn-shell` sobre `wlr-layer-shell`)**: mantiene todo el estado de ventanas, dock, isla dinámica, espacios y notificaciones en Rust con `cairn-theme`.
2. **Desenfoque de vidrio en el compositor (`cairn-compositor`, GLES)**: aplicar un shader Kawase de baja latencia sobre el framebuffer de fondo real detrás de las regiones de vidrio (`38 px` / `40 px`, saturación `1.9`), garantizando que las ventanas Wayland reales se vean a través del dock, la isla y los popovers.
3. **Renderizado de controles del shell**: usar `vello` (GPU) en hardware real (Intel Iris Xe / AMD) con respaldo `tiny-skia` (CPU) para entornos sin aceleración 3D, más `AccessKit` → AT-SPI2 para accesibilidad.

## Protocolo de medición: 60 FPS a 1080p con percentiles

El contrato visual fija un objetivo inicial de **60 FPS (16.67 ms por cuadro) a 1920×1080**, especialmente al superponer superficies de vidrio.

### Escenas de prueba

1. **Reposo a 1080p**: fondo + ventana de bienvenida + dock flotante + isla dinámica cerrada.
2. **Interacción combinada (estrés de vidrio)**: ventana desplazándose + magnificación activa del dock + isla dinámica expandida (`448×214`) + banner de notificación entrando desde la derecha.
3. **Cambio de espacio**: transición de `280 ms` con múltiples ventanas mapeadas.
4. **Movimiento reducido**: mismas acciones verificando 0 cuadros de animación intermedia.

### Recolección de métricas

```sh
# En Linux (KVM + virgl o hardware real Intel Iris Xe / AMD):
cairn-compositor \
  --backend drm \
  --size 1920x1080 \
  --refresh-hz 60 \
  --metrics-window 600 \
  --log-every 120 \
  --frame-log docs/desktop/frames-1080p.jsonl
```

Cada línea JSONL registra `samples`, `total_frames`, `dropped_frames` (`> 16.667 ms`), `min_ms`, `p50_ms`, `p95_ms`, `p99_ms`, `max_ms` y `mean_ms`.

### Criterios de aceptación y alcance por entorno

- **Objetivo cuantitativo (hardware real Intel Iris Xe / AMD y banco de pruebas Linux KVM + `virgl`)**: `p50 <= 8.0 ms`, `p95 <= 14.0 ms` y `p99 <= 16.67 ms` a 1920×1080 durante la escena de estrés de vidrio.
- **Anfitrión macOS (HVF)**: se validan las pruebas unitarias (`cargo test -p cairn-theme -p cairn-shell`), la autocomprobación (`cairn-shell --self-test`) y la integración funcional sin aceleración 3D (`llvmpipe`); las mediciones de rendimiento reales se registrarán en Linux sobre KVM + `virgl` y en hardware real.
