#!/usr/bin/bash
# Cuánto espera un programa que pide poco mientras otros copian mucho.
# Uso: run.sh VMLINUZ [REGLAS_UDEV] — disco SATA virtual en RAM, limitado a 120 MB/s y 3000 op/s.
set -eu
here=$(dirname "$0"); . "$here/../two-disks/root.sh"
kernel=$(realpath "$1"); work=/dev/shm/disk-scheduler
if [ ! -f $work/root.img ]; then make_root $work 6G <<'I'
#!/usr/bin/bash
export PATH=/usr/bin:/usr/sbin LC_ALL=C
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t tmpfs run /run; mount -o remount,rw /
exec > /dev/ttyS0 2>&1 < /dev/ttyS0
udevd --daemon; udevadm trigger --action=add; udevadm settle
echo "RESULT scheduler $(cat /sys/block/sda/queue/scheduler)"
dd if=/dev/urandom of=/probe bs=1M count=200 conv=fsync status=none; echo 3 > /proc/sys/vm/drop_caches
# Milisegundos: cuenta mediana p95 máximo
stats() { sort -n | awk '{v[NR]=$1} END {printf "%d %.1f %.1f %.1f\n", NR, v[int((NR+1)/2)]/1000, v[int(NR*.95)]/1000, v[NR]/1000}'; }
probe() { # segundos orden…
  end=$((SECONDS + $1)); shift
  while [ $SECONDS -lt $end ]; do a=${EPOCHREALTIME/./}; "$@"; echo $((${EPOCHREALTIME/./} - a)); sleep .05; done | stats; }
read4k() { dd if=/probe of=/dev/null bs=4k count=1 skip=$((RANDOM * 32768 % 51200 + RANDOM % 1000)) iflag=direct status=none; }
save() { dd if=/dev/zero of=/note bs=4k count=1 conv=fsync status=none; }
echo "RESULT read_idle $(probe 5 read4k)"
echo "RESULT save_idle $(probe 5 save)"
for i in 1 2 3; do (while :; do dd if=/dev/zero of=/big$i bs=1M count=1000 conv=notrunc status=none; done) & done
sleep 8; w=$(awk '$3=="sda"{print $10}' /proc/diskstats); t=$SECONDS
echo "RESULT read_busy $(probe 30 read4k)"
echo "RESULT save_busy $(probe 30 save)"
echo "RESULT write_mb_s $((($(awk '$3=="sda"{print $10}' /proc/diskstats) - w) / 2048 / (SECONDS - t)))"
sleep 1; exit 0
I
fi
put $work "${2:-$here/../../../config/desktop/60-cairn-disks.rules}" /usr/lib/udev/rules.d 60-cairn-disks.rules
cp --sparse=always $work/root.img $work/disk.img
timeout 150 "${qemu[@]}" -drive if=none,id=s,format=raw,cache=none,aio=threads,file=$work/disk.img,throttling.bps-total=120000000,throttling.iops-total=3000 -device ide-hd,drive=s,bus=ide.0 \
  -kernel "$kernel" -append "console=ttyS0 root=/dev/sda rw init=/test/init quiet panic=-1" < /dev/null 2>&1 | clean > $work/run.log || true
rm $work/disk.img; grep -a "^RESULT" $work/run.log || tail -30 $work/run.log
