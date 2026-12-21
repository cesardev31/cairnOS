# libatomic

Algunos programas compilados fuera de CairnOS piden `libatomic.so.1`, del runtime de GCC, igual que `libstdc++.so.6` y `libgcc_s.so.1`. El primer caso fue Node.js oficial instalado con nvm, que fallaba con:

```
node: error while loading shared libraries: libatomic.so.1: cannot open shared object file
```

- **Construcción:** `scripts/build_libatomic.py` la compila sola desde la fuente firmada de GCC 15.2.0, comprobada por hash contra `docs/bootstrap/sources.lock.json`, y con el compilador cruzado del sistema. No hace falta rehacer GCC.
- **En la imagen:** `build_graphics.py` (`compiler_runtime`) la construye junto a las otras dos bibliotecas.
- **En los equipos instalados:** llega con `cairn-desktop` en `/usr/lib/libatomic.so.1`.

## Prueba

El 2026-12-21, en el PC con 7.3.10-cairn, `node -e 'console.log(process.version, require("os").arch())'` con esta biblioteca imprimió `v26.15.1 x64`. Hash y soname en `libatomic.json`.
