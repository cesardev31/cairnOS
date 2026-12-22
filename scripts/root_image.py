#!/usr/bin/env python3
"""Empaquetado ext4 sin root; preserva una imagen existente."""
import os
import argparse
import tempfile
from pathlib import Path
import shutil
import shlex
import subprocess
import tomllib

from accounts import HASH, SECRETS, prepare, private_write, shadow
from build_base import ROOT, SYSROOT, WORK, run
from platform_tools import run_linux

IMAGE = ROOT / 'images/cairn-root.ext4'
# Únicos programas setuid: sudo, passwd, el cambio de zona horaria y el montaje FUSE sin
# privilegios (portal de documentos).
SETUID = ('usr/bin/sudo', 'usr/bin/passwd', 'usr/bin/cairn-timezone', 'usr/bin/fusermount3')
BYTES_PER_INODE = 16384


def offline(image):
    for fd in Path('/proc').glob('[0-9]*/fd/*'):
        try:
            if fd.readlink() == image.resolve(): raise RuntimeError('Imagen en uso; apaga la VM antes de modificarla.')
        except (FileNotFoundError, PermissionError, OSError): pass


def install_shadow(image, password_hash):
    offline(image)
    prepare()
    with tempfile.TemporaryDirectory(prefix='shadow-', dir=SECRETS) as temporary:
        source = Path(temporary) / 'shadow.new'
        private_write(source, shadow(password_hash))
        commands = Path(temporary) / 'shadow.debugfs'
        private_write(commands, f'rm /etc/shadow\nwrite {source} /etc/shadow\nset_inode_field /etc/shadow uid 0\nset_inode_field /etc/shadow gid 0\nset_inode_field /etc/shadow mode 0100600\n')
        run_linux(['debugfs', '-w', '-f', str(commands), str(image)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def sync_configuration(image):
    offline(image)
    commands = WORK / 'configuration.debugfs'
    lines = ['mkdir /root', 'set_inode_field /root mode 040700',
             'set_inode_field /root uid 0', 'set_inode_field /root gid 0',
             'rm /etc/cairn/privileged-check.sh', 'rm /etc/cairn/user-check.sh']
    for source in sorted((ROOT / 'config/base').rglob('*')):
        if not source.is_file(): continue
        destination = '/' + str(source.relative_to(ROOT / 'config/base'))
        executable = source.parent.name in ('cairn', 'bin') or source.stat().st_mode & 0o111
        mode = '0100755' if executable else '0100644'
        lines += [f'rm {destination}', f'write {source} {destination}',
                  f'set_inode_field {destination} uid 0', f'set_inode_field {destination} gid 0',
                  f'set_inode_field {destination} mode {mode}']
    commands.write_text('\n'.join(lines) + '\n')
    run_linux(['debugfs', '-w', '-f', commands, image], cwd=ROOT, check=True)


# Idiomas del escritorio (los de `i18n.rs`): traducciones y páginas de ayuda.
LANGUAGES = ('es', 'en', 'pt', 'fr', 'de', 'it')
STRIP = ROOT / 'build/toolchain/bin/x86_64-cairn-linux-gnu-strip'


def trim(root):
    """Quita de la raíz lo que el sysroot necesita para compilar pero el sistema no
    usa al ejecutarse: documentación, bibliotecas estáticas, símbolos y traducciones
    de otros idiomas. El sysroot no se toca."""
    for directory in ('usr/share/doc', 'usr/share/info', 'usr/share/gtk-doc'):
        shutil.rmtree(root / directory, ignore_errors=True)
    for archive in (root / 'usr/lib').glob('*.a'):
        archive.unlink()
    locale = root / 'usr/share/locale'
    if locale.exists():
        for entry in locale.iterdir():
            if entry.is_dir() and entry.name.split('_')[0].split('@')[0] not in LANGUAGES:
                shutil.rmtree(entry)
    elf = []
    for path in (root / 'usr').rglob('*'):
        if path.is_file() and not path.is_symlink() and path.stat().st_mode & 0o111 or path.name.endswith('.so') or '.so.' in path.name:
            if path.is_file() and not path.is_symlink():
                with path.open('rb') as stream:
                    if stream.read(4) == b'\x7fELF':
                        elf.append(str(path))
                # Algunos paquetes instalan binarios de solo lectura (dhcpcd: 0555).
                path.chmod(path.stat().st_mode | 0o200)
    for start in range(0, len(elf), 200):
        subprocess.run([str(STRIP), '--strip-unneeded', *elf[start:start + 200]],
                       check=True, capture_output=True)


def mime_databases(root):
    """Índices de tipos de archivo y de apps que los abren, con las herramientas del propio sistema."""
    loader = [str(SYSROOT / 'usr/lib/ld-linux-x86-64.so.2'), '--library-path', str(SYSROOT / 'usr/lib')]
    for tool, directory in (('update-mime-database', 'usr/share/mime'),
                            ('update-desktop-database', 'usr/share/applications')):
        if (SYSROOT / 'usr/bin' / tool).exists():
            subprocess.run([*loader, str(SYSROOT / 'usr/bin' / tool), str(root / directory)], check=True)


def normalize_public_modes(root):
    """No heredar el umask privado del builder en archivos públicos del sistema."""
    root.chmod(0o755)
    for tree in ('usr', 'etc'):
        base = root / tree
        if not base.exists():
            continue
        for path in [base, *base.rglob('*')]:
            if path.is_symlink():
                continue
            relative = path.relative_to(base)
            private = ('gnupg' in relative.parts or 'private-keys-v1.d' in relative.parts
                       or path.name in ('shadow', 'gshadow')
                       or path.name.endswith(('.token', '.key'))
                       or (path.name.startswith('ssh_host_') and path.name.endswith('_key')))
            if private:
                continue
            if path.is_dir():
                path.chmod(0o755)
            elif path.is_file():
                path.chmod(0o755 if path.stat().st_mode & 0o111 else 0o644)
    for name in ('home', 'var', 'opt', 'mnt', 'dev', 'proc', 'sys', 'run'):
        path = root / name
        if path.is_dir() and not path.is_symlink():
            path.chmod(0o755)


def build(image=IMAGE, installer_payload=None):
    if image.exists():
        print('Imagen existente preservada:', image)
        return
    if (SYSROOT / 'usr/bin/busybox').exists():
        raise RuntimeError('BusyBox ya no forma parte de la base; ejecutar make base-packages.')
    for name in ('zsh', 'cairn-login', 'sudo', 'passwd', 'cairn', 'cairn-logd', 'cairn-timesync', 'cairn-timezone', 'cairn-power', 'cairn-devsync', 'logger', 'dhcpcd', 'ip', 'ss'):
        if not (SYSROOT / 'usr/bin' / name).is_file():
            raise RuntimeError('Falta ' + name + '; primero ejecutar make base-packages.')
    for name in ('logs', 'home'): (WORK / name).mkdir(parents=True, exist_ok=True)
    root = WORK / 'rootfs'
    if root.exists(): shutil.rmtree(root)
    shutil.copytree(SYSROOT, root, symlinks=True)
    shutil.copytree(ROOT / 'config/base', root, dirs_exist_ok=True)
    if installer_payload is not None:
        shutil.copytree(installer_payload, root / 'usr/share/cairnos/installer', dirs_exist_ok=True)
    normalize_public_modes(root)
    trim(root)
    mime_databases(root)
    if (root / 'usr/bin/pacman').exists():
        # Paquetes base del repositorio [cairn] registrados en la base local de pacman.
        from package_repo import install_base
        install_base(root)
    for directory in ('dev', 'proc', 'sys', 'run', 'tmp', 'mnt', 'root', 'var/log', 'var/tmp', 'home/cairn', 'etc/zsh', 'etc/cairn'):
        (root / directory).mkdir(parents=True, exist_ok=True)
    # /var/run es /run, como en todo Linux: ahí buscan el bus del sistema muchos programas.
    if (root / 'var/run').is_dir() and not (root / 'var/run').is_symlink():
        shutil.rmtree(root / 'var/run')
    if not (root / 'var/run').is_symlink():
        (root / 'var/run').symlink_to('../run')
    (root / 'etc/passwd').write_text('root:x:0:0:Root:/root:/bin/sh\ncairn:x:1000:1000:Cairn:/home/cairn:/usr/bin/zsh\n'
                                  # pacman descarga sin privilegios con este usuario (DownloadUser).
                                  'alpm:x:946:946:Descargas de pacman:/var/lib/pacman:/bin/false\n'
                                  # Pantalla de inicio de sesión: sin contraseña ni shell; solo usa el asiento.
                                  'cairn-greeter:x:960:960:Pantalla de inicio:/run/user/960:/bin/false\n'
                                  # Bus D-Bus del sistema (dbus-daemon baja a este usuario).
                                  'messagebus:x:81:81:Bus del sistema:/run/dbus:/bin/false\n')
    (root / 'etc/group').write_text('root:x:0:\nprocmon:x:26:\ntty:x:5:\n'
                                 # Cámaras (/dev/video*): las abren los navegadores y las apps de videollamada.
                                 'video:x:27:cairn\n'
                                 'render:x:28:cairn,cairn-greeter\ninput:x:29:\nseat:x:30:cairn,cairn-greeter\n'
                                 # Dispositivos de sonido (/dev/snd).
                                 'audio:x:63:cairn\n'
                                 # Administradores: pueden usar sudo con su contraseña.
                                 'wheel:x:10:cairn\n'
                                 # Grupos estándar que usan las reglas de dispositivos: discos,
                                 # impresoras, puertos serie (placas tipo Arduino), virtualización…
                                 'disk:x:6:\nlp:x:7:cairn\nkmem:x:9:\ncdrom:x:11:\ndialout:x:18:cairn\ntape:x:33:\nkvm:x:78:\nsgx:x:79:\n'
                                 'cairn:x:1000:\nalpm:x:946:\ncairn-greeter:x:960:\nmessagebus:x:81:\n')
    (root / 'etc/shadow').write_text(shadow(HASH.read_text().strip() if HASH.exists() else '!'))
    (root / 'etc/shadow').chmod(0o600)
    (root / 'etc/securetty').write_text('')
    (root / 'etc/shells').write_text('/bin/sh\n/usr/bin/bash\n/usr/bin/zsh\n')
    (root / 'etc/hostname').write_text('cairn\n')
    (root / 'etc/hosts').write_text('127.0.0.1 localhost cairn\n')
    # Región por omisión, como el locale (es_CO); se cambia en Ajustes → Idioma y región.
    if not (root / 'usr/share/zoneinfo/America/Bogota').is_file():
        raise RuntimeError('Falta la base horaria; primero ejecutar make base-packages.')
    (root / 'etc/localtime').unlink(missing_ok=True)
    (root / 'etc/localtime').symlink_to('/usr/share/zoneinfo/America/Bogota')
    (root / 'etc/nsswitch.conf').write_text('passwd: files\ngroup: files\nshadow: files\nhosts: files dns\n')
    # pacman comprueba el espacio libre con los puntos de montaje de /etc/mtab.
    (root / 'etc/mtab').unlink(missing_ok=True)
    (root / 'etc/mtab').symlink_to('../proc/self/mounts')
    # Las apps que hablan con ALSA directamente salen por PipeWire.
    plugins = root / 'usr/share/alsa/alsa.conf.d'
    if plugins.is_dir():
        (root / 'etc/alsa/conf.d').mkdir(parents=True, exist_ok=True)
        for path in plugins.glob('*.conf'):
            (root / 'etc/alsa/conf.d' / path.name).symlink_to('/usr/share/alsa/alsa.conf.d/' + path.name)
    (root / 'etc/resolv.conf').write_text('')
    (root / 'etc/resolv.conf').chmod(0o644)
    (root / 'home/cairn/.zshrc').write_text('# Configuración personal; los valores base están en /etc/zsh.\n')
    (root / 'home/cairn/.zshrc').chmod(0o600)
    (root / 'home/cairn').chmod(0o700)
    (root / 'root').chmod(0o700)
    (root / 'tmp').chmod(0o1777)
    # Temporales grandes (descargas de Flatpak).
    (root / 'var/tmp').chmod(0o1777)
    (root / 'var/log/messages').touch(mode=0o640)
    for script in (root / 'etc/cairn').glob('*'): script.chmod(0o755)
    for path in SETUID:
        if (root / path).exists(): (root / path).chmod(0o4755)
    # Mantener el ownership saneado antes de crear la imagen.
    for path in root.rglob('*'):
        if path.lstat().st_uid != os.getuid(): raise RuntimeError('Propietario inesperado: ' + str(path))
    image.parent.mkdir(exist_ok=True)
    resource = tomllib.loads((ROOT / 'config/resources.toml').read_text())
    capacity = resource['testbed']['disk_capacity_gib']
    temporary = image.with_suffix('.new.ext4')
    with temporary.open('wb') as stream: stream.truncate(capacity * 1024**3)
    temporary.chmod(0o600)
    # Un inodo por cada 16 KiB. La proporción queda fija al crear la raíz y el
    # instalador la hereda al ampliarla: los programas de Nixpkgs traen cientos de
    # miles de archivos pequeños y ext4 no puede añadir inodos después.
    mkfs = ['mkfs.ext4', '-F', '-L', 'CAIRN_ROOT', '-U', resource['root']['uuid'], '-m', '1',
            '-i', str(BYTES_PER_INODE), '-J', 'size=32', '-E', 'lazy_itable_init=0,lazy_journal_init=0',
            '-d', str(root), str(temporary)]
    fakeroot_script = 'chown -R 0:0 "$1" && exec ' + ' '.join(shlex.quote(arg) for arg in mkfs)
    run(['fakeroot', 'sh', '-c', fakeroot_script, 'fakeroot', str(root)], ROOT,
        'root-image', os.environ.copy())
    commands = WORK / 'ownership.debugfs'
    commands.write_text('set_inode_field /home/cairn uid 1000\nset_inode_field /home/cairn gid 1000\n'
                        'set_inode_field /home/cairn/.zshrc uid 1000\nset_inode_field /home/cairn/.zshrc gid 1000\n'
                        # De root y con el bit setuid aunque la copia lo haya perdido.
                        + ''.join(f'set_inode_field /{path} uid 0\nset_inode_field /{path} gid 0\n'
                                  f'set_inode_field /{path} mode 0104755\n'
                                  for path in SETUID if (root / path).exists()))
    with commands.open('a') as stream:
        if (root / 'usr/bin/cairn-monitor').exists():
            stream.write('set_inode_field /usr/bin/cairn-monitor gid 26\nset_inode_field /usr/bin/cairn-monitor mode 0102755\n')
    run(['debugfs', '-w', '-f', commands, temporary], ROOT, 'root-image', os.environ.copy())
    temporary.replace(image)
    print('Raíz persistente creada:', image, '(cuenta bloqueada hasta configurar contraseña)' if not HASH.exists() else '')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--sync-config', action='store_true')
    parser.add_argument('--output', type=Path, default=IMAGE)
    args = parser.parse_args()
    if args.sync_config: sync_configuration(args.output)
    else: build(args.output)
