#!/usr/bin/bash
# El modo consola en una máquina de prueba, con un mando de Xbox de mentira: el botón central
# lo abre, se elige un juego, el juego no recibe lo que se pulsa en la consola y, con él
# delante, el mismo botón saca el panel. Uso: consola.sh [CARPETA_DE_BINARIOS].
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); bin=${1:-/usr/bin}; extra=$(mktemp -d); mkdir -p $extra/test $extra/usr/bin $extra/root/.local/share/applications
  cp "$bin/cairn-wayland-check" $extra/test/; cp "$bin/cairn-console" "$bin/cairn-games" $extra/usr/bin/
  for n in 1 2 3; do
    printf '[Desktop Entry]\nType=Application\nName=Juego %s\nExec=/test/cairn-wayland-check --game juego-%s fullscreen\nStartupWMClass=juego-%s\nCategories=Game;\n' $n $n $n > $extra/root/.local/share/applications/juego-$n.desktop
  done
  chmod 755 $extra/test/* $extra/usr/bin/*
  STEPS=$here/consola.sh EXTRA=$extra WORK=${WORK:-/dev/shm/consola} bash $here/../desktop/fullscreen/run.sh "$bin"; code=$?; rm -r $extra; exit $code
fi
failures=0
result() { if [ $1 = 0 ]; then echo "bien  $2"; else echo "MAL   $2 — ${3:-}"; failures=$((failures + 1)); fi; }
pad() { ask "sh echo $* > /run/pad; sleep 1" > /dev/null; calm; }
# Lo último que contó la consola y las ventanas abiertas.
state() { ask 'sh grep -ah "\"console\"" /shell.log | tail -1' | tr -d '\r\n'; }
says() { local now; for _ in 1 2 3 4 5 6 7 8; do now=$(state); case $now in *"$2"*) break;; esac; sleep 1; done; case $now in *"$2"*) result 0 "$1";; *) result 1 "$1" "dice: $now";; esac; }
running() { ask 'sh for p in /proc/[0-9]*; do tr "\0" " " < $p/cmdline 2> /dev/null; echo; done | grep -ac "^/test/cairn-wayland-check --game juego-'$1' "; true' | tr -d '\r\n'; }
heard() { ask 'sh wc -l < /pad.log' | tr -d '\r\n'; }
move 640 360
ask 'sh echo game_meter=no > /root/.config/cairn/desktop.conf; cairn-games --scan; mkfifo /run/pad; (sleep infinity > /run/pad &) ; /test/cairn-wayland-check --xbox < /run/pad > /xbox.log 2>&1 & sleep 3' > /dev/null
# El último en conectarse es el mando. Quien lo escucha hace de juego (o de Steam).
ask 'sh node=$(grep -A5 "X-Box 360" /proc/bus/input/devices | grep -o "event[0-9]*"); echo $node; /test/cairn-wayland-check --pad-log /dev/input/$node > /pad.log 2>&1 & sleep 1' 
pad guide; says "el botón central abre la portada" '"home"'; shot consola-portada
before=$(heard); pad right right left; pad rb; shot consola-biblioteca; pad rb; pad down; shot consola-sistema; pad b
result $(($(heard) - before)) "lo que se pulsa en la consola no llega a los programas" "llegaron $(($(heard) - before)) avisos"
pad b; says "B en la portada sale al escritorio" '"hidden"'
before=$(heard); pad x; result $(($(heard) - before != 2)) "y el mando vuelve a ser de todos" "llegaron $(($(heard) - before))"
pad guide; says "se abre otra vez" '"home"'
pad a; says "A abre el juego y la consola se quita" '"hidden"'
result $(($(running 1) != 1)) "el juego está abierto" "hay $(running 1)"; shot consola-jugando
pad guide; says "jugando, el mismo botón saca el panel" '"panel"'; shot consola-panel
# Colores de la franja del dock a la derecha del panel: el juego y su sombra son unos pocos.
colours=$(tail -c +$((16 + 650 * 3840)) $work/consola-panel.ppm | head -c $((50 * 3840)) | od -An -v -tx1 -w3 | awk 'NR % 1280 > 520' | sort -u | wc -l)
result $((colours > 300)) "el dock no asoma sobre el juego" "$colours colores"
before=$(heard); pad down right; result $(($(heard) - before)) "el juego no recibe lo del panel" "llegaron $(($(heard) - before))"
pad guide; says "y lo quita" '"hidden"'
ask 'sh grep -ah game_mode /comp.log' > $work/modos; result $(($(grep -c '"off"' $work/modos) > 0)) "el modo juego sigue encendido con el panel" "$(tr -d '\r\n' < $work/modos)"
pad guide; pad up; pad a; says "cerrar el juego pide otra pulsación" '"panel"'; shot consola-cerrar
result $(($(running 1) != 1)) "sigue abierto"
pad a; sleep 2; says "a la segunda se cierra y vuelve la portada" '"home"'; result $(($(running 1) != 0)) "ya no está" "hay $(running 1)"; shot consola-vuelta
pad right a; says "se abre otro" '"hidden"'; result $(($(running 2) != 1)) "el segundo juego" "hay $(running 2)"
ask 'sh for p in /proc/[0-9]*; do grep -aq "juego-2" $p/cmdline 2> /dev/null && grep -aq "^/test/cairn-wayland-check" $p/cmdline && kill ${p#/proc/}; done; sleep 5' > /dev/null
says "si el juego se cierra solo, vuelve la portada" '"home"'
key esc; says "Esc también sale" '"hidden"'
key meta_l-g; says "Super + G la abre con el teclado" '"home"'; shot consola-teclado
key ret; sleep 2; says "Intro abre el juego" '"hidden"'
key meta_l-g; says "Super + G, con el juego delante, saca el panel" '"panel"'
key esc
# Con el filtro del núcleo el botón central no llega a nadie más; sin él, el compositor lo ve
# igual, pero también quien lea el mando.
if ask 'sh grep -c "Gamepad guide button" /proc/bus/input/devices' | grep -q 1; then
  result $(ask 'sh grep -c guide /pad.log; true' | tr -dc 0-9) "ningún programa ve el botón central" "lo vieron"
  result $(($(ask 'sh grep -c "+ x" /pad.log; true' | tr -dc 0-9) == 0)) "y los demás botones sí" "no llegó ninguno"
else echo "núcleo sin el filtro: el botón central también llega a los programas"; fi
echo "milisegundos hasta verse: $(ask 'sh grep -ah shown_ms /shell.log' | tr -dc '0-9\n' | tr '\n' ' ')"
echo "memoria de la consola escondida: $(ask 'sh for p in /proc/[0-9]*; do grep -aq "^cairn-console" $p/cmdline 2> /dev/null && grep VmRSS $p/status; done' | tr -d '\r\n')"
pad guide; pad down down a; says "del panel se pasa a la portada" '"home"'
pad b; says "y de ahí al escritorio" '"hidden"'; shot consola-escritorio
colours=$(tail -c +$((16 + 650 * 3840)) $work/consola-escritorio.ppm | head -c $((50 * 3840)) | od -An -v -tx1 -w3 | awk 'NR % 1280 > 520' | sort -u | wc -l)
result $((colours < 300)) "con el juego apartado, no encima" "$colours colores"; result $(($(running 1) + $(running 2) < 1)) "y sin cerrarlo" "ya no está"
echo "--- registros"; ask log; [ $failures = 0 ] || { ask why; ask 'sh tail -n 5 /pad.log; cat /xbox.log; grep -ah console /shell.log | tail -20'; }
echo "fallos: $failures"
