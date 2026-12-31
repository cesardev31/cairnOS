#!/usr/bin/bash
# Biblioteca de juegos en una máquina de prueba: el escritorio entero, una cuenta con
# un juego de Steam y otro de Flathub de mentira, y la app Juegos.
# Uso: run.sh [CARPETA_DE_BINARIOS] — deja capturas en $WORK.
set -eu
here=$(dirname "$(realpath "$0")"); root=$here/../..; bin=${1:-/usr/bin}
export WORK=${WORK:-/dev/shm/games-test} STEPS=${STEPS:-$here/steps.sh} EXTRA=${WORK:-/dev/shm/games-test}-home
rm -rf "$EXTRA"; steam=$EXTRA/root/.local/share/Steam; apps=$EXTRA/root/.local/share/applications; art=$steam/appcache/librarycache/287390
mkdir -p $EXTRA/usr/bin $EXTRA/usr/share/applications $apps $EXTRA/test $steam/steamapps/common/Metro $art
install -m755 "$bin/cairn-games" $EXTRA/usr/bin/; install -m644 $root/config/desktop/org.cairnos.Games.desktop $EXTRA/usr/share/applications/
printf '"libraryfolders"\n{\n"0" { "path" "/root/.local/share/Steam" }\n}\n' > $steam/steamapps/libraryfolders.vdf
manifest() { printf '"AppState"\n{\n"appid" "%s"\n"name" "%s"\n"StateFlags" "4"\n"installdir" "%s"\n"LastPlayed" "0"\n"SizeOnDisk" "9904073554"\n}\n' "$1" "$2" "$3"; }
manifest 287390 "Metro: Last Light Redux" Metro > $steam/steamapps/appmanifest_287390.acf
manifest 1070560 "Steam Linux Runtime 1.0 (scout)" Runtime > $steam/steamapps/appmanifest_1070560.acf
manifest 400 "Portal" Metro > $EXTRA/test/appmanifest_400.acf
# Capturas propias en el sitio de las portadas.
cp $root/docs/flatpak/tienda.png $art/library_hero.jpg; cp $root/docs/boot/menu.png $art/library_600x900.jpg
# El Steam de mentira apunta lo que le piden y abre una ventana con el nombre del juego.
cat > $EXTRA/test/steam <<'S'
#!/usr/bin/bash
echo "$*" >> /root/pedido
exec /usr/lib/cairn/foot --app-id=steam_app_287390 --title=Metro cat
S
chmod +x $EXTRA/test/steam
printf '[Desktop Entry]\nType=Application\nName=Steam\nExec=/test/steam @@u %%U @@\nCategories=Network;Game;\n' > $apps/steam.desktop
printf '[Desktop Entry]\nType=Application\nName=SuperTux\nExec=true\nCategories=Game;ActionGame;\n' > $apps/org.supertuxproject.SuperTux.desktop
/usr/bin/bash "$here/../desktop/fullscreen/run.sh" "$bin"
rm -rf "$EXTRA"
