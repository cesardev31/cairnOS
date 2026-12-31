#!/usr/bin/bash
# Un disco de /etc/fstab con `nofail` se monta al arrancar, otro que falta no estorba,
# y al apagar el disco queda limpio. Uso: run.sh [CAIRN_SERVICES] [VMLINUZ]
set -eu
here=$(dirname "$0"); . "$here/../../boot/two-disks/root.sh"; work=/dev/shm/extra-disks
services=${1:-/usr/bin/cairn-services}; kernel=${2:-/usr/lib/cairn/boot/vmlinuz}
echo 'exit 0' | make_root $work
root=6881f4d5-00ba-415c-8d2f-62a2471c87c0; games=aaaaaaaa-0000-4000-8000-000000000001
printf 'UUID=%s / ext4 defaults,nosuid,nodev 0 1\nUUID=%s /mnt/juegos ext4 defaults,noatime,nofail 0 2\nUUID=%s /mnt/ausente ext4 nofail 0 2\n' \
  $root $games bbbbbbbb-0000-4000-8000-000000000002 > $work/fstab
put $work $work/fstab /etc fstab; put $work "$services" /test cairn-services
printf '#!/usr/bin/bash\nexec /test/cairn-services > /dev/ttyS0 2>&1\n' > $work/start; put $work $work/start /usr/bin cairn-services
# El init apaga cuando `cairn-power` termina con 10, como al elegirlo en el escritorio.
printf '#!/usr/bin/bash\nsleep 30; exit 10\n' > $work/power; put $work $work/power /usr/bin cairn-power
for file in /test/cairn-services /usr/bin/cairn-services /usr/bin/cairn-power; do "$e2fs/debugfs" -w -R "sif $file mode 0100755" $work/root.img > /dev/null 2>&1; done
truncate -s 1G $work/games.img; "$e2fs/mkfs.ext4" -q -F -U $games -L Juegos -E root_owner=1000:1000 $work/games.img
timeout 90 "${qemu[@]}" \
  -drive if=none,id=s,format=raw,file=$work/root.img -device ide-hd,drive=s,bus=ide.0 \
  -drive if=none,id=g,format=raw,file=$work/games.img -device ide-hd,drive=g,bus=ide.1 \
  -kernel "$kernel" -initrd /usr/lib/cairn/boot/initramfs.cpio.gz \
  -append "console=ttyS0 cairn.rootuuid=$root quiet panic=-1" < /dev/null 2> /dev/null | clean > $work/serial || true
cat $work/serial | grep -aE "CAIRN_(DISK|SERVICES|BASE|POWEROFF|ROOT_READONLY|ROOT_REMOUNT)" || true
"$e2fs/dumpe2fs" -h $work/games.img 2> /dev/null | grep -E "Last mounted|state|features" 
rm -rf $work
