#!/usr/bin/env python3
"""Repositorio firmado [cairn] para pacman.

Construye con makepkg los PKGBUILD de `packages/`, firma cada paquete y la base
de datos con la clave del repositorio y deja el árbol listo para publicar en
`build/package-manager/repo/cairn/os/x86_64/`. Usa pacman, makepkg y repo-add
compilados por `build_package_manager.py tools` desde las mismas fuentes
verificadas.

La clave privada vive solo en `build/package-manager/signing/` (fuera de git).
Al sistema llega la clave pública dentro del paquete `cairn-keyring`, que
`install_base()` instala en la raíz de la imagen igual que lo haría pacstrap.

- `key`: crea la clave si no existe y muestra su huella.
- `build`: construye y firma los paquetes y la base de datos del repositorio.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/package-manager'
IMAGES = ROOT / 'images'
SYSROOT_BIN = ROOT / 'sysroot/usr/bin'
NATIVE = WORK / 'native'
SIGNING = WORK / 'signing'
REPO_NAME = 'cairn'
ARCH = 'x86_64'
REPO = WORK / 'repo' / REPO_NAME / 'os' / ARCH
DOCS = ROOT / 'docs/packages'
KEY_NAME = 'Repositorio de CairnOS'
BOOT = tomllib.loads((ROOT / 'config/resources.toml').read_text())['boot']
# Paquetes que la imagen trae instalados y registrados en la base local de pacman.
BASE = ('cairn-keyring', 'cairn-boot', 'cairn-kernel', 'cairn-bootloader', 'cairn-x11', 'cairn-bluetooth', 'cairn-ssh', 'cairn-desktop')
# Programas propios que se actualizan con `cairn-desktop` (los compila build_compositor.py
# y build_base.py en el sysroot). La sesión va en /usr/lib/cairn: /usr/bin/cairn-session
# es un enlace fuera del paquete, porque los equipos ya instalados tienen ahí un script
# sin dueño y su `cairn` no sabe pedirle a pacman que lo reemplace (ver cairn-desktop.install).
# Lo mismo con cairn-login, que la imagen trae en /usr/bin sin dueño.
DESKTOP = ('cairn-compositor', 'cairn-wayland-check', 'cairn-shell', 'cairn-onboarding', 'cairn-greeter',
           'cairn-settings', 'cairn-monitor', 'cairn-calculator', 'cairn-games', 'cairn-console', 'cairn-notes', 'cairn-files', 'cairn-store', 'cairn-dialog', 'cairn-terminal', 'cairn-screencast',
           'cairn-installer', 'cairn-wifi', '../lib/cairn/cairn-lock-auth', '../lib/cairn/cairn-power', '../lib/cairn/cairn-session', '../lib/cairn/cairn-login', 'cairn-services', 'cairn', '../libexec/xdg-desktop-portal-cairn', '../lib/cairn/cairn-icon-theme',
           # La Terminal: foot con los parches propios (build_terminal.py o build_apps.py).
           '../lib/cairn/foot')
# Archivos que no son programas compilados y van con el escritorio: los comprimidos
# de Archivos y su entrada de aplicación, que cairn-desktop.install copia a
# /usr/share/applications en los equipos instalados (allí no tiene dueño).
DESKTOP_DATA = (('sysroot/usr/lib/libatomic.so.1', 'usr/lib/libatomic.so.1', 0o755),
                ('sysroot/usr/share/fonts/cairn/NotoEmoji-variable.ttf', 'usr/share/fonts/cairn/NotoEmoji-variable.ttf', 0o644),
                ('docs/apps/licenses/foot/LICENSE', 'usr/share/licenses/cairn-desktop/foot-MIT.txt', 0o644),
                ('docs/fonts/licenses/font-noto-emoji/OFL.txt', 'usr/share/licenses/cairn-desktop/NotoEmoji-OFL.txt', 0o644),
                ('config/desktop/fastfetch/config.jsonc', 'etc/xdg/fastfetch/config.jsonc', 0o644),
                ('config/desktop/fastfetch/logo.txt', 'usr/share/cairnos/fastfetch/logo.txt', 0o644),
                ('config/desktop/60-cairn-disks.rules', 'usr/lib/udev/rules.d/60-cairn-disks.rules', 0o644),
                ('config/desktop/71-cairn-gamepads.rules', 'usr/lib/udev/rules.d/71-cairn-gamepads.rules', 0o644),
                ('config/desktop/cairn-archive', 'usr/lib/cairn/cairn-archive', 0o755),
                ('config/desktop/org.cairnos.Notes.desktop', 'usr/share/applications/org.cairnos.Notes.desktop', 0o644),
                ('config/desktop/org.cairnos.Games.desktop', 'usr/share/applications/org.cairnos.Games.desktop', 0o644),
                ('config/desktop/org.cairnos.Calculator.desktop', 'usr/share/applications/org.cairnos.Calculator.desktop', 0o644),
                ('config/desktop/org.cairnos.Extract.desktop', 'usr/share/applications/org.cairnos.Extract.desktop', 0o644),
                ('config/base/usr/share/applications/org.cairnos.Files.desktop',
                 'usr/share/cairn/defaults/applications/org.cairnos.Files.desktop', 0o644))
# Fecha fija de los paquetes para que dos construcciones den el mismo archivo.
SOURCE_DATE_EPOCH = '1767225600'


def tool(name):
    # pacman nativo enlaza con las bibliotecas de quien compila (contenedor o
    # anfitrión): se reconstruye si cambió desde la última vez.
    import build_package_manager
    build_package_manager.tools()
    path = NATIVE / 'bin' / name
    if not path.exists():
        raise RuntimeError('Falta ' + name + '; ejecuta `build_package_manager.py tools`')
    return path


def gpg(home, *args, **kwargs):
    result = subprocess.run(['gpg', '--homedir', str(home), '--batch', '--no-autostart', *args], **kwargs)
    if result.returncode:
        error = result.stderr or b''
        if isinstance(error, bytes):
            error = error.decode(errors='replace')
        raise RuntimeError(f"gpg {' '.join(map(str, args))} falló ({result.returncode}): {error.strip()}")
    return result


def signing_key(home=SIGNING, name=KEY_NAME):
    """Huella de la clave de firma; la crea (ed25519, solo firma) si no existe."""
    home.mkdir(parents=True, exist_ok=True, mode=0o700)
    home.chmod(0o700)
    listed = subprocess.run(['gpg', '--homedir', str(home), '--batch', '--with-colons',
                             '--list-secret-keys'], capture_output=True, text=True).stdout
    if 'sec:' not in listed:
        subprocess.run(['gpg', '--homedir', str(home), '--batch', '--passphrase', '',
                        '--pinentry-mode', 'loopback', '--quick-gen-key', name, 'ed25519', 'sign',
                        'never'], check=True, capture_output=True)
        listed = subprocess.run(['gpg', '--homedir', str(home), '--batch', '--with-colons',
                                 '--list-secret-keys'], capture_output=True, text=True).stdout
    lines = listed.splitlines()
    sec = next(i for i, line in enumerate(lines) if line.startswith('sec:'))
    return next(line.split(':')[9] for line in lines[sec:] if line.startswith('fpr:'))


def makepkg_conf(directory, fingerprint):
    """makepkg.conf de CairnOS: zstd, sin depuración ni strip del anfitrión y firma."""
    conf = directory / 'makepkg.conf'
    conf.write_text((NATIVE / 'etc/makepkg.conf').read_text() + f"""
# --- CairnOS ---
CARCH='{ARCH}'
CHOST='x86_64-pc-linux-gnu'
BUILDENV=(!distcc color !ccache !check !sign)
OPTIONS=(!strip docs !libtool !staticlibs emptydirs zipman purge !debug !lto)
PKGEXT='.pkg.tar.zst'
SRCEXT='.src.tar.zst'
COMPRESSZST=(zstd -c -T0 -19 -)
PACKAGER='CairnOS <repositorio>'
GPGKEY='{fingerprint}'
""")
    return conf


def environment(home):
    return {**os.environ, 'PATH': f'{NATIVE}/bin:' + os.environ['PATH'], 'GNUPGHOME': str(home),
            'SOURCE_DATE_EPOCH': SOURCE_DATE_EPOCH, 'LC_ALL': 'C', 'LANG': 'C'}


def makepkg(recipe, output, home=SIGNING, fingerprint=None, extra_env=None, files=(), version=None, release=None):
    """Construye y firma el PKGBUILD de `recipe` y deja paquete y .sig en `output`."""
    fingerprint = fingerprint or signing_key(home)
    with tempfile.TemporaryDirectory(dir=WORK) as temporary:
        start = Path(temporary) / recipe.name
        shutil.copytree(recipe, start)
        for source in files:
            shutil.copy2(source, start / source.name)
        if version:
            recipe_file = start / 'PKGBUILD'
            recipe_file.write_text(recipe_file.read_text().replace('\npkgver=0\n', f'\npkgver={version}\n'))
        if release:
            recipe_file = start / 'PKGBUILD'
            recipe_file.write_text(recipe_file.read_text().replace('\npkgrel=1\n', f'\npkgrel={release}\n'))
        output.mkdir(parents=True, exist_ok=True)
        env = {**environment(home), 'MAKEPKG_CONF': str(makepkg_conf(Path(temporary), fingerprint)),
               'PKGDEST': str(output), 'BUILDDIR': str(Path(temporary) / 'build'),
               'SRCDEST': str(Path(temporary) / 'sources'), **(extra_env or {})}
        before = set(output.glob('*.pkg.tar.zst'))
        subprocess.run([str(tool('makepkg')), '--force', '--nodeps', '--sign', '--key', fingerprint,
                        '--noconfirm'], cwd=start, env=env, check=True)
        built = sorted(set(output.glob('*.pkg.tar.zst')) - before) or sorted(
            output.glob(f'{recipe.name}-*.pkg.tar.zst'))
    return built


def repo_add(directory, packages, home=SIGNING, fingerprint=None):
    """Base de datos firmada `cairn.db` con los paquetes indicados (ya en `directory`)."""
    fingerprint = fingerprint or signing_key(home)
    for stale in directory.glob(f'{REPO_NAME}.*'):
        stale.unlink()
    subprocess.run([str(tool('repo-add')), '--sign', '--key', fingerprint, '--quiet',
                    str(directory / f'{REPO_NAME}.db.tar.gz'), *map(str, packages)],
                   env=environment(home), check=True)


def keyring_files(directory, home=SIGNING):
    """Clave pública y archivos de confianza con el formato de pacman-key --populate."""
    fingerprint = signing_key(home)
    directory.mkdir(parents=True, exist_ok=True)
    with (directory / f'{REPO_NAME}.gpg').open('wb') as stream:
        gpg(home, '--export', fingerprint, stdout=stream)
    (directory / f'{REPO_NAME}-trusted').write_text(f'{fingerprint}:4:\n')
    (directory / f'{REPO_NAME}-revoked').write_text('')
    return [directory / f'{REPO_NAME}{suffix}' for suffix in ('.gpg', '-trusted', '-revoked')]


def desktop_files():
    """Binarios del escritorio en un tar y la versión: la fecha del más reciente."""
    import tarfile, time
    directory = WORK / 'artifacts/cairn-desktop'
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    programs = [(SYSROOT_BIN / name).resolve() for name in DESKTOP]
    missing = [p.name for p in programs if not p.is_file()]
    if missing:
        raise RuntimeError('Faltan en el sysroot: ' + ', '.join(missing))
    newest = max(p.stat().st_mtime for p in programs)
    copies = []
    for program in programs:
        relative = program.relative_to(ROOT / 'sysroot')
        (directory / relative).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(program, directory / relative)
        copies.append(relative)
    # Igual que en la imagen: sin símbolos, con el strip del toolchain propio.
    subprocess.run([str(ROOT / 'build/toolchain/bin/x86_64-cairn-linux-gnu-strip'), '--strip-unneeded',
                    *(str(directory / c) for c in copies)], check=True)
    # El abridor de enlaces también se actualiza con el escritorio. Su entrada
    # antigua en /usr/bin no pertenece a ningún paquete: el hook la migra a un
    # enlace igual que cairn-session. No pasar scripts por strip.
    opener = ROOT / 'config/base/usr/bin/xdg-open'
    relative = Path('usr/lib/cairn/xdg-open')
    (directory / relative).parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(opener, directory / relative)
    (directory / relative).chmod(0o755)
    copies.append(relative)
    newest = max(newest, opener.stat().st_mtime)
    for source, target, mode in DESKTOP_DATA:
        source, relative = ROOT / source, Path(target)
        (directory / relative).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, directory / relative)
        (directory / relative).chmod(mode)
        copies.append(relative)
        newest = max(newest, source.stat().st_mtime)
    with tarfile.open(directory / 'binaries.tar', 'w') as archive:
        for relative in sorted(copies):
            archive.add(directory / relative, arcname=str(relative))
    return [directory / 'binaries.tar'], time.strftime('%Y.%m.%d.%H%M', time.gmtime(newest))


X11_FILES = ROOT / 'docs/x11/files.json'


def x11_paths():
    """Archivos de `cairn-x11` relativos a la raíz (los escribe build_x11.py)."""
    if not X11_FILES.exists():
        raise RuntimeError('Falta docs/x11/files.json; ejecuta `build_x11.py packages`')
    return [record['file'] for record in json.loads(X11_FILES.read_text())['files']]


def x11_files():
    """Capa X11 en un tar, sin símbolos, y su versión: Xwayland y el puente."""
    import tarfile
    directory = WORK / 'artifacts/cairn-x11'
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    records = json.loads(X11_FILES.read_text())['files']
    for record in records:
        source = ROOT / 'sysroot' / record['file']
        target = directory / record['file']
        target.parent.mkdir(parents=True, exist_ok=True)
        if 'link' in record:
            target.symlink_to(record['link'])
        elif hashlib.sha256(source.read_bytes()).hexdigest() != record['sha256']:
            raise RuntimeError('Cambió desde build_x11.py: ' + record['file'])
        else:
            shutil.copy2(source, target)
    binaries = [directory / r['file'] for r in records
                if 'link' not in r and (r['file'].startswith('usr/bin/') or '.so' in r['file'])]
    subprocess.run([str(ROOT / 'build/toolchain/bin/x86_64-cairn-linux-gnu-strip'), '--strip-unneeded',
                    *map(str, binaries)], check=True)
    with tarfile.open(directory / 'x11.tar', 'w') as archive:
        archive.add(directory / 'usr', arcname='usr')
    versions = {p['name']: p['version'] for p in json.loads((ROOT / 'config/x11-sources.json').read_text())}
    return [directory / 'x11.tar'], f"{versions['xwayland']}.{versions['xwayland-satellite']}"


# Archivos de `cairn-bluetooth`: del sysroot y, los servicios, de config/base.
BLUETOOTH_SYSROOT = ('usr/lib/bluetooth/*', 'usr/lib/libbluetooth.so*', 'usr/lib/libsbc.so*',
                     'usr/lib/spa-0.2/bluez5/*', 'usr/share/dbus-1/system.d/bluetooth.conf',
                     'usr/lib/firmware/intel/ibt-*', 'usr/lib/firmware/rtl_bt/*',
                     'usr/lib/firmware/mediatek/BT_RAM_CODE_*', 'usr/lib/firmware/qca/*')
BLUETOOTH_CONFIG = ('etc/cairn/system-bus.sh', 'etc/cairn/bluetooth-service.sh')


def bluetooth_paths():
    """Archivos y enlaces de `cairn-bluetooth`, relativos a la raíz."""
    found = set()
    for pattern in BLUETOOTH_SYSROOT:
        for path in (ROOT / 'sysroot').glob(pattern):
            if path.is_symlink() or path.is_file():
                found.add(str(path.relative_to(ROOT / 'sysroot')))
    if not any(p.startswith('usr/lib/bluetooth/') for p in found):
        raise RuntimeError('Falta BlueZ en el sysroot; ejecuta `build_desktop.py packages`')
    return sorted(found) + list(BLUETOOTH_CONFIG)


def bluetooth_files():
    """Bluetooth en un tar, sin símbolos, y su versión: la de BlueZ y la de sbc."""
    import tarfile
    directory = WORK / 'artifacts/cairn-bluetooth'
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    binaries = []
    for relative in bluetooth_paths():
        source = (ROOT / 'config/base' if relative.startswith('etc/') else ROOT / 'sysroot') / relative
        target = directory / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        if source.is_symlink():
            target.symlink_to(os.readlink(source))
            continue
        shutil.copy2(source, target)
        if relative.startswith('etc/'):
            target.chmod(0o755)
        elif '/firmware/' not in relative and target.read_bytes()[:4] == b'\x7fELF':
            binaries.append(target)
    subprocess.run([str(ROOT / 'build/toolchain/bin/x86_64-cairn-linux-gnu-strip'), '--strip-unneeded',
                    *map(str, binaries)], check=True)
    with tarfile.open(directory / 'bluetooth.tar', 'w') as archive:
        archive.add(directory / 'usr', arcname='usr')
        archive.add(directory / 'etc', arcname='etc')
    versions = {p['name']: p['version'] for p in json.loads((ROOT / 'config/desktop-sources.json').read_text())}
    return [directory / 'bluetooth.tar'], f"{versions['bluez']}.{versions['sbc']}"


KERNEL_BUILD = ROOT / 'config/boot/kernel-package.json'


def kernel_build():
    """Número de compilación de `cairn-kernel` (su pkgrel). Sube solo cuando cambian el
    kernel o el initramfs, que se construyen de forma reproducible: así las personas
    reciben el arranque nuevo cuando de verdad cambia, y no en cada publicación."""
    digest = hashlib.sha256()
    for path in (IMAGES / f"vmlinuz-{BOOT['kernel_release']}", IMAGES / 'initramfs.cpio.gz'):
        digest.update(path.read_bytes())
    known = json.loads(KERNEL_BUILD.read_text()) if KERNEL_BUILD.exists() else {'build': 1, 'sha256': None}
    if known['sha256'] != digest.hexdigest():
        known = {'build': known['build'] + (known['sha256'] is not None), 'sha256': digest.hexdigest()}
        KERNEL_BUILD.write_text(json.dumps(known, indent=2) + '\n')
    return known['build']


def kernel_entry(build):
    """Nombre de la entrada de arranque: la primera compilación conserva el nombre de siempre."""
    return BOOT['kernel_release'] if build == 1 else f"{BOOT['kernel_release']}-{build}"


def boot_files(name):
    """Artefactos construidos que makepkg necesita dentro de la receta."""
    if name not in ('cairn-boot', 'cairn-kernel', 'cairn-bootloader'):
        return ()
    directory = WORK / 'artifacts' / name
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    if name == 'cairn-boot':
        shutil.copy2(IMAGES / 'cairn-boot', directory / 'cairn-boot')
        shutil.copy2(ROOT / 'config/boot/cairn.cfg.in', directory / 'cairn.cfg.in')
    elif name == 'cairn-kernel':
        shutil.copy2(IMAGES / f"vmlinuz-{BOOT['kernel_release']}", directory / 'vmlinuz')
        shutil.copy2(IMAGES / 'initramfs.cpio.gz', directory / 'initramfs.cpio.gz')
        # Cada compilación es una entrada de arranque propia: así la anterior queda de respaldo.
        (directory / 'kernel-release').write_text(kernel_entry(kernel_build()) + '\n')
    else:
        shutil.copy2(IMAGES / 'BOOTX64.EFI', directory / 'BOOTX64.EFI')
        menu = ROOT / 'build/boot-menu/menu.efi'
        if not menu.exists():
            raise RuntimeError('Falta el menú de arranque: `make boot-menu` en un equipo con Tarn')
        shutil.copy2(menu, directory / 'menu.efi')
        (directory / 'loader-release').write_text(BOOT['loader_release'] + '\n')
    files = sorted(directory.iterdir())
    missing = [str(path) for path in files if path.stat().st_size == 0]
    if missing:
        raise RuntimeError('Artefactos de arranque vacíos: ' + ', '.join(missing))
    return files


def ssh_paths(server=False):
    from build_ssh import paths
    return paths(server)


def ssh_files(server=False):
    """Solo archivos del manifiesto verificado; nunca claves del constructor."""
    import tarfile
    manifest = json.loads((ROOT / 'docs/ssh/files.json').read_text())
    records = {r['file']: r['sha256'] for r in manifest['files']}
    directory = WORK / 'artifacts' / ('cairn-ssh-server' if server else 'cairn-ssh')
    directory.mkdir(parents=True, exist_ok=True)
    with tarfile.open(directory / 'ssh.tar', 'w') as archive:
        for relative in ssh_paths(server):
            source = (ROOT / 'config/base' if relative == 'etc/cairn/ssh-service.sh' else ROOT / 'sysroot') / relative
            if hashlib.sha256(source.read_bytes()).hexdigest() != records[relative]:
                raise RuntimeError('Cambió desde build_ssh.py: ' + relative)
            archive.add(source, arcname=relative, filter=ssh_mode)
    return [directory / 'ssh.tar'], manifest['version']


def ssh_mode(info):
    """Permisos del sistema, no los del constructor (su umask puede ser 077):
    programas 755, configuración y licencias 644, todo de root."""
    program = info.name.startswith(('usr/bin/', 'usr/sbin/', 'usr/lib/openssh/')) or info.name.endswith('.sh')
    info.mode = 0o755 if info.isdir() or program else 0o644
    info.uid = info.gid = 0
    info.uname = info.gname = 'root'
    return info


def build():
    fingerprint = signing_key()
    if REPO.exists():
        shutil.rmtree(REPO)
    REPO.mkdir(parents=True)
    packages = []
    for recipe in sorted((ROOT / 'packages').iterdir()):
        files, version = boot_files(recipe.name), None
        if recipe.name == 'cairn-keyring':
            files = keyring_files(WORK / 'keyring')
        if recipe.name == 'cairn-desktop':
            files, version = desktop_files()
        if recipe.name == 'cairn-x11':
            files, version = x11_files()
        if recipe.name == 'cairn-bluetooth':
            files, version = bluetooth_files()
        if recipe.name in ('cairn-ssh', 'cairn-ssh-server'):
            files, version = ssh_files(recipe.name == 'cairn-ssh-server')
        release = kernel_build() if recipe.name == 'cairn-kernel' else None
        packages += makepkg(recipe, REPO, fingerprint=fingerprint, files=files, version=version, release=release)
    repo_add(REPO, packages, fingerprint=fingerprint)
    record = {
        'repository': REPO_NAME,
        'architecture': ARCH,
        'signing_key': fingerprint,
        'packages': [{'file': p.name, 'signature': (p.parent / (p.name + '.sig')).exists()}
                     for p in packages],
        'database': sorted(p.name for p in REPO.glob(f'{REPO_NAME}.db*')),
    }
    DOCS.mkdir(parents=True, exist_ok=True)
    (DOCS / 'repository.json').write_text(json.dumps(record, indent=2, ensure_ascii=False) + '\n')
    print('Repositorio firmado:', REPO, f'({fingerprint})')


def trust_keyring(root):
    """Anillo de pacman en `root/etc/pacman.d/gnupg` con las claves de confianza de
    `usr/share/pacman/keyrings`. Solo contiene claves públicas: la confianza se fija
    con ownertrust, sin clave maestra local que viajara dentro de la imagen.
    GnuPG trabaja en un directorio temporal corto: el socket de su agente no cabe
    en rutas largas como la del árbol de compilación."""
    keyrings = root / 'usr/share/pacman/keyrings'
    home = root / 'etc/pacman.d/gnupg'
    if home.exists():
        shutil.rmtree(home)
    home.mkdir(parents=True, mode=0o755)
    with tempfile.TemporaryDirectory(prefix='cairn-gnupg-') as temporary:
        work = Path(temporary)
        (work / 'gpg.conf').write_text('no-greeting\nno-permission-warning\nlock-never\n'
                                       'keyserver-options timeout=10\nkeyserver-options import-clean\n')
        ownertrust = ''
        for keyring in sorted(keyrings.glob('*.gpg')):
            gpg(work, '--quiet', '--import', str(keyring), capture_output=True)
            trusted = keyring.with_name(keyring.stem + '-trusted')
            for line in trusted.read_text().split() if trusted.exists() else []:
                ownertrust += line.split(':')[0] + ':6:\n'
        gpg(work, '--import-ownertrust', input=ownertrust.encode(), capture_output=True)
        gpg(work, '--check-trustdb', capture_output=True)
        # pacman comprueba `pubring.gpg` y `trustdb.gpg`, igual que `pacman-key --init`
        # (GnuPG 2.4 guarda las claves en `pubring.kbx` y deja `pubring.gpg` vacío).
        (work / 'pubring.gpg').touch()
        for leftover in list(work.glob('S.*')) + list(work.glob('*~')) + [work / 'random_seed']:
            leftover.unlink(missing_ok=True)
        for path in work.iterdir():
            if path.is_dir():
                shutil.copytree(path, home / path.name, symlinks=True)
                (home / path.name).chmod(0o755)
            else:
                shutil.copy2(path, home / path.name)
                (home / path.name).chmod(0o644)


def install_base(root):
    """Instala los paquetes base del repositorio en la raíz de la imagen con pacman
    (como pacstrap): quedan en `/var/lib/pacman/local` y pacman puede actualizarlos."""
    if not (REPO / f'{REPO_NAME}.db').exists():
        raise RuntimeError('Falta el repositorio; ejecuta `make package-repo`')
    database = root / 'var/lib/pacman'
    for directory in (database, root / 'var/cache/pacman/pkg', root / 'etc/pacman.d/hooks'):
        directory.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=WORK) as temporary:
        # Caché propia de esta instalación: el repositorio es local y así un paquete
        # reconstruido no se confunde con la copia que dejó una imagen anterior.
        cache = Path(temporary) / 'cache'
        cache.mkdir()
        conf = Path(temporary) / 'pacman.conf'
        conf.write_text(f"""[options]
Architecture = {ARCH}
SigLevel = Required DatabaseRequired
LocalFileSigLevel = Required
[{REPO_NAME}]
Server = file://{REPO.parent.parent.parent}/$repo/os/$arch
""")
        # Anillo temporal en el equipo de compilación para verificar los paquetes antes
        # de instalarlos; el de la imagen se genera después desde el propio paquete.
        staging = Path(temporary) / 'stage'
        (staging / 'usr/share/pacman/keyrings').mkdir(parents=True)
        keyring_files(staging / 'usr/share/pacman/keyrings')
        trust_keyring(staging)
        command = [str(tool('pacman')), '--config', str(conf), '--root', str(root),
                   '--dbpath', str(database), '--cachedir', str(cache),
                   '--gpgdir', str(staging / 'etc/pacman.d/gnupg'),
                   '--noconfirm', '--noscriptlet', '--disable-sandbox', '--noprogressbar']
        env = environment(SIGNING)
        # La copia del sysroot ya trae los binarios del escritorio: el paquete los hace suyos.
        for name in DESKTOP:
            (root / 'usr/bin' / name).unlink(missing_ok=True)  # admite ../libexec/…
        for relative in [*(target for _, target, _ in DESKTOP_DATA),
                         *x11_paths(), *bluetooth_paths(), *ssh_paths(), *ssh_paths(True)]:
            path = root / relative
            if path.is_symlink() or path.is_file():
                path.unlink()
        subprocess.run(['fakeroot', *command, '-Sy', *BASE], env=env, check=True)
    for name in ('cairn-power', 'xdg-open', 'foot'):
        link = root / 'usr/bin' / name
        if (root / 'usr/lib/cairn' / name).exists():
            link.unlink(missing_ok=True)
            link.symlink_to('/usr/lib/cairn/' + name)
    trust_keyring(root)
    (database / 'sync').exists() and shutil.rmtree(database / 'sync')
    (database / 'db.lck').unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description='Repositorio firmado [cairn] para pacman')
    parser.add_argument('action', choices=['key', 'build'])
    args = parser.parse_args()
    WORK.mkdir(parents=True, exist_ok=True)
    if args.action == 'key':
        print(signing_key())
    else:
        build()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
