# Pasos de run.sh. Ventana A detrás y B delante, en cascada; cada paso dice lo que
# tiene que haber en el disco. T: es lo que hay en la papelera.
failures=0
check() { local now; now=$(ask tree); now=$(echo $now); if [ "$now" = "$2" ]; then echo "bien  $1"; else echo "MAL   $1"; echo "      hay:    $now"; echo "      quería: $2"; failures=$((failures + 1)); fi; }
raise_a() { click 600 80; }; raise_b() { click 1130 113; }
check "al empezar" "A A/dentro A/dos.txt A/tres.txt A/uno.txt B"
raise_a
drag 763 205 358 205 arrastrando
check "arrastrar un archivo a una carpeta lo mueve" "A A/dentro A/dentro/uno.txt A/dos.txt A/tres.txt B"
click 493 205; key ctrl-x; raise_b; key ctrl-v; calm
check "cortar en una ventana y pegar en otra lo mueve" "A A/dentro A/dentro/uno.txt A/tres.txt B B/dos.txt"
drag 394 237 98 147 entre-ventanas
check "arrastrar de una ventana al panel lateral de otra" "A A/dentro A/dentro/uno.txt A/tres.txt B dos.txt"
raise_a; click 493 205; key delete; calm
check "suprimir lo manda a la papelera" "A A/dentro A/dentro/uno.txt B dos.txt T:tres.txt"
key ctrl-z; calm
check "deshacer lo devuelve" "A A/dentro A/dentro/uno.txt A/tres.txt B dos.txt"
key f2; for k in c u a t r o ret; do key $k; done
check "F2 cambia el nombre sin tocar la extensión" "A A/cuatro.txt A/dentro A/dentro/uno.txt B dos.txt"
key ctrl-c; raise_b; key ctrl-v; calm
check "copiar en una ventana y pegar en otra" "A A/cuatro.txt A/dentro A/dentro/uno.txt B B/cuatro.txt dos.txt"
key ctrl-shift-n; for k in v i a j e s ret; do key $k; done; shot final
check "carpeta nueva" "A A/cuatro.txt A/dentro A/dentro/uno.txt B B/cuatro.txt B/viajes dos.txt"
raise_a; click 660 500; event '{"type":"key","data":{"down":true,"key":{"type":"qcode","data":"ctrl"}}}'
drag 358 205 660 500; event '{"type":"key","data":{"down":false,"key":{"type":"qcode","data":"ctrl"}}}'
check "arrastrar con Ctrl copia" "A A/cuatro.txt A/dentro A/dentro (2) A/dentro (2)/uno.txt A/dentro/uno.txt B B/cuatro.txt B/viajes dos.txt"
echo "--- registro del compositor y de las dos ventanas"; ask log; [ -z "${DND:-}" ] || ask dnd
echo "fallos: $failures"
