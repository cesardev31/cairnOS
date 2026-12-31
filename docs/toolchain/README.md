# Compilar CairnOS dentro de CairnOS

Un equipo con CairnOS instalado compila, empaqueta, firma y publica su propio escritorio, sin montar otra distribución ni copiar sus programas.

```sh
make host-tools        # una vez: prepara build/host
make test-host-tools
build/host/bin/publish --check   # todo menos publicar
build/host/bin/publish
build/host/bin/publish cairn-boot cairn-bootloader   # y además estos paquetes
build/host/bin/publish cairn-kernel   # el kernel, compilado antes con scripts/build_boot.py kernel
```

`publish` se ejecuta en la Terminal, no desde una app encerrada: usa la clave de firma y el `gpg` del sistema.

## Qué hay en `build/host`

Son herramientas de quien compila: no entran en la imagen ni en los paquetes.

| Herramienta | Origen |
| --- | --- |
| GCC 15.2.0 y binutils 2.45 | Fuentes de `config/bootstrap-sources.json`, compiladas aquí por el primer GCC |
| Rust 1.100.1 con `rust-src` | Binarios oficiales; firma del manifiesto y hash de cada archivo |
| GNU make y m4 | Fuentes de `config/host-tools-sources.json`, con firma y hash; make se compila sin make |
| wayland-scanner | La misma fuente de Wayland que usa el sistema |
| `fakeroot`, `gettext`, `ngettext`, `publish` | Propias, en Tarn (`tools/`) |

El GCC queda en `build/toolchain`, donde ya lo buscaban las recetas; el anterior se conserva en `build/toolchain-seed`.

### Las propias

- **`fakeroot`** ejecuta una orden como root aparente con un espacio de usuarios de bubblewrap, en lugar de interceptar llamadas con una biblioteca. Solo existe el uid 0: vale para `makepkg`, no para preparar una raíz con archivos de varias cuentas (`root_image.py`).
- **`gettext`** y **`ngettext`** devuelven el texto original que les pasa `makepkg`.
- **`publish`** encadena la compilación (`build_compositor.py`, `build_terminal.py`), el paquete (`update_desktop.py`), las comprobaciones y la subida (`publish_repo.py`). No publica si cambió otro paquete, si `cairn-lock-auth` perdió el setuid o si falla la autoprueba del compositor empaquetado. Los registros quedan en `build/publish-logs`.

## Lo que aún viene de fuera

- `python3`, `git`, `gh` y `pkg-config` son del perfil de Nixpkgs de la cuenta.
- El compilador de Tarn es el binario oficial.
- El kernel necesita `perl`, `bison`, `flex`, `openssl` y `pahole`, que en CairnOS salen de `cairn install bison flex pahole perl openssl` y se enlazan en `build/boot-tools/bin`; `bc` lo compila `build_boot.py tools`.
- Mesa, GTK y las apps necesitan `meson` y `ninja`. Se siguen construyendo en el contenedor de `Dockerfile.builder`.

## Prueba

El 2026-12-22, en el PC con 7.3.10-cairn, `publish --check` compiló, empaquetó y firmó `cairn-desktop` en 6 min 57 s con `/mnt`, `build/host-libs` y `build/host-tools` tapados por carpetas vacías. El paquete tiene los mismos archivos, permisos y dueños que el publicado antes con el compilador anterior, y la autoprueba del compositor empaquetado pasó. La subida con `publish` sin `--check` queda por probar en la próxima actualización.
