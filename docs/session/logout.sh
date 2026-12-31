#!/usr/bin/bash
# Qué queda abierto al cerrar la sesión, en una máquina de prueba: entra con `cairn-login`,
# abre la sesión gráfica con varios programas, la cierra y mira cuáles siguen.
# Uso: logout.sh CARPETA_DE_BINARIOS CAIRN_SESSION — prueba primero la instalada y luego esa.
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); extra=$(mktemp -d); mkdir $extra/test
  cp "$1/cairn-login" "$1/cairn-compositor" "$1/cairn-shell" $extra/test/; cp "${2:?falta cairn-session}" $extra/test/session-new
  cat > $extra/test/person <<'I'
#!/usr/bin/bash
# La cuenta: abre la sesión $1, sus programas y la cierra a los pocos segundos.
cd; out=~/$2; mkdir $out; export WAYLAND_DISPLAY=cairn-0; unset DBUS_SESSION_BUS_ADDRESS
$1 > $out/session.log 2>&1 & session=$!
for _ in {1..100}; do [ -S /run/user/1000/cairn-0 ] && break; sleep .1; done; sleep 4
# Dentro de un contenedor y en su propia sesión de procesos, como Orca o Steam; no nota
# que la pantalla se fue, y al pedirle que termine guarda.
bwrap --dev-bind / / --unshare-pid --proc /proc --die-with-parent setsid -w bash -c 'exec -a encerrado bash /test/keeper '$out/encerrado &
bash /test/keeper $out/suelto &
bash /test/deaf $out/colgado &
# Lo separado a propósito tiene que seguir.
setsid -f bash /test/keeper $out/separado
sleep 3; /test/list > $out/before
for p in /proc/[0-9]*; do read -r name < $p/comm; read -r _ _ _ parent _ < $p/stat; [ "$name" = cairn-composito ] && [ "$parent" = $session ] && kill ${p#/proc/}; done 2> /dev/null
start=${EPOCHREALTIME/./}; wait $session; echo "salida $? en $(((${EPOCHREALTIME/./} - start) / 1000)) ms" > $out/exit
sleep 1; /test/list > $out/after
I
  cat > $extra/test/keeper <<'I'
trap 'echo guardado > $1.saved; exit' TERM
echo $$ > $1.open; while :; do sleep .1; done
I
  cat > $extra/test/deaf <<'I'
trap '' TERM
echo $$ > $1.open; while :; do sleep .1; done
I
  cat > $extra/test/list <<'I'
#!/usr/bin/bash
# Los programas de la cuenta, sin los `sleep` de los guiones ni la propia prueba.
for p in /proc/[0-9]*; do [ "$(stat -c %u $p)" = 1000 ] || continue; c=$(tr '\0' ' ' < $p/cmdline); case $c in ''|sleep*|*person*|*test/list*|tr*|stat*|sort*) ;; *) echo "$c" ;; esac; done 2> /dev/null | sort
I
  chmod 755 $extra/test/*
  STEPS=$here/logout.sh EXTRA=$extra bash $here/../desktop/fullscreen/run.sh "$1"; code=$?; rm -r $extra; exit $code
fi
fail=0; check() { if [ "$2" = "$3" ]; then echo "bien: $1"; else echo "MAL: $1 (esperaba «$3», hay «$2»)"; fail=1; fi; }
get() { ask "$1" | grep -v '^$' || true; }
count() { get "sh grep -c -- '$2' /home/cesar/$1"; }
ask 'sh kill $s $f; sleep 1; for p in /proc/[0-9]*; do read -r n < $p/comm; [ "$n" = cairn-composito ] && kill ${p#/proc/}; done 2> /dev/null; sleep 1' > /dev/null
ask 'sh chmod 755 / /test /home; mkdir -p /home/cesar; chown -R 1000:1000 /home/cesar; chmod 1777 /tmp /dev/shm; chmod 666 /dev/null; chmod 755 /run/user; rm -f /run/seatd.sock; seatd -g seat > /seatd.log 2>&1 & sleep 1' > /dev/null
visit() { # NOMBRE BINARIO
  echo "== $1"; ask "sh echo 'exec bash /test/person $2 $1' | /test/cairn-login -f cesar > /$1.log 2>&1; touch /$1.done" > /dev/null
  for _ in $(seq 40); do [ -n "$(get "sh ls /$1.done 2> /dev/null")" ] && break; sleep 1; done
  get "sh cat /home/cesar/$1/exit; grep cairn-session: /home/cesar/$1/session.log"
  echo "-- antes:"; get "sh cut -c1-90 /home/cesar/$1/before"; echo "-- después:"; get "sh cut -c1-90 /home/cesar/$1/after"
}
visit instalada /usr/lib/cairn/cairn-session
check "con la instalada se queda abierto el encerrado" "$(($(count instalada/after 'keeper .*encerrado') > 0))" 1
visit nueva /test/session-new
visit repetida /test/session-new
for v in nueva repetida; do
  check "$v: estaba abierto el encerrado" "$(($(count $v/before "keeper .*$v/encerrado") > 0))" 1
  for p in encerrado suelto colgado; do check "$v: $p se cierra" "$(count $v/after "$v/$p")" 0; done
  for p in encerrado suelto; do check "$v: $p guardó antes" "$(get "sh cat /home/cesar/$v/$p.saved")" guardado; done
  check "$v: lo separado sigue" "$(count $v/after "$v/separado")" 1
  for p in cairn-shell cairn-compositor dbus-daemon pipewire bwrap; do check "$v: sin $p" "$(count $v/after "^/usr/bin/$p\|^$p .*$v")" 0; done
done
[ $fail = 0 ] && echo "TODO BIEN" || echo "HAY FALLOS"
