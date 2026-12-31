# Categorías de la caja de apps. Usa la cuenta con juegos de mentira de docs/games:
#   STEPS=docs/desktop/launcher/categorias.sh docs/games/run.sh [CARPETA_DE_BINARIOS]
failures=0
check() { if printf '%s' "$2" | grep -qF -- "$3"; then echo "bien  $1"; else echo "MAL   $1: $2"; failures=$((failures + 1)); fi; }
type() { local i; for i in $(echo "$1" | sed 's/./& /g'); do key $i; done; }
secondary() { move $1 $2; calm; btn true right; btn false right; calm; }
last() { ask "sh grep -F '\"$1\"' /shell.log | tail -1"; }
open() { click 840 676; sleep 1; calm; }
ask 'sh mkdir -p /root/.config/cairn; printf "launcher=compacta\nlauncher_icons=48\n" > /root/.config/cairn/desktop.conf' > /dev/null
move 640 360; key meta_l-spc; calm; key esc; sleep 3

open; shot todas
click 504 257; shot juegos
check "Juegos: los dos juegos, su app y la tienda" "$(last launcher-category)" '"category":"games","apps":4'
click 572 257; shot oficina
check "Oficina solo tiene Notas" "$(last launcher-category)" '"category":"office","apps":1'
type steam; calm; shot busca
check "desde Oficina se busca en todas" "$(last launcher-query)" '"query":"steam","results":3'
click 440 257
check "tocar Todas deja la búsqueda" "$(last launcher-category)" '"category":"todas","apps":9'

secondary 456 424; shot menu
click 500 515; shot mover
click 500 515; shot movida
check "Mover a… Creación" "$(last app-moved)" '"app":"notas","category":"creative"'
check "queda guardado" "$(ask 'sh cat /root/.config/cairn/app-categories.conf')" creative
secondary 720 568; click 760 659; click 760 493
check "un juego se puede sacar de Juegos" "$(last app-moved)" '"category":"internet"'
check "y sale también de la biblioteca" "$(ask 'sh cat /root/.config/cairn/games.conf')" 'no org.supertuxproject.SuperTux'
calm; shot sin-supertux

click 500 568; sleep 3; calm
check "tocar un juego de la franja lo abre" "$(ask 'sh cat /root/pedido')" 287390
click 126 161; sleep 1; calm
open; key tab; key ret; sleep 3; calm
check "Tab va a Juegos e Intro abre el último" "$(ask 'sh wc -l < /root/pedido')" 2
click 162 193; sleep 1; calm
open; click 845 516; sleep 5; calm; shot ver-todos
check "Ver todos abre la app Juegos" "$(ask 'sh ls -l /proc/[0-9]*/exe')" /usr/bin/cairn-games
echo "--- registros"; ask log; [ $failures = 0 ] || ask why
echo "fallos: $failures"
