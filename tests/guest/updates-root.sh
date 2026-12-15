#!/bin/sh
# Selftest de actualizaciones del sistema con recuperación de arranque.
#
# Primer arranque: instala desde el repositorio de prueba una versión de
# cairn-kernel cuyo initramfs es gzip válido pero no llega a los servicios.
# El hook de pacman deja la versión nueva como current y la buena como previous.
#
# Arranque de vuelta atrás: GRUB ya agotó los intentos de current y arrancó
# previous. cairn-boot mark-good dejó state=stable y good con la versión que
# sí arrancó; este script lo comprueba antes de devolver el control.
set -eu

running=$(uname -r)
installed=$(cat /usr/lib/cairn/boot/kernel-release)
entry=
for argument in $(cat /proc/cmdline); do
  case "$argument" in cairn.entry=*) entry=${argument#cairn.entry=} ;; esac
done
# El servicio bootstatus (cairn-boot mark-good) arranca a la vez que esta
# prueba: se espera a que registre el arranque antes de tocar la ESP, o podría
# marcar como buena la versión anterior después de instalar la nueva.
for attempt in $(seq 1 100); do
  eval "$(/usr/bin/cairn-boot status)"
  test "$state" = stable && test "$good" = "$entry" && break
  sleep 0.1
done
echo "CAIRN_UPDATES_BOOT entry=$entry running=$running installed=$installed current=$current previous=$previous state=$state good=$good"
test "$state" = stable
test "$good" = "$entry"

if [ "$entry" = "$installed" ]; then
  # Aún no se aplicó la actualización de prueba.
  if [ "$current" != "$previous" ]; then
    echo "CAIRN_UPDATES_ALREADY current=$current previous=$previous"
    exit 0
  fi
  printf 'Server = file:///srv/cairn-updates/repo/$repo/os/$arch\n' > /etc/pacman.d/mirrorlist
  pacman -Syyu --noconfirm --noprogressbar
  installed=$(cat /usr/lib/cairn/boot/kernel-release)
  eval "$(/usr/bin/cairn-boot status)"
  test "$current" = "$installed"
  test "$current" != "$previous"
  test "$previous" = "$entry"
  test "$state" = current
  echo "CAIRN_UPDATES_INSTALLED current=$current previous=$previous state=$state"
  exit 0
fi

# La entrada que arrancó no es la instalada: GRUB volvió a previous.
test "$current" = "$installed"
test "$previous" = "$entry"
test "$good" = "$entry"
echo "CAIRN_UPDATES_FALLBACK_OK current=$current previous=$previous state=$state good=$good entry=$entry"
