#!/usr/bin/bash
# El modo consola en una máquina de prueba, con un mando de Xbox de mentira: el botón central
# abre la portada, que ocupa el sitio del escritorio; los juegos y las demás ventanas salen
# encima, colocados por el compositor, y con uno delante el mismo botón saca el panel. Con
# SECOND=1024x768 hay otra pantalla, que sigue siendo el escritorio.
# Uso: consola.sh [CARPETA_DE_BINARIOS].
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); bin=${1:-/usr/bin}; extra=$(mktemp -d); mkdir -p $extra/test $extra/usr/bin $extra/root/.local/share/applications
  cp "$bin/cairn-wayland-check" $extra/test/; cp "$bin/cairn-console" "$bin/cairn-games" $extra/usr/bin/
  app() { printf '[Desktop Entry]\nType=Application\nName=%s\nExec=%s\nStartupWMClass=%s\nCategories=%s;\n' "$1" "$2" "$3" "$4" > "$extra/root/.local/share/applications/$3.desktop"; }
  app "Juego 1" "/test/cairn-wayland-check --game juego-1 fullscreen" juego-1 Game
  app "Juego 2" "/test/cairn-wayland-check --game juego-2" juego-2 Game
  app "Juego 3" "/test/tienda" juego-3 Game
  app "Tienda" "/test/cairn-wayland-check --game tienda" tienda Network
  # Un juego que pasa antes por su tienda, como los de Steam.
  printf '#!/usr/bin/bash\n/test/cairn-wayland-check --game tienda > /dev/null &\nsleep 45\nexec /test/cairn-wayland-check --game juego-3\n' > $extra/test/tienda
  # Uno que no responde. Con otro nombre: lo que se llama cairn- no se cierra nunca a la fuerza.
  cp "$bin/cairn-wayland-check" $extra/test/terco
  chmod 755 $extra/test/* $extra/usr/bin/*
  STEPS=$here/consola.sh EXTRA=$extra WORK=${WORK:-/dev/shm/consola} bash $here/../desktop/fullscreen/run.sh "$bin"; code=$?; rm -r $extra; exit $code
fi
failures=0
result() { if [ $1 = 0 ]; then echo "bien  $2"; else echo "MAL   $2 — ${3:-}"; failures=$((failures + 1)); fi; }
pad() { ask "sh echo $* > /run/pad; sleep 1" > /dev/null; calm; }
hold() { ask "sh echo +guide > /run/pad; sleep .7; echo -guide > /run/pad; sleep 1" > /dev/null; calm; }
# Lo último que contó la consola y las ventanas abiertas.
state() { ask 'sh grep -ah "\"console\"" /shell.log | tail -1' | tr -d '\r\n'; }
says() { local now; for _ in 1 2 3 4 5 6 7 8; do now=$(state); case $now in *"$2"*) break;; esac; sleep 1; done; case $now in *"$2"*) result 0 "$1";; *) result 1 "$1" "dice: $now";; esac; }
running() { ask 'sh for p in /proc/[0-9]*; do cat $p/cmdline 2> /dev/null | tr "\0" " "; echo; done | grep -ac "^/test/[a-z-]* --game '$1' "; true' | tr -d '\r\n'; }
finish() { ask 'sh for p in /proc/[0-9]*; do cat $p/cmdline 2> /dev/null | tr "\0" " " | grep -aq "^/test/cairn-wayland-check --game '$1' " && kill ${p#/proc/}; done; sleep '${2:-4} > /dev/null; calm; }
heard() { ask 'sh wc -l < /pad.log' | tr -d '\r\n'; }
told() { ask "sh grep -a '$1' /comp.log | tail -1" | tr -d '\r\n'; }
# Colores de la franja del dock en una captura, sin las esquinas: los de un juego o la portada son pocos.
strip() { tail -c +$((16 + 650 * 3840)) $work/$1.ppm | head -c $((50 * 3840)) | od -An -v -tx1 -w3 | awk 'NR % 1280 > 520 && NR % 1280 < 1000' | sort -u | wc -l; }
dot() { tail -c +$((16 + ($3 * ${4:-1280} + $2) * 3)) $work/$1.ppm | head -c 3 | od -An -tx1 | tr -d ' \n'; }
move 640 360
ask 'sh echo game_meter=no > /root/.config/cairn/desktop.conf; cairn-games --scan; mkfifo /run/pad; (sleep infinity > /run/pad &) ; /test/cairn-wayland-check --xbox < /run/pad > /xbox.log 2>&1 & sleep 3' > /dev/null
# El último en conectarse es el mando. Quien lo escucha hace de juego (o de Steam).
ask 'sh node=$(grep -A5 "X-Box 360" /proc/bus/input/devices | grep -o "event[0-9]*"); echo $node; /test/cairn-wayland-check --pad-log /dev/input/$node > /pad.log 2>&1 & sleep 1' > /dev/null
[ -z "${SECOND:-}" ] || { plug; move 640 360; }
shot consola-antes
echo "— la portada"
pad guide; says "el botón central abre la portada" '"home"'; shot consola-portada
case $(told '"stage"') in *'"on"'*) result 0 "y el compositor le da la pantalla";; *) result 1 "y el compositor le da la pantalla" "$(told stage)";; esac
result $(($(strip consola-portada) > 300)) "sin dock ni barra" "$(strip consola-portada) colores"
before=$(heard); pad right right left; pad rb; shot consola-biblioteca; pad rb; pad down; shot consola-sistema; pad b
result $(($(heard) - before)) "lo que se pulsa en la consola no llega a los programas" "llegaron $(($(heard) - before)) avisos"
pad b; says "B en la portada no saca del modo" '"home"'; shot consola-sigue
result $(($(strip consola-sigue) > 300)) "y el escritorio no asoma"
echo "— un juego a pantalla completa"
pad left left; pad a; says "A abre el juego y la portada queda detrás" '"hidden"'; shot consola-jugando
result $(($(running juego-1) != 1)) "el juego está abierto" "hay $(running juego-1)"
before=$(heard); pad x; result $(($(heard) - before != 2)) "y el mando es suyo" "llegaron $(($(heard) - before))"
pad guide; says "el mismo botón saca el panel" '"panel"'; shot consola-panel
result $(($(strip consola-panel) > 300)) "el dock no asoma sobre el juego" "$(strip consola-panel) colores"
before=$(heard); pad down right; result $(($(heard) - before)) "el juego no recibe lo del panel" "llegaron $(($(heard) - before))"
pad guide; says "y lo quita" '"hidden"'
ask 'sh grep -ah game_mode /comp.log' > $work/modos; result $(($(grep -c '"off"' $work/modos) > 0)) "el modo juego sigue encendido con el panel" "$(tr -d '\r\n' < $work/modos)"
pad guide; pad down down a; says "del panel se pasa a la portada" '"home"'; shot consola-juego-detras
result $(($(running juego-1) != 1)) "sin cerrar el juego"
pad guide; says "y el botón central vuelve a él" '"hidden"'
pad guide; pad up; pad a; says "cerrar el juego pide otra pulsación" '"panel"'; shot consola-cerrar
result $(($(running juego-1) != 1)) "sigue abierto"
# La confirmación caduca y mirar todo esto lleva lo suyo: se empieza otra vez, seguido.
pad b; pad guide; pad up; pad a a; sleep 1; says "a la segunda se cierra y ya está la portada" '"home"'; result $(($(running juego-1) != 0)) "ya no está" "hay $(running juego-1)"; shot consola-vuelta
echo "— un juego en ventana"
pad right a; says "se abre otro, que no pide pantalla completa" '"hidden"'; shot consola-ventana
case $(told '"stage":"window"') in *juego-2*Full*true*) result 0 "el compositor lo pone a pantalla completa";; *) result 1 "el compositor lo pone a pantalla completa" "$(told '"stage":"window"')";; esac
echo "— lo abierto"
pad guide; pad down down a; pad left left right a; says "con dos juegos abiertos" '"hidden"'
hold; says "mantener el botón enseña lo que hay abierto" '"open"'; shot consola-abierto
pad a; says "y A cambia de juego" '"hidden"'; shot consola-cambio
hold; pad b; says "B lo quita" '"hidden"'
finish juego-1; finish juego-2; says "si los juegos se cierran solos, vuelve la portada" '"home"'
echo "— la tienda de un juego"
pad left left right right a; sleep 2; shot consola-tienda; says "la ventana de la tienda no tapa la espera" '"launch"'
result $(($(running tienda) != 1)) "aunque está abierta"
for _ in $(seq 30); do [ "$(running juego-3)" = 1 ] && break; sleep 2; done; sleep 3; says "y el juego sale cuando llega" '"hidden"'; shot consola-tercero
finish juego-3; says "al cerrarlo, la portada" '"home"'
hold; shot consola-apps; pad right a; says "la tienda se ve si se elige" '"hidden"'; shot consola-app
case $(told '"stage":"window"') in *juego-3*) ;; *) result 1 "orden de las ventanas" "$(told '"stage":"window"')";; esac
finish tienda; says "y al cerrarla, la portada" '"home"'
echo "— el aviso de un juego"
ask 'sh WAYLAND_DISPLAY=cairn-t /test/cairn-wayland-check --game steam_app_0 notice > /aviso.log 2>&1 & sleep 2' > /dev/null; calm; shot consola-aviso
case $(told '"stage":"window"') in *steam_app_0*Center*true*) result 0 "sale a su tamaño, en el centro";; *) result 1 "sale a su tamaño, en el centro" "$(told '"stage":"window"')";; esac
result $((0x$(dot consola-aviso 226 395) * 2 >= 0x$(dot consola-vuelta 226 395))) "y la portada se oscurece detrás" "$(dot consola-vuelta 226 395) → $(dot consola-aviso 226 395)"
finish steam_app_0 2; says "al contestarlo, la portada" '"home"'; shot consola-sin-aviso
result $((0x$(dot consola-sin-aviso 226 395) * 2 < 0x$(dot consola-vuelta 226 395))) "y vuelve a verse clara" "$(dot consola-sin-aviso 226 395)"
echo "— un juego que no responde"
ask 'sh SteamAppId=7 WAYLAND_DISPLAY=cairn-t /test/terco --game steam_app_7 stubborn > /terco.log 2>&1 & sleep 2' > /dev/null; calm; says "está abierto" '"hidden"'
pad guide; pad up; pad a a; sleep 4; shot consola-terco; result $(($(running steam_app_7) != 1)) "no hace caso cuando se le pide que se cierre" "hay $(running steam_app_7)"
pad a a; says "con el cierre forzado vuelve la portada" '"home"'; sleep 1; result $(($(running steam_app_7) != 0)) "y ya no está" "hay $(running steam_app_7)"
result $(ask 'sh kill -0 $f && kill -0 $s && echo 0 || echo 1' | tr -dc 01) "lo demás sigue abierto"
echo "— el teclado"
key esc; says "Esc en la portada no saca del modo" '"home"'
key right; key ret; sleep 2; says "Intro abre el juego" '"hidden"'
key meta_l-g; says "Super + G, con el juego delante, saca el panel" '"panel"'
key esc; says "y Esc lo quita" '"hidden"'
if [ -n "${SECOND:-}" ]; then
  echo "— dos pantallas"
  shot consola-otra 1; result $(($(dot consola-otra 500 400 1024 | tr -d '0' | wc -c) == 0)) "la otra pantalla sigue siendo el escritorio" "$(dot consola-otra 500 400 1024)"
  move 1800 400; ask 'sh WAYLAND_DISPLAY=cairn-t /test/cairn-wayland-check --game nota > /nota.log 2>&1 & sleep 2' > /dev/null; calm; shot consola-dos; shot consola-dos-otra 1
  says "lo que se abre en ella no quita el juego" '"hidden"'
  result $(($(ask 'sh grep -ac "app_id\":\"nota" /comp.log' | tr -dc 0-9) == 0)) "y se abrió"
  pad guide; says "y el mando sigue llamando a la consola" '"panel"'; pad down down a; says "a la portada" '"home"'
  move 640 360; pad rb rb; pad down; shot consola-pantallas; pad right; sleep 2
  case $(told '"stage":"on"') in *cairn-output-0*) result 1 "la consola se muda a la otra pantalla" "$(told '"stage":"on"')";; *) result 0 "la consola se muda a la otra pantalla";; esac
  shot consola-mudada 1; shot consola-mudada-principal
  result $(($(strip consola-mudada-principal) < 300)) "y la principal vuelve a ser el escritorio" "$(strip consola-mudada-principal) colores"
  pad down right; sleep 1; shot consola-negro
  result $(($(dot consola-negro 300 500 | tr -d 0 | wc -c) != 0)) "la otra se puede dejar en negro" "$(dot consola-negro 300 500)"
  pad left; pad up left; sleep 2
  finish nota 2
else
  pad guide; pad down down a; says "a la portada" '"home"'
fi
echo "— la salida"
# Sin juegos abiertos, el botón central lleva a la fila con la que se sale.
pad b; finish juego-1 2; finish juego-2 2; pad guide; shot consola-salir; pad a; says "«Volver al escritorio» sale del modo" '"off"'; shot consola-escritorio
result $(($(strip consola-escritorio) < 300)) "el escritorio está como antes" "$(strip consola-escritorio) colores"
result $(ask 'sh kill -0 $f && echo 0 || echo 1' | tr -dc 01) "y la ventana que había sigue ahí"
# Con el filtro del núcleo el botón central no llega a nadie más; sin él, el compositor lo ve
# igual, pero también quien lea el mando.
if ask 'sh grep -c "Gamepad guide button" /proc/bus/input/devices' | grep -q 1; then
  result $(ask 'sh grep -c guide /pad.log; true' | tr -dc 0-9) "ningún programa ve el botón central" "lo vieron"
  result $(($(ask 'sh grep -c "+ x" /pad.log; true' | tr -dc 0-9) == 0)) "y los demás botones sí" "no llegó ninguno"
else echo "núcleo sin el filtro: el botón central también llega a los programas"; fi
echo "milisegundos hasta verse: $(ask 'sh grep -ah shown_ms /shell.log' | tr -dc '0-9\n' | tr '\n' ' ')"
pad guide; pad a; sleep 2
echo "memoria de la consola detrás de un juego: $(ask 'sh for p in /proc/[0-9]*; do grep -aq "^cairn-console" $p/cmdline 2> /dev/null && grep VmRSS $p/status; done' | tr -d '\r\n')"
ask 'sh for p in /proc/[0-9]*; do grep -aq "^cairn-console" $p/cmdline 2> /dev/null && kill -9 ${p#/proc/}; done; sleep 2' > /dev/null; calm; shot consola-caida
case $(told '"stage"') in *'"off"'*) result 0 "si la consola se cae, vuelve el escritorio";; *) result 1 "si la consola se cae, vuelve el escritorio" "$(told stage)";; esac
echo "--- registros"; ask log; [ $failures = 0 ] || { ask why; ask 'sh tail -n 5 /pad.log; cat /xbox.log; grep -ah console /shell.log | tail -20; grep -a "stage\|panic" /comp.log | tail -30'; }
echo "fallos: $failures"
