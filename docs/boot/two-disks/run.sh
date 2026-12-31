#!/usr/bin/bash
# Dos CairnOS en un mismo equipo (SATA y NVMe): cada disco debe arrancar el suyo.
# Uso: run.sh BOOTX64.EFI — copia el sistema instalado a discos virtuales en RAM
# (/dev/shm/two-disks, que se puede borrar al terminar).
set -eu
. "$(dirname "$0")/root.sh"
loader=$(realpath "$1"); work=/dev/shm/two-disks
sata=6881f4d5-00ba-415c-8d2f-62a2471c87c0; nvme=1f188dc7-8f13-418d-87e5-5fcfb696cadd
if [ ! -f $work/root.img ]; then
  make_root $work <<'I'
#!/usr/bin/bash
export PATH=/usr/bin:/usr/sbin
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t tmpfs run /run; mount -o remount,rw /
exec > /dev/ttyS0 2>&1 < /dev/ttyS0
esp() { mkfs.fat -F 32 -i $2 $1 > /dev/null; mount -t vfat $1 /mnt; cairn-boot sync --root / --esp /mnt --root-uuid $4 --esp-uuid $3 --console ttyS0; cp /test/BOOTX64.EFI /mnt/EFI/BOOT/; umount /mnt; }
esp /dev/sda1 AA53D63B AA53-D63B 6881f4d5-00ba-415c-8d2f-62a2471c87c0
esp /dev/nvme0n1p1 15EE9E1A 15EE-9E1A 1f188dc7-8f13-418d-87e5-5fcfb696cadd
sync; sha256sum /test/BOOTX64.EFI; exit 0
I
fi
cp "$loader" $work/BOOTX64.EFI
put $work $work/BOOTX64.EFI /test BOOTX64.EFI
for disk in sata nvme; do
  rm -f $work/$disk.img; truncate -s 2G $work/$disk.img; printf 'label: gpt\nsize=512MiB,type=U\ntype=L\n' | "$sfdisk" -q $work/$disk.img
  "$e2fs/tune2fs" -U ${!disk} $work/root.img > /dev/null 2>&1; dd if=$work/root.img of=$work/$disk.img bs=1M seek=513 conv=notrunc,sparse status=none
done
drives() { drives=(-drive if=none,id=n,format=raw,file=$work/nvme.img -device nvme,drive=n,serial=n1$2 -drive if=none,id=s,format=raw,file=$work/sata.img -device ide-hd,drive=s,bus=ide.0$1); }
drives "" ""
timeout 100 "${qemu[@]}" "${drives[@]}" -kernel /usr/lib/cairn/boot/vmlinuz -append "console=ttyS0 root=/dev/sda2 rw init=/test/init quiet panic=-1" < /dev/null | clean > $work/setup.log
grep -q "^$(sha256sum < "$loader" | cut -d' ' -f1)" $work/setup.log || { tail -20 $work/setup.log; exit 1; }
# El superbloque de ext4 guarda la hora del último montaje: dice qué raíz se usó.
mounted() { od -An -tu4 -j$((513 * 1048576 + 1024 + 44)) -N4 $work/$1.img | tr -d ' '; }
for first in sata nvme; do
  before="$(mounted sata) $(mounted nvme)"; [ $first = sata ] && drives ,bootindex=1 ,bootindex=2 || drives ,bootindex=2 ,bootindex=1
  sleep 1; timeout 45 "${qemu[@]}" "${drives[@]}" -drive if=pflash,format=raw,readonly=on,file="$programs/share/qemu/edk2-x86_64-code.fd" < /dev/null | clean > $work/boot-$first.log || true
  set -- $before; used=; [ "$(mounted sata)" != $1 ] && used=sata; [ "$(mounted nvme)" != $2 ] && used="$used nvme"
  echo "{\"firmware_starts\": \"$first\", \"system_started\": \"${used# }\", \"greeter\": $(grep -aq GREETER_READY $work/boot-$first.log && echo true || echo false)}"
done
