#!/usr/bin/env python3
"""Actualiza el escritorio dentro de un disco instalado del banco de pruebas.

Copia en un disco virtual apagado los binarios del escritorio recién
compilados en `sysroot/`, sin reinstalar: se conservan la cuenta, las
preferencias y los archivos del usuario.

Arranca el kernel de CairnOS directamente sobre la raíz del disco con un shell
mínimo como proceso inicial. Así es el propio kernel quien monta ext4 y aplica
su journal. Los archivos nuevos llegan en un segundo disco ext4 creado con
`mke2fs -d`; al terminar, la raíz se vuelve a montar de solo lectura.

Es una herramienta de desarrollo para la máquina de prueba; el sistema se
actualiza con pacman.
"""
import argparse
import os
import selectors
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

from testbed import qemu_binary, qemu_host

ROOT = Path(__file__).resolve().parent.parent
SYSROOT = ROOT / 'sysroot'
KERNEL = ROOT / 'images/vmlinuz-7.3.8-cairn'
FILES = {f'usr/bin/{name}': SYSROOT / 'usr/bin' / name for name in
         ('cairn-compositor', 'cairn-shell', 'cairn-onboarding', 'cairn-greeter', 'cairn-settings',
          'cairn-installer')}
FILES['usr/bin/cairn-session'] = ROOT / 'config/base/usr/bin/cairn-session'
FILES['usr/share/applications/org.cairnos.Settings.desktop'] = (
    ROOT / 'config/base/usr/share/applications/org.cairnos.Settings.desktop')


def payload(directory):
    """Disco ext4 con los archivos, en las mismas rutas que en la raíz."""
    tree = directory / 'tree'
    for path, source in FILES.items():
        dest = tree / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, dest)
        dest.chmod(0o755)
    image = directory / 'payload.ext4'
    size = sum(p.stat().st_size for p in tree.rglob('*') if p.is_file()) // (1 << 20) + 64
    subprocess.run(['mke2fs', '-q', '-t', 'ext4', '-L', 'CAIRN_UPDATE', '-d', str(tree),
                    str(image), f'{size}M'], check=True)
    return image


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument('--image', type=Path, default=ROOT / 'images/cairn-manual.img')
    a = p.parse_args()
    if not a.image.is_file():
        raise SystemExit(f'No existe {a.image}')
    if subprocess.run(['fuser', str(a.image)], capture_output=True).returncode == 0:
        raise SystemExit('El disco está en uso: apaga primero la máquina virtual.')
    for source in FILES.values():
        if not source.is_file():
            raise SystemExit(f'Falta {source}: ejecuta antes make graphics-compositor')
    accel, cpu, _, _ = qemu_host()
    with tempfile.TemporaryDirectory(dir=ROOT / 'build') as work:
        update = payload(Path(work))
        args = [qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accel}', '-cpu', cpu,
                '-m', '1024', '-display', 'none', '-serial', 'stdio', '-monitor', 'none',
                '-no-reboot', '-nic', 'none',
                '-drive', f'file={a.image},format=raw,if=virtio',
                '-drive', f'file={update},format=raw,if=virtio,readonly=on',
                '-kernel', str(KERNEL), '-append',
                'console=ttyS0,115200 root=/dev/vda2 rootfstype=ext4 rw init=/usr/bin/bash panic=-1 loglevel=4']
        vm = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        sel = selectors.DefaultSelector()
        sel.register(vm.stdout, selectors.EVENT_READ)
        out = bytearray()

        def pump(seconds):
            end = time.monotonic() + seconds
            while time.monotonic() < end:
                for key, _ in sel.select(.2):
                    out.extend(os.read(key.fileobj.fileno(), 65536))

        try:
            pump(4)
            copies = ''.join(f'cp /mnt/u/{path} /{path}.new && chown 0:0 /{path}.new && '
                             f'chmod 755 /{path}.new && mv /{path}.new /{path} && echo "actualizado /{path}" && '
                             for path in FILES)
            script = ('export PATH=/usr/bin; mount -t proc proc /proc; '
                      'mkdir -p /mnt/u && mount -o ro /dev/vdb /mnt/u && '
                      f'{copies}umount /mnt/u && sync && mount -o remount,ro /dev/vda2 / && sync && '
                      'echo CAIRN_UPDATE_$((6*7)) || echo CAIRN_UPDATE_FAILED\n')
            vm.stdin.write(script.encode())
            vm.stdin.flush()
            end = time.monotonic() + 120
            while b'CAIRN_UPDATE_42' not in out and b'CAIRN_UPDATE_FAILED\r' not in out:
                if time.monotonic() > end or vm.poll() is not None:
                    break
                pump(.5)
            pump(1)
        finally:
            vm.kill()
            vm.wait()
        text = out.decode(errors='replace')
        if 'CAIRN_UPDATE_42' not in text:
            raise SystemExit('La actualización falló:\n' + text[-3000:])
        for line in text.splitlines():
            if line.startswith('actualizado '):
                print(line.strip())


if __name__ == '__main__':
    main()
