#!/usr/bin/bash
# Pantalla completa en una máquina de prueba: con una ventana a pantalla completa la
# barra y el dock se van, los bordes son suyos y vuelven con la caja de apps o al salir.
# Uso: run.sh [CARPETA_DE_BINARIOS] — deja capturas en $work.
# Con SECOND=ANCHOxALTO la tarjeta tiene otra salida, que `plug` enchufa y `unplug` quita.
# Con GL=1, además, GPU virtual: entonces las imágenes son las que captura el compositor.
# Otras pruebas lo reutilizan con STEPS (sus pasos) y EXTRA (carpeta que se copia en /).
set -eu
here=$(dirname "$(realpath "$0")"); . "$here/../../boot/two-disks/root.sh"
bin=${1:-/usr/bin}; work=${WORK:-/dev/shm/fullscreen-test}; port=45455
make_root $work 1800M <<'I'
#!/usr/bin/bash
export PATH=/usr/bin:/usr/sbin HOME=/root LANG=es_CO.UTF-8 XDG_RUNTIME_DIR=/run/user/0 LIBSEAT_BACKEND=builtin
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t tmpfs run /run; mount -t devtmpfs dev /dev 2> /dev/null; mount -o remount,rw /
mkdir -p /run/user/0 /dev/pts /dev/shm /root/.config/cairn; chmod 700 /run/user/0
mount -t tmpfs tmp /tmp; mount -t tmpfs shm /dev/shm; mount -t devpts pts /dev/pts
exec > /dev/ttyS0 2>&1 < /dev/ttyS0
[ ! -f /test/extra.tar ] || tar -xpf /test/extra.tar -C /
udevd --daemon; udevadm trigger --action=add; udevadm settle
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/0/bus
dbus-daemon --session --nofork --address=$DBUS_SESSION_BUS_ADDRESS 2> /dev/null &
/test/cairn-compositor --backend drm --socket cairn-t > /comp.log 2>&1 &
n=0; until [ -S /run/user/0/cairn-t ]; do sleep .2; n=$((n + 1)); [ $n -lt 100 ] || { tail -20 /comp.log; echo "RESULT sin compositor"; exit 1; }; done
export WAYLAND_DISPLAY=cairn-t
/test/cairn-shell > /shell.log 2>&1 & s=$!
sleep 4
/usr/lib/cairn/foot -o main.font=monospace:size=10 cat > /foot.log 2>&1 & f=$!
sleep 4; echo READY
while read -r order rest; do case $order in
  sh) eval "$rest" 2>&1; echo "END sh" ;;
  log) grep -hiE "protocol error|wl_display.*error|panicked" /shell.log /foot.log /comp.log; kill -0 $s && echo shell-vivo; kill -0 $f && echo ventana-viva; echo "END log" ;;
  why) for l in /comp.log /shell.log /foot.log; do tail -n 5 $l; done; echo "END why" ;;
  off) sync; umount -r / 2> /dev/null; poweroff -f 2> /dev/null; exit ;;
esac; done
I
put $work "$bin/cairn-compositor" /test cairn-compositor; put $work "$bin/cairn-shell" /test cairn-shell
for f in cairn-compositor cairn-shell; do "$e2fs/debugfs" -w -R "sif /test/$f mode 0100755" $work/root.img > /dev/null 2>&1; done
[ -z "${EXTRA:-}" ] || { tar --owner=0 --group=0 -cf $work/extra.tar -C "$EXTRA" .; put $work $work/extra.tar /test extra.tar; }
mkfifo $work/in 2> /dev/null || true
screen=(-device virtio-vga,id=video0,xres=1280,yres=720); W=1280 H=720
if [ -n "${SECOND:-}" ]; then
  # QEMU solo conecta la segunda salida si su interfaz la pide: la D-Bus lo hace sin ventanas.
  bus=unix:path=$work/bus; dbus-daemon --session --nofork --nopidfile --address=$bus > /dev/null 2>&1 & busd=$!
  for _ in $(seq 50); do [ -S $work/bus ] && break; sleep .1; done
  screen=(-device virtio-vga,id=video0,xres=1280,yres=720,max_outputs=2 -display dbus,addr=$bus)
  # Con GPU virtual (vidrio de verdad); QEMU no captura entonces la pantalla.
  [ -z "${GL:-}" ] || screen=(-device virtio-vga-gl,id=video0,xres=1280,yres=720,max_outputs=2 -display dbus,gl=on,addr=$bus)
fi
second() { dbus-send --bus=$bus --print-reply --dest=org.qemu /org/qemu/Display1/Console_1 org.qemu.Display1.Console.SetUIInfo uint16:600 uint16:340 int32:0 int32:0 uint32:$1 uint32:$2 > /dev/null; sleep 4; }
# Una tableta recorre el escritorio entero: con la segunda a la derecha, `move` llega a ella.
plug() { second ${SECOND%x*} ${SECOND#*x}; W=$((1280 + ${SECOND%x*})) H=$((720 > ${SECOND#*x} ? 720 : ${SECOND#*x})); }
unplug() { rm -f $work/calm2.ppm; second 0 0; W=1280 H=720; }
"${qemu[@]}" -vga none "${screen[@]}" -device qemu-xhci -device usb-kbd -device usb-tablet -device usb-mouse \
  -qmp tcp:127.0.0.1:$port,server=on,wait=off -drive if=none,id=s,format=raw,file=$work/root.img -device ide-hd,drive=s,bus=ide.0 \
  -kernel "${KERNEL:-/usr/lib/cairn/boot/vmlinuz}" -append "console=ttyS0 root=/dev/sda rw init=/test/init quiet panic=-1" \
  < <(exec cat $work/in) > $work/serial 2>&1 &
exec 4> $work/in
for _ in $(seq 150); do grep -aqE "^READY|^RESULT" $work/serial && break; sleep .4; done
exec 3<> /dev/tcp/127.0.0.1/$port; read -r -u 3 _
qmp() { printf '%s\n' "$1" >&3; while read -r -t 5 -u 3 reply; do case $reply in *'"return"'*) return;; *'"error"'*) echo "$reply" >&2; return;; esac; done; }
qmp '{"execute":"qmp_capabilities"}'
event() { qmp "{\"execute\":\"input-send-event\",\"arguments\":{\"events\":[$1]}}"; }
move() { event "{\"type\":\"abs\",\"data\":{\"axis\":\"x\",\"value\":$(($1 * 32767 / W))}},{\"type\":\"abs\",\"data\":{\"axis\":\"y\",\"value\":$(($2 * 32767 / H))}}"; sleep ${PACE:-.35}; }
btn() { event "{\"type\":\"btn\",\"data\":{\"down\":$1,\"button\":\"${2:-left}\"}}"; sleep .1; }
click() { move $1 $2; calm; btn true; btn false; calm; }
double() { move $1 $2; calm; btn true; btn false; btn true; btn false; calm; }
drag() { move $1 $2; calm; btn true; for i in 1 2 3 4 5 6 7 8; do move $(($1 + ($3 - $1) * i / 8)) $(($2 + ($4 - $2) * i / 8)); done; calm; [ -z "${5:-}" ] || shot $5; btn false; calm; }
key() { local list= k; for k in ${1//-/ }; do list="$list{\"type\":\"qcode\",\"data\":\"$k\"},"; done; qmp "{\"execute\":\"send-key\",\"arguments\":{\"keys\":[${list%,}]}}"; sleep 1; }
# La máquina dibuja por software y va atrasada: se espera a que la pantalla deje de cambiar.
calm() { local last= now same=0; sleep .3; for _ in $(seq 24); do shot calm; [ $W = 1280 ] || shot calm2 1; now=$(cat $work/calm*.ppm | md5sum); if [ "$now" = "$last" ]; then same=$((same + 1)); [ $same -lt 3 ] || return 0; else same=0; fi; last=$now; done; }
shot() { qmp "{\"execute\":\"screendump\",\"arguments\":{\"filename\":\"$work/$1.ppm\",\"device\":\"video0\",\"head\":${2:-0}}}"; sleep .3; }
ask() { local from; from=$(wc -c < $work/serial); echo "$1" >&4; for _ in $(seq 40); do tail -c +$((from + 1)) $work/serial | grep -aqx "END ${1%% *}.\?" && break; sleep .2; done; tail -c +$((from + 1)) $work/serial | clean | grep -avxF -e "$1" | grep -av "^END "; }
. "${STEPS:-$here/steps.sh}"
echo off >&4; sleep 2; kill $(jobs -p) 2> /dev/null || true
