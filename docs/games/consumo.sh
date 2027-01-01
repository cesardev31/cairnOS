#!/usr/bin/bash
# Cuánto gasta el modo consola: segundos de procesador del compositor, el escritorio, la
# consola y el juego en cada situación, en una máquina de prueba con GPU virtual y un juego a
# sesenta imágenes por segundo. Uso: consumo.sh [CARPETA_DE_BINARIOS].
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); bin=${1:-/usr/bin}; extra=$(mktemp -d); mkdir -p $extra/test $extra/usr/bin $extra/root/.local/share/applications
  cp "$bin/cairn-wayland-check" $extra/test/; cp "$bin/cairn-console" "$bin/cairn-games" $extra/usr/bin/
  app() { printf '[Desktop Entry]\nType=Application\nName=%s\nExec=%s\nStartupWMClass=%s\nCategories=Game;\n' "$1" "$2" "$3" > "$extra/root/.local/share/applications/$3.desktop"; }
  app "Juego 1" "/test/cairn-wayland-check --game juego-1 fullscreen every=16" juego-1
  app "Juego 2" "/usr/bin/sleep 80" juego-2
  printf '#!/usr/bin/bash\nfor p in /proc/[0-9]*; do read -r n < $p/comm; case $n in cairn-compositor|cairn-composito|cairn-shell|cairn-console|cairn-wayland-c) s=$(< $p/stat) || continue; s=${s##*) }; set -- $s; echo "$n $((${12} + ${13}))";; esac; done 2> /dev/null\n' > $extra/test/used
  chmod 755 $extra/test/* $extra/usr/bin/*
  GL=1 SECOND=1024x768 STEPS=$here/consumo.sh EXTRA=$extra WORK=${WORK:-/dev/shm/consumo} bash $here/../desktop/fullscreen/run.sh "$bin"; code=$?; rm -r $extra; exit $code
fi
pad() { ask "sh echo $* > /run/pad; sleep 1" > /dev/null; sleep ${REST:-2}; }
# Centésimas de segundo por segundo, de cada programa. Lo mide la máquina sola: a mitad nadie
# le pregunta nada.
spend() {
  local span=${SPAN:-12}
  ask "sh (/test/used > /a; sleep $span; /test/used > /b) & sleep 0" > /dev/null; sleep $((span + 2))
  ask "sh awk -v span=$span 'NR == FNR { a[\$1] += \$2; next } { b[\$1] += \$2 } END { for (n in b) { d = (b[n] - a[n]) / span; t += d; line = line sprintf(\" %s=%.1f\", n, d) } printf \"gasto total=%.1f%s\", t, line; print \"\" }' /a /b" | tr -d '\r' | sed -n "s/^gasto/$1:/p"
}
# Con GPU virtual no hay capturas desde fuera.
calm() { sleep 1.5; }
move 640 360
ask 'sh echo game_meter=no > /root/.config/cairn/desktop.conf; cairn-games --scan; mkfifo /run/pad; (sleep infinity > /run/pad &) ; /test/cairn-wayland-check --xbox < /run/pad > /xbox.log 2>&1 & sleep 3' > /dev/null
ask 'sh grep -ao "\"renderer\":\"[^\"]*\"" /comp.log'
spend "escritorio quieto"
pad guide; sleep 3; spend "portada quieta"
pad a; sleep 4; spend "jugando"
pad guide; spend "panel sobre el juego"
pad down down a; sleep 3; spend "portada con el juego abierto"
pad right a; SPAN=8 spend "abriendo otro"
ask 'sh grep -ah console /shell.log | tail -12'
