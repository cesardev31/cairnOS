#!/usr/bin/env python3
"""Rehace la raíz de un disco instalado del banco de pruebas con más inodos.

ext4 fija el número de inodos al crear el sistema de archivos. Los discos
instalados con la proporción antigua se quedan sin sitio para archivos con
gigas libres. Esta herramienta escribe un disco nuevo con las mismas
particiones y los mismos identificadores (la ESP y el cargador no cambian) y
copia dentro la raíz con dueños, permisos, enlaces y fechas.

El disco original solo se lee. Antes de dar por buena la copia se comparan los
metadatos y el contenido de todos los archivos en el propio kernel de CairnOS.
"""
import argparse
import json
import os
import selectors
import subprocess
import tempfile
import time
from pathlib import Path

from root_image import BYTES_PER_INODE
from testbed import qemu_binary, qemu_host

ROOT = Path(__file__).resolve().parent.parent
KERNEL = ROOT / 'images/vmlinuz-7.3.10-cairn'
SYSTEM = ROOT / 'images/cairn-graphics.ext4'

# En orden por ruta, sin la fecha de los directorios ni lost+found. El contenido
# se resume por separado para que una diferencia diga de qué tipo es.
GUEST = r'''export PATH=/usr/bin:/usr/sbin LC_ALL=C
set -eo pipefail
mount -t proc proc /proc
mount -t tmpfs tmpfs /mnt
mkdir /mnt/old /mnt/new
mount -o ro /dev/vdb2 /mnt/old
mount /dev/vdc2 /mnt/new
cp -a /mnt/old/. /mnt/new/
sync
list() {
  cd "$1"
  find . -path ./lost+found -prune -o -type d -printf '%p %y %m %U %G\n' -o \
    -printf '%p %y %m %U %G %n %s %Ts %l\n' | sort > "/mnt/$2.meta"
  find . -path ./lost+found -prune -o -type f -print0 | sort -z | xargs -0 sha256sum > "/mnt/$2.data"
  cd /
}
list /mnt/old a
list /mnt/new b
for kind in meta data; do
  test "$(sha256sum < /mnt/a.$kind)" = "$(sha256sum < /mnt/b.$kind)" || { echo "distinto: $kind"; exit 1; }
done
echo "FILES $(grep -c . /mnt/b.meta)"
echo "INODES $(stat -f -c '%c %d' /mnt/new)"
umount /mnt/new
sync
'''


def root_partition(image):
    table = json.loads(subprocess.run(['sfdisk', '--json', str(image)], check=True,
                                      capture_output=True, text=True).stdout)['partitiontable']
    if table['label'] != 'gpt' or len(table['partitions']) < 2:
        raise SystemExit('No parece un disco instalado de CairnOS.')
    part = table['partitions'][1]
    return part['start'] * 512, part['size'] * 512


def identity(image, offset):
    """UUID y semilla de la raíz, leídos de su superbloque."""
    with image.open('rb') as disk:
        disk.seek(offset + 1024)
        block = disk.read(1024)
    if block[0x38:0x3a] != b'\x53\xef':
        raise SystemExit('La segunda partición no es ext4.')
    raw = block[0x68:0x78].hex()
    return '-'.join((raw[:8], raw[8:12], raw[12:16], raw[16:20], raw[20:]))


def guest(program, disks, timeout=1800):
    """Ejecuta `program` como root con el kernel de CairnOS y devuelve su salida.

    Arranca una copia desechable de la raíz del sistema; `disks` son los discos
    siguientes (/dev/vdb, /dev/vdc…) con sus opciones. Si acabó bien, la salida
    contiene `COPY_42`.
    """
    accel, cpu, _, _ = qemu_host()
    with tempfile.TemporaryDirectory(dir=ROOT / 'build') as work:
        tree = Path(work) / 'tree'
        tree.mkdir()
        (tree / 'program.sh').write_text(program)
        script = Path(work) / 'script.ext4'
        subprocess.run(['mke2fs', '-q', '-t', 'ext4', '-d', str(tree), str(script), '8M'], check=True)
        drive = lambda file, extra='': ['-drive', f'file={file},format=raw,if=virtio{extra}']
        drives = [arg for file, extra in disks for arg in drive(Path(file).resolve(), extra)]
        last = '/dev/vd' + 'bcdefgh'[len(disks)]
        vm = subprocess.Popen(
            [qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accel}', '-cpu', cpu, '-m', '2048',
             '-smp', '2', '-display', 'none', '-serial', 'stdio', '-monitor', 'none', '-no-reboot', '-nic', 'none',
             *drive(SYSTEM, ',snapshot=on'), *drives, *drive(script, ',readonly=on'),
             '-kernel', str(KERNEL), '-append',
             'console=ttyS0,115200 root=/dev/vda rootfstype=ext4 rw init=/usr/bin/bash panic=-1 loglevel=4'],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        sel = selectors.DefaultSelector()
        sel.register(vm.stdout, selectors.EVENT_READ)
        out = bytearray()

        def pump(seconds):
            end = time.monotonic() + seconds
            while time.monotonic() < end and vm.poll() is None:
                for key, _ in sel.select(.2):
                    out.extend(os.read(key.fileobj.fileno(), 65536))

        try:
            pump(4)
            vm.stdin.write((f'export PATH=/usr/bin; mkdir -p /run/s; mount -o ro {last} /run/s; '
                            'bash /run/s/program.sh && echo COPY_$((6*7)) || echo COPY_$((6*8))\n').encode())
            vm.stdin.flush()
            end = time.monotonic() + timeout
            while b'COPY_42' not in out and b'COPY_48' not in out:
                if time.monotonic() > end or vm.poll() is not None:
                    break
                pump(.5)
        finally:
            vm.kill()
            vm.wait()
    return out.decode(errors='replace')


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument('--image', type=Path, required=True, help='Disco instalado; solo se lee')
    p.add_argument('--output', type=Path, required=True, help='Disco nuevo; no debe existir')
    p.add_argument('--result', type=Path, help='Guarda el resultado en JSON')
    a = p.parse_args()
    if a.output.exists():
        raise SystemExit(f'Ya existe {a.output}')
    if subprocess.run(['fuser', str(a.image)], capture_output=True).returncode == 0:
        raise SystemExit('El disco está en uso: apaga primero la máquina virtual.')
    start, size = root_partition(a.image)
    uuid = identity(a.image, start)
    temporary = a.output.with_suffix('.rehaciendo')
    subprocess.run(['cp', '--sparse=always', '--reflink=auto', str(a.image), str(temporary)], check=True)
    subprocess.run(['fallocate', '--punch-hole', '--offset', str(start), '--length', str(size),
                    str(temporary)], check=True)
    subprocess.run(['mke2fs', '-q', '-F', '-t', 'ext4', '-L', 'CAIRN_ROOT', '-U', uuid, '-m', '1',
                    '-i', str(BYTES_PER_INODE), '-J', 'size=32',
                    '-E', f'offset={start},lazy_itable_init=0,lazy_journal_init=0,nodiscard',
                    str(temporary), f'{size // 1024}k'], check=True)
    text = guest(GUEST, [(a.image, ',snapshot=on'), (temporary, '')])
    if 'COPY_42' not in text:
        raise SystemExit(f'La copia falló; el original sigue intacto y queda {temporary}:\n' + text[-3000:])
    check = subprocess.run(['e2fsck', '-fn', f'{temporary.resolve()}?offset={start}'],
                           capture_output=True, text=True)
    if check.returncode:
        raise SystemExit('e2fsck encontró errores:\n' + check.stdout[-3000:])
    values = {line.split()[0]: line.split()[1:] for line in text.splitlines()
              if line.startswith(('FILES ', 'INODES '))}
    temporary.rename(a.output)
    result = {'passed': True, 'files_compared': int(values['FILES'][0]), 'same_metadata': True,
              'same_contents': True, 'inodes': int(values['INODES'][0]),
              'inodes_free': int(values['INODES'][1]), 'e2fsck': 'clean'}
    if a.result:
        a.result.write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result, indent=2))


if __name__ == '__main__':
    main()
