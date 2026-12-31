# Copia del sistema instalado en una imagen ext4 para una prueba, con `init` propio.
# Uso: . root.sh; make_root CARPETA < init
programs=$HOME/.local/state/cairn/programs/current
e2fs=$(ls -d /nix/store/*-e2fsprogs-*-bin | head -1)/bin; sfdisk=$(ls /nix/store/*-util-linux-2*-bin/bin/sfdisk | head -1)
qemu=("$programs/bin/qemu-system-x86_64" -machine q35,kernel-irqchip=split -accel kvm -cpu host -smp 2 -m 2G -display none -serial stdio -monitor none -no-reboot)
clean() { sed 's/\x1b\[[0-9;?]*[A-Za-z]//g' | tr '\r' '\n'; }
make_root() {
  mkdir -p $1/x/{proc,sys,dev,run,tmp,mnt,boot/efi,root,home/cesar,var/log,var/lib,test}
  cat > $1/x/test/init; chmod +x $1/x/test/init
  printf 'root:!:20000::::::\ncesar:!:20000::::::\n' > $1/shadow
  tar -cf $1/t.tar --ignore-failed-read --one-file-system -C / usr etc bin lib lib64 sbin 2> /dev/null || true
  tar -rf $1/t.tar --owner=0 --group=0 -C $1/x proc sys dev run tmp mnt boot root var test home
  tar -rf $1/t.tar --owner=0 --group=0 --mode=600 --transform 's,^,etc/,' -C $1 shadow
  truncate -s ${2:-1400M} $1/root.img; "$e2fs/mkfs.ext4" -q -F -U 6881f4d5-00ba-415c-8d2f-62a2471c87c0 -d $1/t.tar $1/root.img; rm $1/t.tar
}
put() { printf 'cd %s\nrm %s\nwrite %s %s\n' "$3" "$4" "$2" "$4" | "$e2fs/debugfs" -w $1/root.img > /dev/null 2>&1; }
