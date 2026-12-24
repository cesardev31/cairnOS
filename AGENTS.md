# AGENTS.md — reglas para agentes que trabajan en CairnOS

CairnOS es una distribución Linux propia que se construye desde fuentes upstream. El destino es **el propio PC**: hardware real, arranque UEFI y disco físico. Lee `PLAN.md` para saber qué toca y `docs/ARCHITECTURE.md` para saber cómo está organizado.

## Nombres: sin fases ni hitos

- Las fases e hitos existen **solo** en `PLAN.md`. No aparecen en el código, ni en los nombres de scripts, archivos, crates, módulos, funciones, variables, targets del Makefile, parámetros de arranque, marcadores de log ni directorios de `docs/`.
- Todo se nombra por su responsabilidad: `build_base.py`, `docs/boot/`, `cairn-compositor`. Nunca `phase3.py`, `docs/phase-4/`, `fase5_test` ni `milestone_*`.
- Si encuentras un nombre de fase o hito, renómbralo según su responsabilidad.

## QEMU es un medio, no el fin

- La VM sirve para probar rápido y sin riesgo. El producto tiene que funcionar en hardware real.
- Nada específico de QEMU en el sistema: kernel, init, servicios, compositor, configuración del invitado y nombres. Ejemplos de lo que no debe pasar:
  - un fragmento de kernel llamado "qemu";
  - el init dependiendo de una dirección PCI de la VM;
  - el compositor asumiendo virtio-gpu.
- El soporte de dispositivos virtuales (virtio) es un conjunto de hardware más entre otros. Va junto al soporte del hardware real: NVMe/SATA, GPU Intel/AMD, red física, etc.
- La raíz y los discos se eligen por UUID o etiqueta, no por la posición de un dispositivo virtual.
- Lo relativo a QEMU vive únicamente en el banco de pruebas: el script que lanza la máquina virtual y su configuración. Nómbralo como banco de pruebas o máquina de prueba (`testbed`, `vm`), no como parte del sistema.
- La aceleración depende del anfitrión: KVM en Linux, HVF en macOS. **Nunca** emulación TCG.

## Lenguajes e idiomas

- Los lenguajes de CairnOS son **Rust** (componentes del sistema) y **Tarn** (herramientas propias y menú de arranque). Lo nuevo se escribe en uno de los dos.
- **No se escriben más scripts en Python.** Las herramientas y pruebas nuevas van en Rust o en Tarn, lo que encaje mejor. Los que ya existen se quedan mientras sirvan; si uno necesita un cambio grande, se pasa a Rust o Tarn en vez de ampliarlo.
- Todo texto que ve la persona, del arranque a la terminal, está en los idiomas de `crates/cairn-shell/src/i18n.rs`. El español es la clave; las traducciones van en `crates/cairn-shell/data/messages.tsv` y, para el arranque, en `tools/boot-menu/words.tarn`. Los registros técnicos no se traducen.

## Construcción

- Todo se compila desde fuentes verificadas (firma o hash) y con manifiesto y licencias. Nunca se copian binarios del anfitrión.
  - El sistema no trae navegador: cada persona elige el suyo al instalar y se descarga de Flathub (ver `docs/apps/README.md`).
  - Esta regla es para el sistema. Los programas que el usuario instala con `cairn` no forman parte de él.
- En macOS la compilación se hace dentro de un contenedor Linux (colima). En Linux se hace igual o de forma nativa. Las recetas tienen que dar el mismo resultado en ambos.
- Respeta "Control del espacio" de `PLAN.md`.
- Los componentes propios del sistema se escriben en Rust, dentro del workspace Cargo común.
- Las herramientas propias de compilación y publicación, y el menú de arranque, se escriben en Tarn, en `tools/` (ver `docs/toolchain/README.md` y `docs/boot/menu.md`). El C queda para lo que Tarn no alcanza, como el puente con el firmware UEFI.
- Las herramientas que vienen de upstream (GCC, make, Rust…) no se reescriben. Un equipo con CairnOS las prepara con `make host-tools`.

## Paquetes

- Los componentes de CairnOS (kernel, cargador, base) se distribuyen con **pacman** y el repositorio propio firmado `[cairn]`.
- Los programas que instala el usuario van por **`cairn`** (`crates/cairn-programs`, ver `docs/programs/README.md` y `docs/flatpak/README.md`), fuera de la base: las apps con ventana salen de Flathub mediante Flatpak, por cuenta; los programas de terminal, de los binarios firmados de Nixpkgs. No se empaquetan uno a uno, no se compilan en el equipo del usuario y no modifican CairnOS.

## Git

- Mensajes de commit en español, en pasos lógicos.
- No añadas trailers `Co-Authored-By` para Claude ni Anthropic.
- El trabajo terminado se integra en `main` y se sube con push. No uses `--force`.
- No subas `build/`, `images/`, `sysroot/`, `downloads/` ni secretos.

## Evidencia

Cada subsistema guarda en `docs/<subsistema>/` sus comandos, registros y resultados en JSON. No declares algo terminado sin una prueba que lo demuestre.
