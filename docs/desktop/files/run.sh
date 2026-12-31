#!/usr/bin/bash
# Archivos en una máquina de prueba: ratón y teclado reales (USB virtual) contra el
# compositor del sistema. Arrastrar, cortar y pegar entre dos ventanas, renombrar,
# papelera y deshacer. Uso: run.sh [CARPETA_DE_BINARIOS] — deja capturas en $work.
set -eu
here=$(dirname "$(realpath "$0")"); . "$here/../../boot/two-disks/root.sh"
bin=${1:-/usr/bin}; work=${WORK:-/dev/shm/files-test}; port=45454
make_root $work 1800M <<'I'
#!/usr/bin/bash
export PATH=/usr/bin:/usr/sbin HOME=/root LANG=es_CO.UTF-8 XDG_RUNTIME_DIR=/run/user/0 LIBSEAT_BACKEND=builtin
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t tmpfs run /run; mount -t devtmpfs dev /dev 2> /dev/null; mount -o remount,rw /
mkdir -p /run/user/0 /dev/pts /dev/shm /root/A/dentro /root/B /root/.config/cairn; chmod 700 /run/user/0
mount -t tmpfs tmp /tmp; mount -t tmpfs shm /dev/shm
exec > /dev/ttyS0 2>&1 < /dev/ttyS0
udevd --daemon; udevadm trigger --action=add; udevadm settle
for f in uno dos tres; do echo $f > /root/A/$f.txt; done
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/0/bus
dbus-daemon --session --nofork --address=$DBUS_SESSION_BUS_ADDRESS 2> /dev/null &
/test/cairn-compositor --backend drm --socket cairn-t > /comp.log 2>&1 &
n=0; until [ -S /run/user/0/cairn-t ]; do sleep .2; n=$((n + 1)); [ $n -lt 100 ] || { tail -20 /comp.log; echo "RESULT sin compositor"; exit 1; }; done
export WAYLAND_DISPLAY=cairn-t
WAYLAND_DEBUG=1 /test/cairn-files /root/A 2> /a.log & a=$!
sleep 3
WAYLAND_DEBUG=1 /test/cairn-files /root/B 2> /b.log & b=$!
sleep 3; echo READY
# Desde fuera se pide el estado por la consola.
while read -r order; do case $order in
  tree) (cd /root; { find A B -not -name .cairn-copia-\*; ls -d *.txt 2> /dev/null; } | LC_ALL=C sort | tr '\n' ' '); ls /root/.local/share/Trash/files 2> /dev/null | sed 's/^/T:/' | tr '\n' ' '; echo; echo "END tree" ;;
  log) grep -hiE "protocol error|wl_display.*error|panicked" /a.log /b.log /comp.log; kill -0 $a && echo a-viva; kill -0 $b && echo b-viva; echo "END log" ;;
  dnd) grep -hE "data_offer|data_device|data_source" /a.log /b.log | grep -vE "motion|leave\(\)" | tail -40; echo "END dnd" ;;
  off) sync; umount -r / 2> /dev/null; poweroff -f 2> /dev/null; exit ;;
esac; done
I
put $work "$bin/cairn-compositor" /test cairn-compositor; put $work "$bin/cairn-files" /test cairn-files
for f in cairn-compositor cairn-files; do "$e2fs/debugfs" -w -R "sif /test/$f mode 0100755" $work/root.img > /dev/null 2>&1; done
mkfifo $work/in 2> /dev/null || true
"${qemu[@]}" -vga none -device virtio-vga,xres=1280,yres=720 -device qemu-xhci -device usb-kbd -device usb-tablet \
  -qmp tcp:127.0.0.1:$port,server=on,wait=off -drive if=none,id=s,format=raw,file=$work/root.img -device ide-hd,drive=s,bus=ide.0 \
  -kernel "${KERNEL:-/usr/lib/cairn/boot/vmlinuz}" -append "console=ttyS0 root=/dev/sda rw init=/test/init quiet panic=-1" \
  < <(exec cat $work/in) > $work/serial 2>&1 &
exec 4> $work/in
for _ in $(seq 150); do grep -aqE "^READY|^RESULT" $work/serial && break; sleep .4; done
exec 3<> /dev/tcp/127.0.0.1/$port; read -r -u 3 _
qmp() { printf '%s\n' "$1" >&3; while read -r -t 5 -u 3 reply; do case $reply in *'"return"'*) return;; *'"error"'*) echo "$reply" >&2; return;; esac; done; }
qmp '{"execute":"qmp_capabilities"}'
event() { qmp "{\"execute\":\"input-send-event\",\"arguments\":{\"events\":[$1]}}"; }
move() { event "{\"type\":\"abs\",\"data\":{\"axis\":\"x\",\"value\":$(($1 * 32767 / 1280))}},{\"type\":\"abs\",\"data\":{\"axis\":\"y\",\"value\":$(($2 * 32767 / 720))}}"; sleep ${PACE:-.35}; }
btn() { event "{\"type\":\"btn\",\"data\":{\"down\":$1,\"button\":\"${2:-left}\"}}"; sleep .1; }
click() { move $1 $2; calm; btn true; btn false; calm; }
double() { move $1 $2; calm; btn true; btn false; btn true; btn false; calm; }
drag() { move $1 $2; calm; btn true; for i in 1 2 3 4 5 6 7 8; do move $(($1 + ($3 - $1) * i / 8)) $(($2 + ($4 - $2) * i / 8)); done; calm; [ -z "${5:-}" ] || shot $5; btn false; calm; }
key() { local list= k; for k in ${1//-/ }; do list="$list{\"type\":\"qcode\",\"data\":\"$k\"},"; done; qmp "{\"execute\":\"send-key\",\"arguments\":{\"keys\":[${list%,}]}}"; sleep 1; }
# La máquina dibuja por software y va atrasada: se espera a que la pantalla deje de cambiar.
calm() { local last= now same=0; sleep .3; for _ in $(seq 24); do shot calm; now=$(md5sum < $work/calm.ppm); if [ "$now" = "$last" ]; then same=$((same + 1)); [ $same -lt 3 ] || return 0; else same=0; fi; last=$now; done; }
shot() { qmp "{\"execute\":\"screendump\",\"arguments\":{\"filename\":\"$work/$1.ppm\"}}"; sleep .3; }
ask() { local from; from=$(wc -c < $work/serial); echo "$1" >&4; for _ in $(seq 40); do tail -c +$((from + 1)) $work/serial | grep -aq "END $1" && break; sleep .2; done; tail -c +$((from + 1)) $work/serial | clean | grep -avE "^$1\$|^END"; }
. "${STEPS:-$here/steps.sh}"
echo off >&4; sleep 2; kill %1 2> /dev/null || true
