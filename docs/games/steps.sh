# Pasos de run.sh.
failures=0
check() { if printf '%s' "$2" | grep -qF -- "$3"; then echo "bien  $1"; else echo "MAL   $1: $2"; failures=$((failures + 1)); fi; }
without() { if printf '%s' "$2" | grep -qF -- "$3"; then echo "MAL   $1: $2"; failures=$((failures + 1)); else echo "bien  $1"; fi; }
type() { local i; for i in $(echo "$1" | sed 's/./& /g'); do key $i; done; }
library=/root/.cache/cairn/games/library.json
move 640 360
key meta_l-spc; calm; key esc; sleep 3
found=$(ask "sh cairn-games --list")
check "abrir la caja de apps busca los juegos sola" "$found" "Metro: Last Light Redux"
check "los de Flathub también" "$found" SuperTux
without "las herramientas de Steam no son juegos" "$found" Runtime
without "Steam no es un juego" "$found" '"name":"Steam"'
key meta_l-spc; calm; type metro; calm; shot buscador
key ret; sleep 3; calm; shot abierto
check "Súper+Espacio, «metro», Intro: lo abre con Steam" "$(ask 'sh cat /root/pedido')" "-silent @@u steam://rungameid/287390 @@"
check "queda como lo último jugado" "$(ask 'sh cat /root/.local/state/cairn/games-played')" steam_app_287390
key alt-f4; sleep 1
key meta_l-spc; calm; type juegos; key ret; sleep 5; sleep 3; calm; shot juegos
key ret; sleep 3; calm
check "Intro en la app Juegos juega el último" "$(ask 'sh wc -l < /root/pedido')" 2
shot jugando
ask 'sh cp /test/appmanifest_400.acf /root/.local/share/Steam/steamapps/' > /dev/null
key meta_l-spc; calm; key esc; sleep 3
check "un juego recién instalado aparece solo" "$(ask 'sh cairn-games --list')" Portal
echo "tiempo de búsqueda: $(ask 'sh time cairn-games --scan' | grep real)"
echo "--- registros"; ask log; [ $failures = 0 ] || ask why
echo "fallos: $failures"
