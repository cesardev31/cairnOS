#!/usr/bin/env python3
"""Pone al día el sistema completo de un disco instalado del banco de pruebas.

`testbed_update_disk.py` copia solo el escritorio. Los discos instalados antes de
que existiera un componente (sonido, portales…) siguen sin él. Esta herramienta
copia todo `/usr` de la imagen recién construida y, de `/etc`, únicamente lo que
falta: cuentas, contraseñas, preferencias y `/home` no se tocan. Después hay que
pasar `testbed_update_disk.py`, que actualiza el arranque.
"""
import argparse
import subprocess
from pathlib import Path

from testbed_recreate_root import guest, root_partition

GUEST = r'''export PATH=/usr/bin:/usr/sbin LC_ALL=C
set -eo pipefail
mount -t proc proc /proc
mount -t tmpfs tmpfs /mnt
mkdir /mnt/disk
mount /dev/vdb2 /mnt/disk
cp -a --remove-destination /usr/. /mnt/disk/usr/
cp -an /etc/. /mnt/disk/etc/
# Grupos del sistema que faltan, con la cuenta del usuario donde la imagen pone la suya.
user=$(awk -F: '$3==1000{print $1}' /mnt/disk/etc/passwd)
while IFS=: read -r name secret id members; do
  grep -q "^$name:" /mnt/disk/etc/group && continue
  test "$id" = 1000 && continue
  list=$(echo "$members" | tr , '\n' | while read -r m; do test "$m" = cairn && echo "$user" || echo "$m"; done | paste -sd,)
  echo "$name:$secret:$id:$list" >> /mnt/disk/etc/group
  echo "GROUP $name"
done < /etc/group
umount /mnt/disk
sync
'''


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument('--image', type=Path, required=True)
    a = p.parse_args()
    if subprocess.run(['fuser', str(a.image)], capture_output=True).returncode == 0:
        raise SystemExit('El disco está en uso: apaga primero la máquina virtual.')
    root_partition(a.image)
    text = guest(GUEST, [(a.image, '')])
    if 'COPY_42' not in text:
        raise SystemExit('La copia falló:\n' + text[-3000:])
    print('\n'.join(l for l in text.splitlines() if l.startswith('GROUP ')) or 'Sin grupos nuevos')
    print('Sistema al día en', a.image)


if __name__ == '__main__':
    main()
