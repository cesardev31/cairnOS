#!/bin/bash
# Cuántos programas aguanta conectados el bus del sistema, con el init de verdad:
# arranca en la máquina de prueba una copia del sistema instalado, y un programa
# abre conexiones de una en una y mira si el bus sigue contestando.
# Uso, en el equipo (no dentro de una app): run.sh INITRAMFS…
set -eu
cd "$(dirname "$0")/../../.."; . docs/boot/two-disks/root.sh
w=/dev/shm/system-bus; rm -rf $w; mkdir -p $w; trap 'rm -rf $w' EXIT
kernel=$(ls -t images/vmlinuz-*-cairn | head -1)
echo "exit 0" | make_root $w
# Ocupa el lugar del servicio de la hora, que aquí no hace falta.
cat > $w/probe <<'P'
#!/bin/bash
exec > /dev/ttyS0 2>&1
asks() { timeout 5 dbus-send --system --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.GetId > /dev/null 2>&1; }
for i in {1..50}; do asks && break; sleep 0.2; done
bus=$(cat /run/cairn/system-bus.pid)
while read -r a b c soft hard rest; do [ "$a $b" = "Max open" ] && echo "PRUEBA tope $soft"; done < /proc/$bus/limits
n=0
while [ $n -lt 100 ]; do
  dbus-monitor --system "type='signal',interface='no.hay'" > /dev/null 2>&1 &
  n=$((n+1)); sleep 0.05
  asks || { echo "PRUEBA fin: deja de contestar con $n"; exec sleep 1000; }
done
echo "PRUEBA fin: contesta con $n"; exec sleep 1000
P
chmod 755 $w/probe; put $w $w/probe /usr/bin cairn-timesync
printf 'sif /usr/bin/cairn-timesync mode 0100755\n' | "$e2fs/debugfs" -w $w/root.img > /dev/null 2>&1
for initramfs; do
  echo "== $initramfs"
  timeout 90 "${qemu[@]}" -drive if=none,id=s,format=raw,file=$w/root.img,snapshot=on -device ide-hd,drive=s,bus=ide.0 -vga none -device virtio-gpu-pci \
    -kernel $kernel -initrd "$initramfs" -append "console=ttyS0 cairn.rootuuid=6881f4d5-00ba-415c-8d2f-62a2471c87c0 quiet panic=-1" < /dev/null 2> /dev/null \
    | clean | tee $w/log | sed '/PRUEBA fin/q' | grep -a "PRUEBA" || { tail -20 $w/log; exit 1; }
done
