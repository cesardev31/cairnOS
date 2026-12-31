#!/usr/bin/bash
# Páginas de la caja de apps con dos dedos y vista de ventanas con tres, en una máquina de
# prueba. El panel táctil es `cairn-wayland-check --touchpad`.
# Uso: deslizar.sh [CARPETA_DE_BINARIOS]
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); root=$here/../../..; extra=$(mktemp -d); apps=$extra/root/.local/share/applications
  mkdir -p $extra/test $apps; cp "${CHECK:-$root/sysroot/usr/bin/cairn-wayland-check}" $extra/test/
  for i in $(seq 10 80); do printf '[Desktop Entry]\nType=Application\nName=App %s\nExec=true\n' $i > $apps/app$i.desktop; done
  STEPS=$here/deslizar.sh EXTRA=$extra bash $root/docs/desktop/fullscreen/run.sh "$@"; code=$?; rm -r $extra; exit $code
fi
failures=0
check() { if printf '%s' "$2" | grep -qF -- "$3"; then echo "bien  $1"; else echo "MAL   $1: $2"; failures=$((failures + 1)); fi; }
last() { ask "sh grep -F '\"$1\"' /shell.log | tail -1"; }
fingers() { ask "sh /test/cairn-wayland-check --touchpad $*" > /dev/null; sleep 1; calm; }
check "la caja de apps se ensaya al entrar" "$(last rehearsed)" '"ms"'
move 640 360; key meta_l-spc; calm; key esc; calm
click 840 676; sleep 1; calm; shot primera
fingers 2,-900,0; shot segunda
check "dos dedos a la izquierda: segunda página" "$(last launcher-page)" '"page":1'
fingers 2,900,0
check "dos dedos a la derecha: vuelve a la primera" "$(last launcher-page)" '"page":0'
fingers 2,-60,0
check "un roce no cambia de página" "$(last launcher-page)" '"page":0'
fingers 2,0,900
check "hacia abajo también pasa" "$(last launcher-page)" '"page":1'
fingers 2,0,-900
check "y hacia arriba vuelve" "$(last launcher-page)" '"page":0'
btn true wheel-down; btn false wheel-down; calm
check "la rueda pasa de página" "$(last launcher-page)" '"page":1'
btn true wheel-up; btn false wheel-up; calm
check "y vuelve" "$(last launcher-page)" '"page":0'
key esc; calm
fingers 3,0,-900; shot ventanas
check "tres dedos arriba abren la vista de ventanas" "$(last window-overview)" '"open":true'
[ $failures = 0 ] || ask "sh grep -vF bluetooth /shell.log | tail -n 40"
echo "fallos: $failures"
