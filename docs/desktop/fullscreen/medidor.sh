#!/usr/bin/bash
# Modo juego en una máquina de prueba: se activa solo, cuenta bien las imágenes de un juego
# que entrega una cada 40 ms (25 por segundo), los avisos esperan y queda la partida guardada.
# Uso: medidor.sh [CARPETA_DE_BINARIOS] — el juego es `cairn-wayland-check --game`.
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); extra=$(mktemp -d); mkdir $extra/test
  cp "${CHECK:-$here/../../../sysroot/usr/bin/cairn-wayland-check}" $extra/test/; chmod 755 $extra/test/*
  STEPS=$here/medidor.sh EXTRA=$extra bash $here/run.sh "$@"; code=$?; rm -r $extra; exit $code
fi
failures=0; conf=/root/.config/cairn/desktop.conf; saved=/root/.local/state/cairn/games/sessions.jsonl
result() { if [ $1 = 0 ]; then echo "bien  $2"; else echo "MAL   $2 — $3"; failures=$((failures + 1)); fi; }
start() { ask "sh /test/cairn-wayland-check --game $1 ${3:-} > /$2.log 2>&1 & echo \$! > /$2.pid; sleep 2" > /dev/null; }
stop() { ask "sh kill \$(cat /$1.pid); sleep 2" > /dev/null; }
said() { ask "sh grep -cF '$2' /$1.log" | tr -dc 0-9; }
# Hasta dónde llega el medidor, en la fila de sus números (el juego es de un solo color).
wide() { shot $1; tail -c +$((17 + 27 * 1280 * 3)) $work/$1.ppm | head -c $((1280 * 3)) | od -An -v -tx1 -w3 | awk 'NR == 1201 { base = $0 } { row[NR] = $0 } END { for (i = 1; i < 1200; i++) if (row[i] != base) last = i; print last + 0 }'; }
meter() { ask "sh grep -o '^game_meter=.*' $conf" | tr -d '\r\n'; }

move 640 360; start org.normal normal "fullscreen every=40"; sleep 2
result $(($(said comp '"game_mode":"on"') != 0)) "una app a pantalla completa no es un juego" "se activó"
stop normal
start steam_app_2 lanzador every=40; sleep 2
result $(($(said comp '"game_mode":"on"') != 0)) "ni la ventanita de un lanzador" "se activó"
stop lanzador
start steam_app_0 grande "maximized every=40"; sleep 2
result $(($(said comp '"game_mode":"on","app_id":"steam_app_0"') != 1)) "un juego en ventana maximizada también lo activa" "no se activó"
stop grande; result $(($(said comp '"game_mode":"off"') != 1)) "y al cerrarlo se apaga" "sigue"
start steam_app_1 juego "fullscreen every=40"; sleep 4
result $(($(said comp '"game_mode":"on","app_id":"steam_app_1"') != 1)) "un juego a pantalla completa lo activa" "no se activó"
result $(($(said shell '"game-mode","on":true') != 2)) "el escritorio se entera" "no lo supo"
w=$(wide simple); result $((w < 60 || w > 160)) "el medidor sale en la esquina" "ancho $w"
key meta_l-f; sleep 2; now=$(meter); w=$(wide completo); result $((w < 200)) "Super + F enseña el completo" "$now, ancho $w"
key meta_l-f; sleep 2; now=$(meter); w=$(wide apagado); result $((w > 0)) "otra vez lo quita" "$now, ancho $w"
key meta_l-f; sleep 2; now=$(meter); w=$(wide otra); result $((w < 60 || w > 160)) "y otra vuelve al simple" "$now, ancho $w"
ask "sh gdbus call --session --dest org.freedesktop.Notifications --object-path /org/freedesktop/Notifications --method org.freedesktop.Notifications.Notify Chat 0 \"\" Hola mundo [] {} 5000" | grep -a .
sleep 10; stop juego
result $(($(said shell '"on":false,"waiting":1') != 1)) "al salir cuenta el aviso que esperaba" "$(ask 'sh grep -a game-mode /shell.log')"
line=$(ask "sh cat $saved" | tr -d '\r' | grep -a '"app"' | tail -1); echo "partida: $line"
fps=$(sed 's/.*"fps":\([0-9]*\).*/\1/' <<< "$line"); [[ $fps =~ ^[0-9]+$ ]] || fps=0
result $((fps < 23 || fps > 26)) "la partida guardada dice 25 FPS" "dice $fps"
case $line in *'"app":"steam_app_1"'*'"width":1280,"height":720'*) n=0;; *) n=1;; esac; result $n "con el juego y la resolución" "$line"
echo "NTSYNC: $(ask 'sh ls -l /dev/ntsync 2>&1' | tr -d '\r')"
echo "--- registros"; ask log; [ $failures = 0 ] || ask why
echo "fallos: $failures"
