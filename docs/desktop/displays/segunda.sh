#!/usr/bin/bash
# Lo que se abre un momento sale en la pantalla del puntero, en una máquina de prueba con dos
# pantallas: vista de ventanas, buscador, Alt + Tab, menús, capturas y recorte.
# Uso: segunda.sh [CARPETA_DE_BINARIOS]
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); root=$here/../../..; extra=$(mktemp -d); mkdir $extra/test
  cp "${CHECK:-$root/sysroot/usr/bin/cairn-wayland-check}" $extra/test/; cp "${1:-/usr/bin}/cairn-screencast" $extra/test/
  SECOND=1024x768 STEPS=$here/segunda.sh EXTRA=$extra bash $root/docs/desktop/fullscreen/run.sh "$@"; code=$?; rm -r $extra; exit $code
fi
failures=0
check() { if printf '%s' "$2" | grep -qF -- "$3"; then echo "bien  $1"; else echo "MAL   $1: $2 (se quería: $3)"; failures=$((failures + 1)); fi; }
last() { ask "sh grep -F '$1' /${2:-shell}.log | tail -1"; }
# Las dos pantallas, y cuáles cambiaron desde `look`.
look() { calm; shot principal; shot segunda 1; cp $work/principal.ppm $work/antes0.ppm; cp $work/segunda.ppm $work/antes1.ppm; }
changed() {
  calm; shot principal; shot ${1:-segunda} 1; local which=
  cmp -s $work/principal.ppm $work/antes0.ppm || which=principal
  cmp -s $work/${1:-segunda}.ppm $work/antes1.ppm || which="$which segunda"
  echo ${which:-ninguna}
}
dock() { tail -c +$((16 + 640 * 1280 * 3)) $work/$1.ppm | head -c $((80 * 1280 * 3)) | od -An -v -tx1 -w3 | sort -u | wc -l; }

plug
check "la segunda amplía el escritorio" "$(last '"displays":"extra"' comp)" '"x":1280,"y":0,"w":1024,"h":768,"mirror":false'
move 1800 400; calm
ask 'sh export WAYLAND_DISPLAY=cairn-t; /usr/lib/cairn/foot -T segunda -o main.font=monospace:size=10 -o main.initial-window-size-pixels=600x400 cat > /foot2.log 2>&1 & sleep 3' > /dev/null
move 1801 700; look
key meta_l-up; check "la vista de ventanas sale solo en la segunda" "$(changed vista)" segunda
check "y solo con la suya" "$(last '"window-overview"')" '"open":true,"windows":1'
key esc; move 1800 701; calm

move 640 640; look; key meta_l-up
check "con el puntero en la principal, sale en la principal" "$(changed)" principal
check "también con la suya" "$(last '"window-overview"')" '"open":true,"windows":1'
key esc; calm

move 1800 700; look; key meta_l-spc
check "el buscador sale en la segunda" "$(changed buscador)" segunda
key a; check "y recibe el teclado" "$(last launcher-query)" '"query":"a"'
move 1700 268; calm; btn true right; btn false right; calm; shot menu 1
check "el menú de una app sale en la segunda" "$(last '"screen"')" '"layer":"Menu","x":1280,"y":0'
check "y es el suyo" "$(last '"context-menu"')" '"source":"Launcher"'
key esc; calm; key esc; calm; key esc; calm; move 1800 700

look; qmp '{"execute":"input-send-event","arguments":{"events":[{"type":"key","data":{"down":true,"key":{"type":"qcode","data":"alt"}}}]}}'
key tab; check "Alt + Tab sale en la segunda" "$(changed cambiar)" segunda
qmp '{"execute":"input-send-event","arguments":{"events":[{"type":"key","data":{"down":false,"key":{"type":"qcode","data":"alt"}}}]}}'; calm

key print; sleep 3
check "Impr Pant captura la segunda" "$(last '"screenshot"' comp)" '"size":[1024,768]'
move 640 640; key print; sleep 3
check "y con el puntero en la principal, la principal" "$(last '"screenshot"' comp)" '"size":[1280,720]'
calm; sleep 4

move 1400 720; look; key meta_l-shift-s; sleep 3
check "el recorte sale en la segunda" "$(changed recorte)" segunda
drag 1400 500 1600 600; sleep 2
check "y guarda la zona marcada" "$(last '"snip"')" '"size":[200,100]'

move 1800 700; calm; key meta_l-shift-s; sleep 3
key ret; sleep 2; check "Intro guarda la segunda entera" "$(last '"snip"')" '"size":[1024,768]'

check "se puede compartir en una videollamada" "$(ask 'sh WAYLAND_DISPLAY=cairn-t /test/cairn-screencast --list | tr "\n" " "')" '· 1024 × 768'
move 1800 700; ask 'sh export WAYLAND_DISPLAY=cairn-t; /test/cairn-wayland-check --game maximizada maximized > /max.log 2>&1 & echo $! > /max.pid; sleep 3' > /dev/null
check "lo que se abre maximizado llena la segunda" "$(last '"window":"maximize"' comp)" '"x":1280'
calm; shot principal; colours=$(dock principal)
check "y la principal conserva su dock ($colours colores)" "$([ $colours -gt 60 ] && echo visible)" visible
ask 'sh kill $(cat /max.pid)' > /dev/null; calm

move 1800 700; key meta_l-up; calm; unplug; calm; shot principal
check "al desenchufarla con la vista abierta, el panel vuelve" "$(last '"screen"')" '"x":0,"y":0'
key esc; move 640 640; key meta_l-spc; calm; key b; calm
check "y el escritorio sigue" "$(last launcher-query)" '"query":"b"'
echo "--- registros"; ask log; [ $failures = 0 ] || ask "sh grep -vE 'bluetooth|metrics' /shell.log | tail -n 50; tail -n 15 /comp.log"
echo "fallos: $failures"
