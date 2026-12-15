#!/bin/sh
# Un usuario normal consulta paquetes pero no puede instalarlos.
set -eu
test "$(id -u)" -eq 1000
pacman -Q cairn-keyring
pacman -Si cairn-prueba
if pacman -S --noconfirm cairn-prueba 2>/tmp/pacman-user.err; then exit 1; fi
cat /tmp/pacman-user.err
busybox grep -q 'unless you are root' /tmp/pacman-user.err
echo CAIRN_PKG_USER_DENIED
