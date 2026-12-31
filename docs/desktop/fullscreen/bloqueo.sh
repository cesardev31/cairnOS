#!/usr/bin/bash
# La sesión no se bloquea mientras se juega, en una máquina de prueba: con un juego delante o
# usando solo el mando. Entra con una cuenta de persona (las del sistema no se bloquean) y con
# el bloqueo a 1 minuto.
# Uso: bloqueo.sh [CARPETA_DE_BINARIOS] — el juego y el mando son `cairn-wayland-check`.
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); extra=$(mktemp -d); mkdir $extra/test
  cp "${CHECK:-$here/../../../sysroot/usr/bin/cairn-wayland-check}" $extra/test/
  cp "${1:-/usr/lib/cairn}/cairn-login" $extra/test/ 2> /dev/null || cp /usr/bin/cairn-login $extra/test/
  cat > $extra/test/person <<'I'
#!/usr/bin/bash
cd; mkdir -p .config/cairn; printf 'game_meter=no\nlock_minutes=1\n' > .config/cairn/desktop.conf
cairn-session > ~/session.log 2>&1 &
for _ in {1..100}; do [ -S /run/user/1000/cairn-0 ] && break; sleep .1; done; sleep 4
export WAYLAND_DISPLAY=cairn-0 XDG_RUNTIME_DIR=/run/user/1000
/test/cairn-wayland-check --game steam_app_1 fullscreen every=40 > ~/juego.log 2>&1 & echo $! > ~/juego.pid
wait
I
  chmod 755 $extra/test/*
  STEPS=$here/bloqueo.sh EXTRA=$extra bash $here/run.sh "$@"; code=$?; rm -r $extra; exit $code
fi
failures=0; home=/home/cesar
result() { if [ $1 = 0 ]; then echo "bien  $2"; else echo "MAL   $2 — $3"; failures=$((failures + 1)); fi; }
locked() { ask "sh grep -acF '\"session\":\"locked\"' $home/session.log" | tr -dc 0-9; }
ask 'sh kill $s $f; sleep 1; for p in /proc/[0-9]*; do read -r n < $p/comm; [ "$n" = cairn-composito ] && kill ${p#/proc/}; done 2> /dev/null; sleep 1' > /dev/null
ask 'sh cp /test/cairn-compositor /test/cairn-shell /usr/bin/; chmod 755 / /test /home /run/user /usr/bin/cairn-*; mkdir -p /home/cesar; chown -R 1000:1000 /home/cesar; chmod 1777 /tmp /dev/shm; chmod 666 /dev/null; rm -f /run/seatd.sock; seatd -g seat > /seatd.log 2>&1 & sleep 1' > /dev/null
ask "sh echo 'exec bash /test/person' | /test/cairn-login -f cesar > /person.log 2>&1 &" > /dev/null
sleep 12; echo "modo juego: $(ask "sh grep -a game_mode $home/session.log" | tr '\r\n' '  ')"
sleep 78; result $(($(locked) != 0)) "jugando 80 s sin teclado ni ratón no se bloquea (el límite es 60)" "se bloqueó"
ask "sh /test/cairn-wayland-check --pad 80 > /pad.log 2>&1 & sleep 1; kill \$(cat $home/juego.pid)" > /dev/null; sleep 78
echo "mando: $(ask 'sh cat /pad.log; ls -l /dev/input | grep js' | tr '\r\n' '  ')"
result $(($(locked) != 0)) "sin juego, usando solo el mando, tampoco" "se bloqueó"
sleep 75; result $(($(locked) != 1)) "sin juego ni mando, se bloquea como siempre" "no se bloqueó"
[ $failures = 0 ] || ask "sh cat /person.log $home/juego.log; tail -n 15 $home/session.log"
echo "fallos: $failures"
