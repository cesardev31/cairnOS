#!/usr/bin/bash
# Un juego a pantalla completa en una máquina de prueba: retiene el ratón, su cursor vuelve
# y las ventanas de otros programas no le quitan el teclado ni sacan la barra y el dock.
# Uso: juego.sh [CARPETA_DE_BINARIOS] — el juego es `cairn-wayland-check --game`.
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); extra=$(mktemp -d); mkdir $extra/test
  cp "${CHECK:-$here/../../../sysroot/usr/bin/cairn-wayland-check}" $extra/test/; chmod 755 $extra/test/*
  STEPS=$here/juego.sh EXTRA=$extra bash $here/run.sh "$@"; code=$?; rm -r $extra; exit $code
fi
failures=0
rel() { event "{\"type\":\"rel\",\"data\":{\"axis\":\"x\",\"value\":$1}},{\"type\":\"rel\",\"data\":{\"axis\":\"y\",\"value\":$2}}"; sleep .4; }
tap() { btn true $1; btn false $1; sleep .6; }
start() { ask "sh /test/cairn-wayland-check --game $1 ${3:-} > /$2.log 2>&1 & echo \$! > /$2.pid; sleep 2" > /dev/null; calm; }
stop() { ask "sh kill \$(cat /$1.pid); sleep 1" > /dev/null; calm; }
mark() { ask "sh wc -l < /juego.log > /mark" > /dev/null; }
# Lo que el juego recibió desde la última marca, sin repetidos.
got() { ask 'sh tail -n +$(($(cat /mark) + 1)) /juego.log | sort -u | tr "\n" ";"; echo' | tr -d "\r\n"; }
result() { if [ $1 = 0 ]; then echo "bien  $2"; else echo "MAL   $2 — $3"; failures=$((failures + 1)); fi; }
# Lo que tiene que llegar se espera: la máquina de prueba va atrasada.
wants() { local text; for _ in 1 2 3 4 5 6; do text=$(got); case ";$text" in *"$2"*) break;; esac; sleep 1; done; case ";$text" in *"$2"*) result 0 "$1";; *) result 1 "$1" "recibió: ${text:0:160}";; esac; }
avoids() { local text; sleep 1; text=$(got); case ";$text" in *"$2"*) result 1 "$1" "recibió: ${text:0:160}";; *) result 0 "$1";; esac; }
colours() { tail -c +$((16 + $2 * 1280 * 3)) $work/$1.ppm | head -c $(($3 * 1280 * 3)) | od -An -v -tx1 -w3 | sort -u | wc -l; }
hidden() { calm; shot $2; local n=$(($(colours $2 0 40) + $(colours $2 640 80))); result $((n > 60)) "$1" "se ven ($n colores)"; }

move 640 360; ask 'sh : > /juego.log; echo 0 > /mark' > /dev/null
# El medidor lo prueba medidor.sh; aquí solo estorbaría al mirar los colores de la barra.
ask "sh echo game_meter=no > /root/.config/cairn/desktop.conf" > /dev/null
start steam_app_1 juego fullscreen; move 600 300
wants "el juego recibe el ratón" "pointer enter"
wants "le dicen que su cursor ya se vio" "cursor seen"
mark; key c; key c; key c
avoids "esconder y sacar el cursor tres veces" "cursor blocked"
mark; tap left; wants "retiene el ratón" ";locked"
mark; rel 60 0; rel 0 -40
wants "retenido, le llega cuánto se movió" "relative "
avoids "y el puntero no se mueve" "motion "
mark; start steam aviso
avoids "un aviso de Steam no le quita el teclado" "keyboard leave"
avoids "ni el ratón" "unlocked"
hidden "ni saca la barra y el dock" aviso
stop aviso; avoids "tampoco al cerrarse" "keyboard leave"
mark; key alt-tab; calm; wants "Alt + Tab con el ratón quieto suelta el ratón" "unlocked"
wants "y le quita el teclado" "keyboard leave"; calm
mark; key alt-tab; calm
wants "al volver tiene el teclado" "keyboard enter"
wants "vuelve a retener el ratón" ";locked"
wants "y a poner su cursor" "cursor set"
hidden "la barra y el dock siguen escondidos" vuelta
tap left; mark; tap right; wants "también puede confinarlo a su ventana" ";confined"
rel 3000 0; rel 3000 0; avoids "y no se sale" "pointer leave"
mark; key meta_l-spc; key esc; start org.otra otra; wants "lo que se abre desde el escritorio sí pasa delante" "keyboard leave"
mark; stop otra; wants "al cerrarlo, el juego recupera el teclado sin hacer clic" "keyboard enter"
hidden "y la barra y el dock se esconden" cerrar
# La app que dibuja su cabecera no lleva otra: ni semáforo de Cairn ni franja encima.
red() { calm; shot $1; tail -c +17 $work/$1.ppm | od -An -v -tx1 -w3 | grep -c "ff 5f 57" || true; }
stop juego
start org.con.marco marco; n=$(red con-marco); result $((n < 20)) "una app normal lleva el semáforo de Cairn" "no se ve"; stop marco
start org.propia propia own-header; text=$(ask 'sh cat /propia.log' | tr -d "\r")
case $text in *"header own"*) n=0;; *) n=1;; esac; result $n "a la que pide su propia cabecera se le concede" "$text"
n=$(red propia); result $((n > 0)) "y no lleva la de Cairn" "se ve su semáforo"; stop propia
echo "--- registros"; ask log; [ $failures = 0 ] || ask why
echo "fallos: $failures"
