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
import json
from accounts import SECRETS, prepare, private_write
import secrets
import os
import selectors
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

from root_image import LANGUAGES
from testbed import KERNEL, qemu_binary, qemu_host

ROOT = Path(__file__).resolve().parent.parent
SYSROOT = ROOT / 'sysroot'
FILES = {f'usr/bin/{name}': SYSROOT / 'usr/bin' / name for name in
         ('cairn-compositor', 'cairn-shell', 'cairn-onboarding', 'cairn-greeter', 'cairn-settings',
          'cairn-terminal', 'cairn-installer', 'cairn-monitor', 'cairn-store', 'cairn-calculator', 'cairn-notes')}
FILES['usr/bin/cairn-session'] = SYSROOT / 'usr/lib/cairn/cairn-session'
FILES['usr/bin/cairn-timezone'] = SYSROOT / 'usr/bin/cairn-timezone'
# Idiomas y regiones: locales y los textos traducidos del sistema, por carpetas.
TREES = ('usr/share/zoneinfo', 'usr/lib/locale', 'usr/share/locale')
for name in ('Settings', 'Terminal', 'Monitor', 'Browser', 'Files'):
    path = f'usr/share/applications/org.cairnos.{name}.desktop'
    FILES[path] = ROOT / 'config/base' / path
for name in ('Calculator', 'Notes'):
    FILES[f'usr/share/applications/org.cairnos.{name}.desktop'] = ROOT / f'config/desktop/org.cairnos.{name}.desktop'
# Terminal: sudo propio y `clear`/`tput`/`reset` de ncurses, con el zshrc base.
for name in ('foot', 'cairn', 'sudo', 'passwd', 'cairn-login', 'cairn-power', 'clear', 'tput', 'tset', 'reset'):
    FILES[f'usr/bin/{name}'] = SYSROOT / 'usr/bin' / name
for path in ('etc/os-release', 'etc/xdg/Thunar/uca.xml', 'etc/xdg/foot/foot.ini', 'etc/zsh/zshrc', 'etc/zsh/zshenv', 'etc/profile'):
    FILES[path] = ROOT / 'config/base' / path
# Initramfs con el init: se instala en la raíz y `cairn-boot sync` lo pasa a la ESP.
INITRAMFS = 'usr/lib/cairn/boot/initramfs.cpio.gz'
FILES[INITRAMFS] = ROOT / 'images/initramfs.cpio.gz'
# Con él llegan los controles de batería, frecuencia y cámaras.
KERNEL_PATH = 'usr/lib/cairn/boot/vmlinuz'
FILES[KERNEL_PATH] = KERNEL
MODES = {**{path: '644' for path in FILES if path.endswith('.desktop')},
         'usr/bin/cairn-timezone': '4755', 'usr/bin/cairn-monitor': '2755',
         'usr/bin/sudo': '4755', 'usr/bin/passwd': '4755', 'etc/os-release': '644', 'etc/xdg/Thunar/uca.xml': '644', 'etc/xdg/foot/foot.ini': '644', 'etc/zsh/zshrc': '644', 'etc/zsh/zshenv': '644', 'etc/profile': '644', INITRAMFS: '644', KERNEL_PATH: '644'}


def esp_uuid(image):
    """UUID de la ESP: el número de serie de su FAT32, en la primera partición."""
    with image.open('rb') as disk:
        disk.seek(2 * 512 + 32)
        start = int.from_bytes(disk.read(8), 'little') * 512
        disk.seek(start)
        sector = disk.read(512)
    if sector[82:87] != b'FAT32' or sector[510:] != b'\x55\xaa':
        raise SystemExit('La primera partición no es una ESP FAT32.')
    serial = int.from_bytes(sector[67:71], 'little')
    return f'{serial >> 16:04X}-{serial & 0xffff:04X}'


def update_script(esp):
    """Órdenes que se ejecutan en el invitado.

    Van en un archivo del disco de actualización: la consola serie recorta las
    líneas largas.
    """
    lines = ['set -e', "if ! grep -q '^procmon:x:26:' /etc/group; then ! grep -q '^[^:]*:[^:]*:26:' /etc/group; echo 'procmon:x:26:' >> /etc/group; fi"]
    for path in FILES:
        mode = MODES.get(path, '755')
        lines += [f'mkdir -p /{Path(path).parent}', f'cp /mnt/u/{path} /{path}.new', f'chown 0:0 /{path}.new',
                  f'chown 0:{26 if path == "usr/bin/cairn-monitor" else 0} /{path}.new', f'chmod {mode} /{path}.new', f'mv /{path}.new /{path}',
                  f'echo "actualizado /{path}"']
    for tree in TREES:
        lines += [f'mkdir -p /{tree}', f'cp -a /mnt/u/{tree}/. /{tree}/', f'chown -R 0:0 /{tree}',
                  f'find /{tree} -type d -exec chmod 755 {{}} +',
                  f'find /{tree} -type f -exec chmod 644 {{}} +',
                  f'echo "actualizado /{tree}"']
    # Discos instalados antes de poder elegir la zona horaria.
    lines += ['test -e /etc/localtime || ln -s /usr/share/zoneinfo/America/Bogota /etc/localtime']
    # Discos instalados antes de Flatpak, que descarga en /var/tmp.
    lines += ['mkdir -p /var/tmp', 'chmod 1777 /var/tmp']
    # Discos instalados antes de sudo: grupo wheel con la cuenta del usuario.
    lines += ["if ! grep -q '^wheel:' /etc/group; then",
              "  u=$(awk -F: '$3==1000{print $1}' /etc/passwd)",
              '  echo "wheel:x:10:$u" >> /etc/group',
              '  echo "actualizado /etc/group (wheel: $u)"',
              'fi',
              'sync',
              'mkdir -p /mnt/esp',
              'mount -t vfat /dev/vda1 /mnt/esp',
              f'cairn-boot sync --esp /mnt/esp --esp-uuid {esp}',
              'umount /mnt/esp',
              'rmdir /mnt/esp',
              'sync',
              'mount -o remount,ro /dev/vda2 /']
    return '\n'.join(lines) + '\n'


def other_languages(directory, names):
    """Traducciones de idiomas que el sistema no lleva."""
    if Path(directory) != SYSROOT / 'usr/share/locale':
        return []
    return [n for n in names if n.split('_')[0].split('@')[0] not in LANGUAGES]


def payload(directory, esp):
    """Disco ext4 con los archivos, en las mismas rutas que en la raíz."""
    tree = directory / 'tree'
    for path, source in FILES.items():
        dest = tree / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, dest)
        dest.chmod(0o755)
    for path in TREES:
        shutil.copytree(SYSROOT / path, tree / path, symlinks=True, dirs_exist_ok=True,
                        ignore=other_languages if path == 'usr/share/locale' else None)
    (tree / 'update.sh').write_text(update_script(esp))
    image = directory / 'payload.ext4'
    size = sum(p.stat().st_size for p in tree.rglob('*') if p.is_file()) // (1 << 20) + 64
    subprocess.run(['mke2fs', '-q', '-t', 'ext4', '-L', 'CAIRN_UPDATE', '-d', str(tree),
                    str(image), f'{size}M'], check=True)
    return image


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument('--image', type=Path, default=ROOT / 'images/cairn-manual.img')
    p.add_argument('--enable-hot-update', action='store_true', help='Instala el canal de desarrollo autenticado en este disco')
    a = p.parse_args()
    if not a.image.is_file():
        raise SystemExit(f'No existe {a.image}')
    if subprocess.run(['fuser', str(a.image)], capture_output=True).returncode == 0:
        raise SystemExit('El disco está en uso: apaga primero la máquina virtual.')
    if a.enable_hot_update:
        prepare()
        token = SECRETS / 'devsync.token'
        if not token.exists(): private_write(token, secrets.token_hex(32) + '\n')
        private_write(SECRETS / 'devsync.json', json.dumps({'image': str(a.image.resolve()), 'token_file': str(token), 'port': 7823}) + '\n')
        FILES['usr/bin/cairn-devsync'] = SYSROOT / 'usr/bin/cairn-devsync'
        FILES['etc/cairn/devsync.token'] = token
        MODES['etc/cairn/devsync.token'] = '400'
    for source in FILES.values():
        if not source.is_file():
            raise SystemExit(f'Falta {source}: ejecuta antes make graphics-compositor')
    accel, cpu, _, _ = qemu_host()
    with tempfile.TemporaryDirectory(dir=ROOT / 'build') as work:
        update = payload(Path(work), esp_uuid(a.image))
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
            script = ('export PATH=/usr/bin; mount -t proc proc /proc; mkdir -p /mnt/u && '
                      'mount -o ro /dev/vdb /mnt/u && bash /mnt/u/update.sh && '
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
            if line.startswith(('actualizado ', 'CAIRN_BOOT_SYNC')):
                print(line.strip())


if __name__ == '__main__':
    main()
