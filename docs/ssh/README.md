# SSH

OpenSSH portable 10.6p2 desde fuentes upstream. El cliente `cairn-ssh` forma
parte de la base y es dependencia de `cairn-desktop`: llega también a equipos
instalados con `cairn system`. Se incrementa pkgrel del escritorio para que el
cambio de dependencia llegue aunque no haya una recompilación del escritorio.

Incluye ssh, scp, sftp, ssh-keygen, ssh-keyscan, ssh-agent y ssh-add, y los
helpers de tarjetas y llaves de seguridad. No abre puertos. Conserva la
verificación de identidad de OpenSSH; no desactiva la comprobación de claves.
Para EC2, por ejemplo: `ssh -i ~/.ssh/mi-clave.pem usuario@direccion`.

El servidor `cairn-ssh-server` es opcional y no está en la selección base.
Instalarlo no lo activa ni genera claves en el constructor. Su configuración
permite claves públicas y rechaza root, contraseñas y autenticación interactiva.
Las configuraciones de ambos paquetes tienen backup de pacman.

Tras instalar el servidor con `sudo pacman -Syu cairn-ssh-server`, preparar
`~/.ssh/authorized_keys` en la cuenta que recibirá las conexiones (directorio
0700 y archivo 0600, de esa cuenta). Para habilitar al arrancar:

```sh
sudo touch /etc/cairn/ssh.enabled
```

Reiniciar con el init actualizado. El servicio crea las claves del equipo con
`ssh-keygen -A`, valida la configuración con `sshd -t` y ejecuta `sshd -D -e`.
Para iniciar manualmente sin reiniciar: `sudo sh /etc/cairn/ssh-service.sh`
(en primer plano). Para deshabilitar el siguiente arranque, quitar
`/etc/cairn/ssh.enabled`; eso no detiene una instancia ya ejecutándose.
La unidad necesita root completo para crear sesiones de otras cuentas y
permitir elevación autorizada en ellas; OpenSSH aplica su propia separación
de privilegios con la cuenta sshd y `/var/empty/sshd`.

## Construcción y actualización

Fuentes y hashes fijados en `config/ssh-sources.json`; licencias y manifiesto
verificado en esta carpeta. SHA-256 contrastado con las notas oficiales:
https://www.openssh.org/releasenotes.html (10.6p2).
No se copian ejecutables del anfitrión ni se ejecuta `make install`, que podría
generar claves del constructor. El manifiesto de archivos se crea solo al
terminar la compilación; el empaquetador exige que sus hashes sigan coincidiendo.
El servidor y sus archivos se excluyen de las imágenes base.

```sh
make ssh-packages
make package-repo
python3 scripts/publish_repo.py
```

`package-repo` reconstruye también el initramfs para entregar la unidad opcional
con el paquete de kernel; se aplica al siguiente arranque. El cliente se puede
usar al terminar la actualización. Antes de publicar hay que probar los paquetes
firmados en el banco de pruebas: actualizar una instalación anterior, conectar
por clave, copiar con scp/sftp y comprobar que la base no escucha en el puerto 22.

## Evidencia y estado

```sh
python3 scripts/build_ssh.py sources
python3 scripts/build_ssh.py packages
python3 -m unittest discover -s tests -p test_ssh_packaging.py -v
cargo check -p cairn-init
python3 -m py_compile scripts/build_ssh.py scripts/package_repo.py
bash -n config/base/etc/cairn/ssh-service.sh packages/cairn-ssh/PKGBUILD packages/cairn-ssh-server/PKGBUILD packages/cairn-ssh-server/cairn-ssh-server.install
```

Fuentes verificadas; dos pruebas de separación/integridad del empaquetado y
`cargo check` pasan, además de sintaxis Python y shell. `validation.log` y
`validation.json` conservan resultados. La compilación binaria está bloqueada
en esta sesión: al compilador cruzado le falta libisl.so.23, no hay make ni
Docker accesible. El intento de instalar make con cairn falló por falta de sudo
en el entorno. El registro de compilación está en `packages.log`.
**No hay todavía paquetes firmados nuevos, prueba SSH funcional ni publicación.**

## Estado de la publicación

`cairn-ssh` y `cairn-ssh-server` 10.6p2 están firmados y publicados en
`[cairn]` (ver `validation.json`). `cairn-desktop` depende de `cairn-ssh`, así
que el cliente llega a los equipos ya instalados con la actualización.

Compilación en el PC instalado (sin contenedor): la toolchain necesita
`LD_LIBRARY_PATH=build/host-libs`, y `make` es el de CachyOS a través de
`build/host-tools/make`, que solo carga sus librerías para él:

```sh
LD_LIBRARY_PATH=$PWD/build/host-libs PATH=$PWD/build/host-tools:$PATH python3 scripts/build_ssh.py packages
```
