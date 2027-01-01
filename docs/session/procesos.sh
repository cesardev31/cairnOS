#!/usr/bin/bash
# Lo que ve de los demás procesos la sesión de una persona y la de un servicio, con /proc montado
# como lo deja el arranque. Los antitrampas no abren si se les esconde alguno.
# Uso: procesos.sh [CARPETA_DE_BINARIOS].
if [ -z "${work:-}" ]; then
  here=$(dirname "$(realpath "$0")"); bin=${1:-/usr/bin}; extra=$(mktemp -d); mkdir -p $extra/test
  login=$bin/cairn-login; [ -f "$login" ] || login=$bin/../lib/cairn/cairn-login
  cp "$login" $extra/test/cairn-login; chmod 755 $extra/test/cairn-login
  STEPS=$here/procesos.sh EXTRA=$extra WORK=${WORK:-/dev/shm/procesos} bash $here/../desktop/fullscreen/run.sh "$bin"; code=$?; rm -r $extra; exit $code
fi
failures=0
result() { if [ $1 = 0 ]; then echo "bien  $2"; else echo "MAL   $2 — ${3:-}"; failures=$((failures + 1)); fi; }
ask 'sh chmod 755 / /test; chmod 1777 /tmp; chmod 666 /dev/null; echo "ana:x:1000:1000:Ana:/tmp:/bin/sh" >> /etc/passwd; echo "ser:x:961:961:Servicio:/tmp:/bin/sh" >> /etc/passwd; grep -q "^procmon:x:26:" /etc/group || echo "procmon:x:26:" >> /etc/group; mount -o remount,hidepid=2,gid=26 /proc; grep " /proc " /proc/mounts' | tr -d '\r'
sees() { ask "sh echo 'id -G; test -d /proc/1 && echo ve-el-1; set -- /proc/[0-9]*; echo ve-\$#' | /test/cairn-login -f $1 2>&1" | tr -d '\r' | grep -av "^END\|^$" | tr '\n' ' '; }
all=$(ask 'sh set -- /proc/[0-9]*; echo root-$#' | grep -ao 'root-[0-9]*'); ana=$(sees ana); ser=$(sees ser)
echo "$all procesos · ana: $ana · ser: $ser"
case $ana in *"1000 26"*ve-el-1*) result 0 "una persona ve todos los procesos";; *) result 1 "una persona ve todos los procesos" "$ana";; esac
case $ser in *" 26"*|*ve-el-1*) result 1 "un servicio solo ve los suyos" "$ser";; *ve-*) result 0 "un servicio solo ve los suyos";; *) result 1 "un servicio solo ve los suyos" "$ser";; esac
echo "fallos: $failures"
