#!/bin/sh
# pacman como root contra repositorios [cairn] de prueba en /srv/cairn-pruebas:
# instalar, actualizar, rechazar una actualización con firma rota o con
# conflictos sin tocar el sistema, rechazar una base de datos de otra clave,
# volver a la versión anterior desde la caché y eliminar.
set -eu
repos=/srv/cairn-pruebas
mirror=/etc/pacman.d/mirrorlist
use() { printf 'Server = file://%s/%s/$repo/os/$arch\n' "$repos" "$1" > "$mirror"; }
installed() { pacman -Q cairn-prueba | cut -d' ' -f2; }
unlocked() { test ! -e /var/lib/pacman/db.lck; }
run() { echo "# $*"; "$@"; }
fails() { echo "# $* (debe fallar)"; if "$@"; then return 1; fi; }
opts='--noconfirm --noprogressbar'

test "$(id -u)" -eq 0
run pacman -V
run pacman -Q cairn-keyring
run pacman -Qkk cairn-keyring
echo CAIRN_PKG_BASE_OK

# El anillo se puede gestionar en el sistema: pacman-key usa grep y awk.
run pacman-key --list-keys
run pacman-key --verify "$repos/inicial/cairn/os/x86_64/cairn.db.sig"
echo CAIRN_PKG_KEYRING_TOOL_OK

use inicial
run pacman -Sy $opts
run pacman -S $opts cairn-prueba
test "$(cairn-prueba)" = 'cairn-prueba 1.0'
test "$(installed)" = 1.0-1
echo CAIRN_PKG_INSTALL_OK

# Tras cambiar de servidor se fuerza la descarga de la base de datos (-Syy).
use actualizada
run pacman -Syyu $opts
test "$(cairn-prueba)" = 'cairn-prueba 1.1'
test "$(installed)" = 1.1-1
echo CAIRN_PKG_UPDATE_OK

# Paquete 1.2 alterado después de firmarlo: la firma no coincide.
use firma-rota
fails pacman -Syyu $opts
test "$(installed)" = 1.1-1
test "$(cairn-prueba)" = 'cairn-prueba 1.1'
run pacman -Qkk cairn-prueba
unlocked
echo CAIRN_PKG_BAD_SIGNATURE_REJECTED

# Paquete 1.3 que pisaría /etc/os-release del sistema base.
use conflicto
fails pacman -Syyu $opts
test "$(installed)" = 1.1-1
busybox grep -q '^NAME=CairnOS$' /etc/os-release
run pacman -Qkk cairn-prueba
unlocked
echo CAIRN_PKG_CONFLICT_REJECTED

# Base de datos firmada con una clave que el anillo no conoce.
use base-ajena
fails pacman -Syy $opts
unlocked
echo CAIRN_PKG_FOREIGN_DATABASE_REJECTED

# Vuelta atrás a la versión anterior conservada en la caché.
use inicial
run pacman -Syy $opts
run ls /var/cache/pacman/pkg
run pacman -U $opts /var/cache/pacman/pkg/cairn-prueba-1.0-1-any.pkg.tar.zst
test "$(installed)" = 1.0-1
test "$(cairn-prueba)" = 'cairn-prueba 1.0'
run pacman -Qkk cairn-prueba
echo CAIRN_PKG_ROLLBACK_OK

run pacman -R $opts cairn-prueba
test ! -e /usr/bin/cairn-prueba
test ! -e /usr/share/cairn-prueba
fails pacman -Q cairn-prueba
echo CAIRN_PKG_REMOVE_OK

run busybox grep -E 'installed|upgraded|downgraded|removed' /var/log/pacman.log
echo CAIRN_PACKAGES_ROOT_OK
