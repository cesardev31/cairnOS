# Paquetes y actualizaciones

CairnOS usa **pacman** con el formato de paquetes de Arch y un repositorio propio y firmado, `[cairn]`. No hay otro gestor: las recetas son `PKGBUILD` en `packages/` y se construyen con `makepkg`, se publican con `repo-add` y se instalan con `pacman`.

## Piezas

`config/package-manager-sources.json` fija las versiones. Cada fuente se verifica con la firma PGP del autor (huella fijada) y los hashes SHA-256/SHA-512 publicados por upstream, además del hash fijado en el manifiesto.

| Paquete | Versión | Licencia | Papel |
| --- | --- | --- | --- |
| pacman | 7.1.0 | GPL-2.0-or-later | Gestor de paquetes y `libalpm` |
| libarchive | 3.8.10 | BSD-2-Clause | Lectura y escritura de paquetes `.pkg.tar.zst` |
| curl | 8.24.0 | curl | Descargas de paquetes y de la base de datos |
| openssl | 3.5.10 | Apache-2.0 | Sumas y TLS |
| gnupg | 2.5.25 | GPL-3.0-or-later | Firmas de paquetes y de la base de datos |
| gpgme | 2.3.1 | LGPL-2.1-or-later | Uso de GnuPG desde `libalpm` |
| libgpg-error, libgcrypt, libassuan, libksba, npth | 1.62, 1.12.5, 3.0.2, 1.9.2, 1.8 | LGPL/GPL | Base de la pila GnuPG |
| xz, zstd | 5.8.5, 1.6.0 | 0BSD/BSD-3-Clause/GPL | Compresión de paquetes y de la base de datos |

`scripts/build_package_manager.py` compila todo con la compilación cruzada de `build_graphics.py` y lo instala en el sysroot; no enlaza con bibliotecas del anfitrión. También construye las autoridades raíz de Mozilla (`/etc/ssl/certs/ca-certificates.crt`) a partir de `certdata.txt` de NSS y `mk-ca-bundle.pl` de curl, ambos ya verificados: sin ellas, `pacman` y `curl` no podrían hablar por HTTPS.

Los programas del equipo de compilación (pacman, makepkg y repo-add) se compilan aparte en `build/package-manager/native` contra las bibliotecas del builder y **no** entran en la imagen. Ese pacman se enlaza con `-Wl,-rpath,$ORIGIN/../lib` para usar el `libalpm` recién compilado y no el del anfitrión: una versión distinta del anfitrión escribe claves en la base local que el `libalpm` de la imagen no conoce (se detectó con `%INSTALLED_DB%` en CachyOS 16.0.1).

## Repositorio `[cairn]`

- `packages/` contiene las recetas. `cairn-keyring` lleva la clave pública del repositorio a `/usr/share/pacman/keyrings`.
- `scripts/package_repo.py key` crea, si falta, la clave de firma. Vive solo en `build/package-manager/signing/`, fuera de git.
- `scripts/package_repo.py build` construye cada receta con `makepkg --sign`, firma la base de datos con `repo-add --sign` y deja el árbol publicable en `build/package-manager/repo/cairn/os/x86_64/`: `cairn.db`, sus enlaces`.sig`, los paquetes y las firmas. Los paquetes usan `SOURCE_DATE_EPOCH` fijo para que dos construcciones den el mismo archivo.
- La clave privada nunca se copia a la imagen. La raíz lleva solo claves públicas en `/etc/pacman.d/gnupg`, con la confianza fijada por `ownertrust`. Para regenerar el anillo, `pacman-key --init` crea la clave maestra local que `pacman-key --populate cairn` necesita para firmar las claves importadas; la imagen no trae esa clave maestra.

La clave de este repositorio es `A191413DBE59292406D95AE8132AF11659AB4735`. Su huella, los paquetes y las firmas están en [repository.json](repository.json).

## En la imagen

`config/base/etc/pacman.conf` deja `SigLevel = Required DatabaseRequired`: un paquete o una base de datos sin firma válida de una clave de confianza se rechaza antes de tocar el sistema. `DownloadUser = alpm` descarga sin privilegios, dentro del sandbox de Landlock del propio pacman.

La base instala `grep`, `awk` y `find` como enlaces a los applets de BusyBox: `pacman-key` necesita `grep` y `awk`, y coreutils no los trae. Sin esos enlaces, `pacman` instala pero no puede gestionar el anillo de claves.

`scripts/root_image.py` instala los paquetes base con `package_repo.install_base()`, como haría `pacstrap`: copia el sysroot, verifica firmas contra un anillo temporal del equipo de compilación, instala con `pacman -Sy --noscriptlet` en `/var/lib/pacman/local` y genera después el anillo de la imagen desde `cairn-keyring`. Así `pacman -Q`, `-Qkk` y las actualizaciones funcionan desde el primer arranque.

`/etc/pacman.d/mirrorlist` viene sin servidores: el repositorio aún no se publica en una URL. Hasta entonces, el banco de pruebas sirve los repositorios por `file://` y la configuración de la imagen queda lista para añadir el primer servidor.

## Construcción

```sh
make package-manager-sources   # descarga y verifica firmas y hashes
make package-manager           # compila pacman y su pila en el sysroot
make package-tools             # pacman, makepkg y repo-add del builder
make package-repo              # paquetes y base de datos firmados
make base-system               # raíz con pacman y su base local
```

En macOS o dentro del contenedor Linux, todos los targets entran solos en el builder. En Linux nativo, `package-manager`, `package-tools` y `package-repo` usan las herramientas del propio sistema; `build_package_manager.py tools` registra en su sello el equipo de compilación y rehace los programas si cambia.

## Pruebas

```sh
make test-packages
```

`scripts/testbed_packages.py` prepara cinco repositorios de prueba firmados (versión inicial, actualización, paquete alterado después de firmarlo, actualización que pisaría `/etc/os-release` y base de datos firmada por otra clave), los inyecta en una copia de la raíz y arranca con `cairn.selftest=packages`. El init ejecuta `tests/guest/packages-root.sh` como root y después la sesión del usuario ejecuta `tests/guest/packages-user.sh`.

Comprobaciones: la clave del repositorio está registrada y sus archivos intactos; `pacman-key` lista el anillo y verifica la firma de una base de datos; se instala desde el repositorio firmado; se actualiza; se rechaza un paquete con firma rota y otro con conflicto de archivos sin dejar cambios; se rechaza una base de datos de otra clave; se vuelve a la versión anterior desde la caché; se elimina el paquete; el usuario sin privilegios no puede instalar; la base local no tiene claves desconocidas (delata mezclar versiones de `libalpm`); el apagado es limpio y `e2fsck` no encuentra daños.

Evidencias: [testbed.json](testbed.json) y la transcripción completa en [testbed.log](testbed.log). La verificación de fuentes está en [sources.lock.json](sources.lock.json) y [signatures.log](signatures.log), el registro de compilación en [packages.log](packages.log), las dependencias enlazadas en [packages-validation.json](packages-validation.json) y las licencias en `licenses/`.

## Límites

- No hay servidor publicado: el repositorio se construye y se firma, pero aún no se sirve por HTTPS.
- El kernel, el initramfs y el cargador se actualizan con pacman y vuelven solos a la versión anterior si la nueva no arranca; está descrito en `docs/updates/README.md`.
- No hay tienda gráfica conectada al repositorio, ni AUR, ni paquetes binarios oficiales de Arch.
- Las pruebas usan discos virtuales con KVM; la actualización de un sistema instalado en hardware real sigue pendiente.
