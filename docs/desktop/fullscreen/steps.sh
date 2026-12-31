# Pasos de run.sh. La ventana es de un solo color: si donde van el dock y la barra hay
# más de unos cuantos (el puntero solo da 52), es que se ven.
failures=0
colours() { tail -c +$((16 + $2 * 1280 * 3)) $work/$1.ppm | head -c $(($3 * 1280 * 3)) | od -An -v -tx1 -w3 | sort -u | wc -l; }
check() {
  calm; shot $2; local top bottom now=ocultos; top=$(colours $2 0 40); bottom=$(colours $2 640 80)
  if [ $top -gt 60 ] && [ $bottom -gt 60 ]; then now=visibles; elif [ $top -gt 60 ] || [ $bottom -gt 60 ]; then now="a medias"; fi
  if [ "$now" = "$3" ]; then echo "bien  $1: $now (barra $top colores, dock $bottom)"; else echo "MAL   $1: $now (barra $top colores, dock $bottom); se quería: $3"; failures=$((failures + 1)); fi
}
move 640 360; check "ventana normal" normal visibles
click 640 300; key f11; check "a pantalla completa" completa ocultos
move 640 719; sleep 1; check "con el puntero en el borde de abajo" borde-abajo ocultos
move 640 0; sleep 1; check "con el puntero en el borde de arriba" borde-arriba ocultos
move 640 360; key meta_l-spc; check "al abrir la caja de apps" caja visibles
key esc; check "al cerrarla" cerrada ocultos
key f11; move 640 361; check "al salir de pantalla completa" salir visibles
echo "--- registros"; ask log; [ $failures = 0 ] || ask why
echo "fallos: $failures"
