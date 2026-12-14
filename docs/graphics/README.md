# Subsistema gráfico y compositor Wayland

Este documento describe la arquitectura, el plan de integración de fuentes y la estrategia de validación del subsistema gráfico de CairnOS: el compositor Wayland (`crates/cairn-compositor`) y la pila gráfica upstream (`config/graphics-sources.json`, `scripts/build_graphics.py`).

El destino del sistema es **hardware real de PC** (p. ej. Intel Iris Xe con `i915` o GPU AMD con `amdgpu`, arranque UEFI y DRM/KMS nativo). QEMU actúa exclusivamente como banco de pruebas rápido durante el desarrollo.

## Compositor Wayland (`crates/cairn-compositor`)

`cairn-compositor` forma parte del workspace Cargo común (`Cargo.toml`) y respeta el control del espacio de `PLAN.md` (un único directorio `build/cargo`, dependencias mínimas y features explícitas).

### Separación portable vs. Linux

| Módulo | Compilación | Responsabilidad |
| --- | --- | --- |
| `config` | macOS y Linux | Argumentos CLI (`--backend`, `--socket`, `--frame-log`, `--size`, `--refresh-hz`, `--xkb-layout`, `--self-test`) |
| `metrics` | macOS y Linux | Ventana móvil de tiempos de cuadro, percentiles `p50`/`p95`/`p99`, conteo de cuadros > 16.67 ms (60 FPS) y registro JSONL |
| `scene` | macOS y Linux | Constantes del contrato visual (`#0d0f26`, radio 26 px) y colocación en cascada de ventanas |
| `wayland` | `#[cfg(target_os = "linux")]` | Estado Smithay 0.7.0 (`wl_compositor`, `wl_shm`, `xdg-shell`, `wl_seat`, `wl_output`, `wl_data_device`), teclado XKB y ratón |
| `backend` | `#[cfg(target_os = "linux")]` | Selección de backend según features (`backend-winit` y `backend-drm`) |

El núcleo portable no declara dependencias externas, de modo que `cargo check -p cairn-compositor` y `cargo test -p cairn-compositor` se ejecutan en segundos sobre macOS y Linux.

### Features de compilación

- `backend-winit` (habilitada por defecto): backend anidado (`winit` + `GlowRenderer`) para desarrollar sobre una sesión gráfica Linux existente.
- `backend-drm`: backend nativo DRM/KMS + GBM + EGL/Glow + udev + libinput + `libseat`/`seatd`. Usa la interfaz estándar `/dev/dri/card*` sin asumir ningún dispositivo virtual ni fabricante concreto.

### Comandos útiles

```sh
# Comprobación y pruebas portables (macOS o Linux)
cargo check -p cairn-compositor
cargo check -p cairn-compositor --all-features
cargo check -p cairn-compositor --no-default-features
cargo test -p cairn-compositor

# Autocomprobación del registrador de percentiles p50/p95/p99
cargo run -p cairn-compositor -- --self-test --frame-log build/graphics/self-test-frames.jsonl

# En Linux: prueba anidada (backend winit)
cargo run -p cairn-compositor -- --backend winit --socket cairn-0 --frame-log /tmp/cairn-frames.jsonl

# En Linux: compilación con backend DRM/KMS + libinput
cargo build -p cairn-compositor --features backend-drm
```

### Registro de tiempos de cuadro

El compositor registra periódicamente líneas JSONL con los percentiles sobre la ventana móvil activa (por defecto 600 cuadros, volcando cada 120):

```json
{"ts_ms":1797220475890,"backend":"winit","samples":600,"total_frames":600,"dropped_frames":0,"min_ms":2.100,"p50_ms":4.350,"p95_ms":9.820,"p99_ms":12.410,"max_ms":14.200,"mean_ms":4.810}
```

El umbral de cuadro perdido es `16.667 ms` (60 FPS), alineado con `docs/design/visual-contract.md`.

## Pila gráfica upstream

Las recetas versionadas viven en `config/graphics-sources.json` y se gestionan mediante `scripts/build_graphics.py` (siguiendo el mismo formato que `config/base-sources.json` y `scripts/build_base.py`).

### Componentes incluidos

- **Gráficos y KMS**: `mesa` (controladores Gallium `virgl,iris,llvmpipe`, plataformas Wayland, GBM, EGL y GLES2; sin GLX ni Vulkan innecesarios por ahora) y `libdrm`.
- **Protocolos Wayland**: `wayland` y `wayland-protocols`.
- **Entrada y sesión**: `libxkbcommon`, `libinput`, `libevdev`, `mtdev` y `seatd`.
- **Texto y tipografía**: `freetype`, `harfbuzz`, `fontconfig` y las fuentes variables del contrato visual (`Bricolage Grotesque` y `Onest`, licencia `OFL-1.1`, fijadas a un commit inmutable de `google/fonts`).

### Verificación de fuentes y licencias

```sh
# Descargar, comprobar SHA-256/SHA-512 fijados, checksums upstream y extraer licencias
python3 scripts/build_graphics.py sources

# En un anfitrión Linux con gpg y llaves importadas, verificar también firmas .sig
python3 scripts/build_graphics.py sources --verify-gpg
```

El resultado verificado queda registrado en `docs/graphics/sources.lock.json` y las licencias extraídas en `docs/graphics/licenses/<componente>/`. La compilación cruzada hacia `sysroot/` (`python3 scripts/build_graphics.py packages`) se ejecutará en entorno Linux (nativo o contenedor `colima`) cuando el árbol base disponga de `meson`, `ninja` y bibliotecas base en el sysroot; en el futuro estos artefactos se empaquetarán con `pacman` en el repositorio propio firmado.

## Estrategia de validación: banco de pruebas y hardware real

### 1. Desarrollo en anfitrión macOS (HVF)

- **Limitación conocida**: QEMU sobre macOS HVF no ofrece aceleración 3D `virgl` nativa hacia la GPU del anfitrión (y nunca se usa emulación TCG).
- **Alternativa de trabajo en macOS**:
  1. Validar el núcleo portable de `cairn-compositor` (`cargo check`, `cargo test`, `--self-test`) y la verificación de fuentes (`scripts/build_graphics.py sources`) directamente en macOS.
  2. Compilar la pila gráfica y el binario Linux de `cairn-compositor` dentro de un contenedor Linux (`colima`).
  3. Ejecutar pruebas funcionales en el banco de pruebas QEMU con HVF y dispositivo `virtio-gpu-pci` **sin `virgl`**, usando `llvmpipe` (Mesa) en el invitado para verificar KMS, `seatd`, teclado/ratón con `libinput`, ventanas `xdg-shell` y escritura del log JSONL de tiempos de cuadro. Esta ruta valida funcionalidad e integración, no rendimiento 3D.

### 2. Validación acelerada en Linux (KVM + Iris Xe)

La validación con aceleración 3D real se realizará en el anfitrión Linux (Intel Iris Xe + KVM):

1. **Prueba anidada**: lanzar `cairn-compositor --backend winit` dentro de la sesión gráfica Linux, conectar clientes Wayland reales (`WAYLAND_DISPLAY=cairn-0`) y confirmar ventanas `xdg-shell`, foco por clic, teclado XKB, ratón y métricas `p50/p95/p99`.
2. **Prueba en banco de pruebas QEMU con KVM + `virgl`**: arrancar la imagen de CairnOS con KVM, CPU `host` y `virtio-gpu-gl-pci` con contexto OpenGL del anfitrión (`virgl`), ejecutar `cairn-compositor --backend drm` bajo `seatd`, comprobar el renderizador acelerado en el invitado y registrar percentiles de tiempos de cuadro en `docs/graphics/`.
3. **Validación en hardware real**: ejecutar el mismo binario `cairn-compositor --backend drm` sobre Intel Iris Xe (`i915`) o GPU AMD (`amdgpu`) directamente en PC real sin cambios de código ni configuración específica de VM.

## Validación Linux del compositor anidado

`make test-graphics` ejecuta las pruebas Rust, construye el compositor y conecta el cliente EGL Wayland `es2gears_wayland` durante ocho segundos. Requiere una sesión gráfica Linux y ese cliente instalado como herramienta del anfitrión. Usa un directorio de sockets temporal privado y termina únicamente los procesos que crea. No instala herramientas ni copia binarios a la imagen de CairnOS.

El resultado queda en `nested-validation.json`; `nested-build.log`, `nested-session.log`, `nested-client.log` y `nested-frames.jsonl` conservan compilación, protocolo y métricas. La prueba exige un toplevel, buffers adjuntos y liberados, callbacks y procesos vivos. No comprueba visualmente los píxeles ni inyecta teclado o ratón. Las métricas miden el tiempo de renderizado y submit del compositor anidado; no son una certificación de 60 FPS ni identifican por sí solas el renderizador acelerado.

El backend DRM todavía es un esqueleto: abre dispositivos y procesa eventos, pero faltan conectores, modos, buffers de salida, presentación y hotplug. Sus callbacks actuales no constituyen evidencia de cuadros presentados. No debe usarse para declarar validado DRM/KMS.

Para comprobar ambas features en este anfitrión se construyó libseat 0.9.3 desde el archivo verificado por `scripts/build_graphics.py sources --only seatd`, con instalación privada en `build/graphics/host/install`. Comando de comprobación:

```sh
PKG_CONFIG_PATH="$PWD/build/graphics/host/install/lib/pkgconfig" cargo check -p cairn-compositor --all-features
```

Salida en `linux-check.log`. Esta compilación usa bibliotecas de desarrollo del anfitrión y no sustituye la construcción cruzada hacia el sysroot.
