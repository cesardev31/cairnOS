#!/usr/bin/bash
# Salir de un juego que no se deja, en una máquina de prueba: pide volver delante en cuanto
# pierde el teclado, como hizo Metro.
# Uso: volver.sh [CARPETA_DE_BINARIOS] — el juego es `cairn-wayland-check --game`.
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); extra=$(mktemp -d); mkdir $extra/test
  cp "${CHECK:-$here/../../../sysroot/usr/bin/cairn-wayland-check}" $extra/test/; chmod 755 $extra/test/*
  STEPS=$here/volver.sh EXTRA=$extra bash $here/run.sh "$@"; code=$?; rm -r $extra; exit $code
fi
failures=0
result() { if [ $1 = 0 ]; then echo "bien  $2"; else echo "MAL   $2 — $3"; failures=$((failures + 1)); fi; }
start() { ask "sh /test/cairn-wayland-check --game $1 ${3:-} > /$2.log 2>&1 & echo \$! > /$2.pid; sleep 3" > /dev/null; }
stop() { ask "sh kill \$(cat /$1.pid); sleep 2" > /dev/null; }
said() { ask "sh grep -cF '$2' /$1.log" | tr -dc 0-9; }
# Quién tiene el teclado: lo último que le dijeron a esa ventana.
keys() { ask "sh grep -a '^keyboard' /$1.log | tail -1" | tr -d '\r\n'; }
is() { local now code=0; now=$(keys $2); [ "$now" = "keyboard $3" ] || code=1; result $code "$1" "dice «$now»"; }

move 640 360; ask "sh echo game_meter=no > /root/.config/cairn/desktop.conf" > /dev/null
start org.normal normal; start steam_app_1 juego "fullscreen every=40 clingy"; sleep 2
is "el juego tiene el teclado" juego enter
key alt-tab; sleep 4
result $(($(said juego 'asked to come back') < 1)) "al salir con Alt + Tab, el juego pide volver" "no lo pidió"
is "y no vuelve" juego leave; is "la ventana elegida tiene el teclado" normal enter; shot fuera
key alt-tab; sleep 4; is "al elegirlo, el juego vuelve" juego enter; shot dentro
key alt-tab; sleep 3; key alt-tab; sleep 4; is "y otra vez" juego enter
ask "sh grep -a '\"window\":\"activate' /comp.log | sort | uniq -c"
stop normal; stop juego
echo "--- registros"; ask log; [ $failures = 0 ] || ask why
echo "fallos: $failures"
