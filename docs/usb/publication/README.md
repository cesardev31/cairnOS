# Publicación del medio actualizado

ISO híbrida UEFI con kernel 7.3.10-cairn y escritorio del paquete
cairn-desktop-2026.12.22.0003-3. Datos y SHA-256 en ../image.json.
La raíz se crea desde el sysroot y el repositorio propio: pacman exige la firma
de la base y los paquetes; el cargador y cairn-boot se recuperaron de los paquetes
propios tras comprobar sus firmas (boot-artifacts.json).

Se corrigieron dos problemas del ensamblado: los datos del escritorio que ya
existían en sysroot deben ceder su ruta al paquete al instalarlo; los permisos
privados del builder no deben heredarse en archivos públicos de /usr y /etc.
Se preservan claves, shadow y el llavero privado. Prueba en permissions-tests.log.

Comandos usados en el anfitrión Linux, desde la raíz del proyecto:

```sh
docker build -f docs/usb/publication/image-builder.Dockerfile -t cairnos-image-builder .
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:$PWD" -w "$PWD" cairnos-image-builder python3 scripts/build_install_media.py
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:$PWD" -w "$PWD" cairnos-image-builder python3 scripts/build_usb.py
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:$PWD" -w "$PWD" cairnos-image-builder python3 scripts/verify_iso.py
python3 -m unittest discover -s tests -p test_image_permissions.py -v
```

Los logs conservan el ensamblado y validation.json enumera las comprobaciones:
SHA-256, estructura UEFI/GPT, hash y tamaño de la raíz extraída de la ISO,
e2fsck de solo lectura, cuentas bloqueadas, permisos y archivos de los paquetes
firmados. El cliente SSH está incluido y el servidor permanece fuera de la base.
No se incluye un token de desarrollo ni se habilita SSH entrante.

**No se probó el arranque de esta compilación**: el anfitrión no tiene /dev/kvm;
no se usó emulación TCG. Se publica como prelanzamiento, sin afirmar validación
de arranque en VM ni en hardware de esta imagen.

La construcción general del builder se canceló para usar el contenedor de
ensamblado, sin toolchain Rust ni LLVM, puesto que los paquetes ya estaban
compilados. build.log registra esa cancelación; image-builder.log el contenedor
utilizado. No se copiaron ejecutables del anfitrión al sistema.

## Limpieza del historial

Por autorización explícita se eliminaron las líneas de coautoría de Claude o
Anthropic de las ramas y etiquetas publicadas, mediante --force-with-lease y
push atómico. Sus árboles permanecen idénticos. history-cleanup.json registra
las referencias. Copia local anterior en build/history-cleanup/original.bundle,
fuera de Git. Otros clones deben sincronizarse con el historial nuevo antes
de enviar commits; los objetos antiguos pueden seguir en cachés de GitHub.
