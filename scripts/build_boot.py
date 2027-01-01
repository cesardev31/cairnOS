#!/usr/bin/env python3
"""Construcción del kernel, initramfs y cargador UEFI; sin sudo ni discos físicos."""
import argparse
import concurrent.futures
import gzip
import hashlib
import json
import os
import posixpath
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tomllib

from bootstrap import download, digest

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/boot'
DOCS = ROOT / 'docs/boot'
IMAGES = ROOT / 'images'
TOOLS = ROOT / 'build/toolchain'
BOOT = ROOT / 'build/boot-tools'
TARGET = 'x86_64-cairn-linux-gnu'
CONFIG = tomllib.loads((ROOT / 'config/resources.toml').read_text())
KERNEL_RELEASE = CONFIG['boot']['kernel_release']
LOADER_RELEASE = CONFIG['boot']['loader_release']
SOURCE = ROOT / 'build/bootstrap/sources' / ('linux-' + KERNEL_RELEASE.removesuffix('-cairn'))
PACKAGES = json.loads((ROOT / 'config/boot-sources.json').read_text())


def env():
    cargo = shutil.which('cargo')
    path = f'{BOOT}/bin:{TOOLS}/bin:'
    if cargo:
        path += str(Path(cargo).parent) + ':'
    path += '/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin'
    extra = {}
    # Un toolchain que necesita bibliotecas fuera de las rutas del sistema.
    if os.environ.get('LD_LIBRARY_PATH'):
        extra['LD_LIBRARY_PATH'] = os.environ['LD_LIBRARY_PATH']
    for name, default in (('RUSTUP_HOME', '.rustup'), ('CARGO_HOME', '.cargo')):
        value = os.environ.get(name, str(Path.home() / default))
        if Path(value).is_dir():
            extra[name] = value
    return {'PATH': path, 'HOME': str(WORK / 'home'), **extra,
            'LC_ALL': 'C', 'TZ': 'UTC', 'SOURCE_DATE_EPOCH': '1767225600',
            'CFLAGS': '-O2 -g0', 'CXXFLAGS': '-O2 -g0', 'CC': 'gcc -std=gnu17',
            'CONFIG_SITE': '/dev/null'}


def command(args, directory, name, extra=None):
    log = WORK / 'logs' / (name + '.log')
    print('Ejecutando:', ' '.join(map(str, args)), flush=True)
    with log.open('a') as stream:
        stream.write('\n$ ' + ' '.join(map(str, args)) + '\n')
        stream.flush()
        result = subprocess.run(list(map(str, args)), cwd=directory, env=extra or env(), stdout=stream, stderr=subprocess.STDOUT)
    if result.returncode:
        lines = log.read_text(errors='replace').splitlines()
        print('\n'.join(lines[-18:]), flush=True)
        raise RuntimeError(f'Falló {name}; log: {log}')


def tools():
    locks = {}
    def fetch(p):
        archive = ROOT / 'downloads' / p['url'].split('/')[-1]
        download(p['url'], archive)
        download(p['url'] + '.sig', Path(str(archive) + '.sig'))
        return p, archive
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        fetched = list(pool.map(fetch, PACKAGES))
    old = json.loads((DOCS / 'sources.lock.json').read_text()) if (DOCS / 'sources.lock.json').exists() else {}
    for p, archive in fetched:
        if p['name'] in old and old[p['name']]['sha256'] != digest(archive):
            raise RuntimeError('Hash distinto al lock: ' + p['name'])
        verification = subprocess.run(['gpg', '--homedir', str(ROOT / 'build/bootstrap/gnupg'), '--batch',
                                      '--status-fd', '1', '--verify', str(archive) + '.sig', str(archive)],
                                     capture_output=True, text=True)
        (WORK / 'logs' / (p['name'] + '-signature.log')).write_text(verification.stdout + verification.stderr)
        valid = [line.split()[2] for line in verification.stdout.splitlines() if line.startswith('[GNUPG:] VALIDSIG ')]
        if verification.returncode or not valid:
            raise RuntimeError('Firma no válida: ' + p['name'] + '\n' + verification.stderr)
        locks[p['name']] = {**p, 'sha256': digest(archive), 'signer_fingerprint': valid[0]}
        source = WORK / 'sources' / f'{p["name"]}-{p["version"]}'
        if not source.exists():
            with tarfile.open(archive) as tar:
                destination = WORK / 'sources'
                if sys.version_info >= (3, 12):
                    tar.extractall(destination, filter='data')
                else:
                    for member in tar.getmembers():
                        member_path = PurePosixPath(member.name)
                        if member_path.is_absolute() or '..' in member_path.parts:
                            raise RuntimeError(f'Miembro fuera de fuentes: {member.name}')
                        if member.issym() or member.islnk():
                            link = PurePosixPath(member.linkname)
                            if link.is_absolute():
                                raise RuntimeError(f'Enlace fuera de fuentes: {member.name}')
                            resolved = (posixpath.normpath(posixpath.join(
                                posixpath.dirname(member.name), member.linkname)) if member.issym()
                                else posixpath.normpath(member.linkname))
                            root = member.name.split('/', 1)[0]
                            if resolved != root and not resolved.startswith(root + '/'):
                                raise RuntimeError(f'Enlace fuera de fuentes: {member.name}')
                    tar.extractall(destination)
        license_dir = DOCS / 'licenses' / p['name']
        license_dir.mkdir(parents=True, exist_ok=True)
        for f in source.glob('COPYING*'):
            if f.is_file(): shutil.copy2(f, license_dir / f.name)
    (DOCS / 'sources.lock.json').write_text(json.dumps(locks, indent=2) + '\n')
    for p, _ in fetched:
        source = WORK / 'sources' / f'{p["name"]}-{p["version"]}'
        build = WORK / 'objects' / p['name']
        flags = [source / 'configure', f'--prefix={BOOT}', '--disable-nls']
        tool_env = env()
        if p['name'] == 'bc':
            flags += ['--without-readline']
        else:
            flags += [f'--target={TARGET}', '--with-platform=efi', '--disable-werror',
                      '--disable-device-mapper', '--disable-efiemu']
            tool_env['TARGET_CC'] = str(TOOLS / 'bin' / (TARGET + '-gcc'))
            tool_env['TARGET_OBJCOPY'] = str(TOOLS / 'bin' / (TARGET + '-objcopy'))
            tool_env['TARGET_NM'] = str(TOOLS / 'bin' / (TARGET + '-nm'))
            # GRUB escribe en pantalla la ruta de su fuente en cada error: que sea
            # la del paquete (grub-2.14/…), no la del equipo donde se compiló.
            tool_env['TARGET_CFLAGS'] = (f'-Os -ffile-prefix-map={source}={source.name} '
                                         f'-ffile-prefix-map={build}={source.name}')
        recipe = json.dumps([list(map(str, flags)), tool_env.get('TARGET_CFLAGS', '')])
        stamp = build / '.cairn-recipe'
        sentinel = BOOT / 'bin' / ('bc' if p['name'] == 'bc' else 'grub-mkstandalone')
        if sentinel.exists() and stamp.exists() and stamp.read_text() == recipe:
            continue
        if sentinel.exists() and p['name'] == 'bc':
            continue  # bc solo sirve para compilar el kernel: no llega al sistema.
        if build.exists():
            shutil.rmtree(build)
        build.mkdir(parents=True)
        command(flags, build, p['name'], tool_env)
        command(['make', f'-j{CONFIG["build"]["jobs"]}'], build, p['name'], tool_env)
        command(['make', 'install'], build, p['name'], tool_env)
        stamp.write_text(recipe)


def patch_kernel():
    """Aplica los parches propios a la fuente, una vez. Devuelve su huella."""
    marker = SOURCE / '.cairn-patches'
    wanted = [f'{digest(p)}  {p.name}' for p in sorted((ROOT / 'patches').glob('linux-*.patch'))]
    done = marker.read_text().splitlines() if marker.exists() else []
    if done != wanted[:len(done)]:
        raise RuntimeError(f'Cambió un parche ya aplicado: borrar {SOURCE} para extraerla de nuevo')
    # `git apply` fuera de un repositorio, para no mirar el de CairnOS.
    outside = {**os.environ, 'GIT_CEILING_DIRECTORIES': str(SOURCE.parent)}
    for line in wanted[len(done):]:
        subprocess.run(['git', 'apply', str(ROOT / 'patches' / line.split('  ')[1])], cwd=SOURCE, env=outside, check=True)
        done.append(line)
        marker.write_text('\n'.join(done) + '\n')
    return '\n'.join(wanted)


def kernel(radios=False):
    """Kernel del sistema. Con `radios`, el del banco de pruebas de Wi-Fi: el mismo
    más adaptadores simulados, en su propio directorio e imagen."""
    KERNEL = ROOT / ('build/kernel-wifi-testbed' if radios else 'build/kernel')
    if not (BOOT / 'bin/bc').exists():
        raise RuntimeError('Primero construir las herramientas: build_boot.py tools')
    # La fuente proviene del archivo ya firmado y bloqueado en el bootstrap.
    record = json.loads((ROOT / 'docs/bootstrap/sources.lock.json').read_text())['linux']
    assert digest(ROOT / 'downloads' / record['archive']) == record['sha256']
    KERNEL.mkdir(exist_ok=True)
    config_stamp = KERNEL / '.platform-fragment.sha256'
    fragment = ROOT / 'config/kernel-platform.fragment'
    kernel_image = IMAGES / f'vmlinuz-{KERNEL_RELEASE}'
    if radios:
        text = fragment.read_text() + (ROOT / 'config/testbed-wifi.fragment').read_text()
        fragment = KERNEL / 'platform.fragment'
        fragment.write_text(text)
        kernel_image = KERNEL / 'vmlinuz'
    fragment_hash = hashlib.sha256((digest(fragment) + patch_kernel()).encode()).hexdigest()
    if kernel_image.exists() and config_stamp.exists() and config_stamp.read_text().strip() == fragment_hash:
        print('Kernel vigente para la configuración de plataforma.', flush=True)
        return
    kernel_env = env()
    kernel_env.pop('CC')
    kernel_env.update({'KBUILD_BUILD_USER': 'cairn', 'KBUILD_BUILD_HOST': 'builder',
                       'KBUILD_BUILD_TIMESTAMP': 'Thu Jan 1 00:00:00 UTC 2026',
                       'KBUILD_BUILD_VERSION': '1', 'KCONFIG_ALLCONFIG': str(fragment)})
    base = ['make', '-C', SOURCE, f'O={KERNEL}', 'ARCH=x86', f'CROSS_COMPILE={TOOLS}/bin/{TARGET}-']
    command(base + ['allnoconfig'], ROOT, 'kernel', kernel_env)
    final_config = (KERNEL / '.config').read_text()
    required = ['64BIT', 'SMP', 'BLK_DEV_INITRD', 'RD_GZIP', 'BINFMT_ELF', 'BINFMT_SCRIPT',
                'SERIAL_8250_CONSOLE', 'DEVTMPFS', 'PROC_FS', 'SYSFS', 'TMPFS', 'ACPI',
                'PCI', 'VIRTIO_PCI', 'VIRTIO_BLK', 'VIRTIO_NET', 'EFI_STUB',
                'DRM_I915', 'DRM_AMDGPU', 'DRM_VIRTIO_GPU', 'DRM_VIRTIO_GPU_KMS', 'INPUT_EVDEV', 'USB_HID', 'VT',
                'INOTIFY_USER', 'CFG80211', 'MAC80211', 'CFG80211_REQUIRE_SIGNED_REGDB', 'IWLWIFI', 'IWLDVM', 'IWLMVM',
                'IWLMLD', 'RFKILL', 'FW_LOADER_COMPRESS_XZ', 'R8169', 'REALTEK_PHY', 'USB_RTL8152', 'USB_NET_CDC_NCM',
                'USB_NET_RNDIS_HOST', 'USB_PCI', 'USB_XHCI_PCI', 'USB_EHCI_PCI', 'USB_STORAGE', 'USB_UAS', 'OVERLAY_FS', 'PCI_MSI', 'IOSCHED_BFQ', 'BLK_WBT_MQ', 'X86_X2APIC', 'MFD_INTEL_LPSS_PCI',
                'I2C_DESIGNWARE_PLATFORM', 'I2C_HID_ACPI', 'PINCTRL_TIGERLAKE', 'HID_MULTITOUCH', 'NTSYNC', 'INPUT_GUIDE_BUTTON', 'CROSS_MEMORY_ATTACH']
    if radios:
        required.append('MAC80211_HWSIM')
    elif 'CONFIG_MAC80211_HWSIM=y' in final_config:
        raise RuntimeError('Las radios simuladas no van en el kernel del sistema.')
    for name in required:
        if f'CONFIG_{name}=y\n' not in final_config:
            raise RuntimeError('Kconfig no activó la opción requerida: ' + name)
    # Kconfig descarta en silencio lo que tiene dependencias apagadas: toda opción
    # `=y` del fragmento tiene que llegar a la configuración final.
    dropped = [line.split('=')[0] for line in fragment.read_text().splitlines()
               if line.startswith('CONFIG_') and line.endswith('=y') and line + '\n' not in final_config]
    if dropped:
        raise RuntimeError('Kconfig descartó opciones del fragmento: ' + ', '.join(dropped))
    if not radios:
        shutil.copy2(KERNEL / '.config', DOCS / 'kernel.config')
    command(base + [f'-j{CONFIG["build"]["jobs"]}', 'bzImage'], ROOT, 'kernel', kernel_env)
    shutil.copy2(KERNEL / 'arch/x86/boot/bzImage', kernel_image)
    config_stamp.write_text(fragment_hash + '\n')


def cpio(root, destination):
    # newc con UID/GID 0; nodos de dispositivo sin ejecutar mknod en el host.
    ino = 0
    with destination.open('wb') as out:
        def entry(name, mode, content=b'', device=(0, 0)):
            nonlocal ino
            ino += 1
            encoded = name.encode() + b'\0'
            fields = [ino, mode, 0, 0, 1, 1767225600, len(content), 0, 0, *device, len(encoded), 0]
            header = b'070701' + ''.join(f'{value:08x}' for value in fields).encode()
            out.write(header + encoded)
            out.write(b'\0' * (-(len(header) + len(encoded)) % 4))
            out.write(content)
            out.write(b'\0' * (-len(content) % 4))
        for p in sorted(root.rglob('*')):
            name = str(p.relative_to(root))
            if p.is_symlink():
                entry(name, stat.S_IFLNK | 0o777, str(p.readlink()).encode())
            elif p.is_dir():
                entry(name, stat.S_IFDIR | stat.S_IMODE(p.stat().st_mode))
            elif p.is_file():
                entry(name, stat.S_IFREG | stat.S_IMODE(p.stat().st_mode), p.read_bytes())
        entry('dev/console', stat.S_IFCHR | 0o600, device=(5, 1))
        entry('dev/null', stat.S_IFCHR | 0o666, device=(1, 3))
        entry('TRAILER!!!', 0)


def initramfs():
    command([TOOLS / 'bin' / (TARGET + '-gcc'), f'--sysroot={ROOT}/sysroot',
             '-O2', '-g0', ROOT / 'tests/bootstrap-check.c', '-o',
             ROOT / 'sysroot/usr/bin/cairn-bootstrap-check'], ROOT, 'bootstrap-check')
    rust_env = os.environ.copy()
    rust_env['CAIRN_ROOT_UUID'] = CONFIG['root']['uuid']
    # Aplicar el linker al binario; build.rs es una herramienta del host y usa std.
    command(['cargo', 'rustc', '--release', '--offline', '--locked', '--target', 'x86_64-unknown-linux-gnu',
             '-p', 'cairn-init', '--', '-C', f'linker={TOOLS}/bin/{TARGET}-gcc'], ROOT, 'rust-init', rust_env)
    login()
    binary = ROOT / 'build/cargo/x86_64-unknown-linux-gnu/release/cairn-init'
    dynamic = subprocess.check_output(['readelf', '-d', str(binary)], text=True)
    program = subprocess.check_output(['readelf', '-l', str(binary)], text=True)
    assert 'NEEDED' not in dynamic and 'INTERP' not in program
    root = WORK / 'rootfs'
    if root.exists(): shutil.rmtree(root)
    for name in ['usr/bin', 'usr/lib', 'etc', 'dev', 'proc', 'sys', 'run', 'tmp', 'root']:
        (root / name).mkdir(parents=True, exist_ok=True)
    (root / 'tmp').chmod(0o1777)
    (root / 'root').chmod(0o700)
    (root / 'bin').symlink_to('usr/bin')
    (root / 'lib').symlink_to('usr/lib')
    (root / 'lib64').symlink_to('usr/lib')
    shutil.copy2(binary, root / 'init')
    binaries = ['bash', 'env', 'cat', 'echo', 'printf', 'uname', 'ls', 'mkdir', 'rm', 'cp', 'mv',
                'seq', 'wc', 'sync', 'sleep', 'stty', 'test', 'true', 'false', 'head', 'tail',
                'sort', 'df', 'cairn-bootstrap-check']
    libraries = set()
    for name in binaries:
        source = ROOT / 'sysroot/usr/bin' / name
        shutil.copy2(source, root / 'usr/bin' / name)
        dynamic = subprocess.check_output(['readelf', '-d', str(source)], text=True)
        libraries.update(re.findall(r'\(NEEDED\).*?\[(.*?)\]', dynamic))
    libraries.add('ld-linux-x86-64.so.2')
    done = set()
    while libraries - done:
        name = next(iter(libraries - done))
        source = ROOT / 'sysroot/usr/lib' / name
        shutil.copy2(source.resolve(), root / 'usr/lib' / name)
        dynamic = subprocess.check_output(['readelf', '-d', str(source)], text=True)
        libraries.update(re.findall(r'\(NEEDED\).*?\[(.*?)\]', dynamic))
        done.add(name)
    # Firmware que se pide antes de montar la raíz: gráficos Intel y AMD y la base de
    # regulación del Wi-Fi. El resto se carga desde la raíz (device-service.sh).
    firmware = ROOT / 'sysroot/usr/lib/firmware'
    if not (firmware / 'regulatory.db').is_file() or not all((firmware / gpu).is_dir() for gpu in ('i915', 'amdgpu')):
        raise RuntimeError('Falta el firmware; ejecutar primero make base-packages.')
    for gpu in ('i915', 'amdgpu'):
        shutil.copytree(firmware / gpu, root / 'usr/lib/firmware' / gpu, symlinks=True)
    for name in ('regulatory.db', 'regulatory.db.p7s'):
        shutil.copy2(firmware / name, root / 'usr/lib/firmware' / name)
    (root / 'usr/bin/sh').symlink_to('bash')
    shutil.copy2(ROOT / 'sysroot/etc/os-release', root / 'etc/os-release')
    release = root / 'etc/os-release'
    release.write_text('\n'.join('BUILD_ID=rescue' if line.startswith('BUILD_ID=') else line
                                 for line in release.read_text().splitlines()) + '\n')
    smoke = root / 'etc/cairn-smoke.sh'
    shutil.copy2(ROOT / 'config/cairn-smoke.sh', smoke)
    smoke.write_text(smoke.read_text().replace('@KERNEL_RELEASE@', KERNEL_RELEASE))
    (root / 'etc/passwd').write_text('root:x:0:0:Cairn rescue:/root:/bin/sh\n')
    (root / 'etc/group').write_text('root:x:0:\n')
    (root / 'etc/profile').write_text('export PATH=/usr/bin:/bin\n')
    # Sin secciones de depuración: además de peso, guardan las rutas del equipo que compiló.
    elf = [str(f) for f in root.rglob('*') if f.is_file() and not f.is_symlink() and f.read_bytes()[:4] == b'\x7fELF']
    command([TOOLS / 'bin' / (TARGET + '-strip'), '--strip-debug', *elf], ROOT, 'initramfs-strip')
    archive = WORK / 'initramfs.cpio'
    cpio(root, archive)
    with archive.open('rb') as source, (IMAGES / 'initramfs.cpio.gz').open('wb') as out:
        with gzip.GzipFile(fileobj=out, mode='wb', mtime=0) as compressed:
            shutil.copyfileobj(source, compressed)
    print('Initramfs listo:', (IMAGES / 'initramfs.cpio.gz').stat().st_size, 'bytes', flush=True)


def login():
    """`cairn-login`, `sudo`, `cairn-logd`, `cairn-timesync`, `cairn-timezone`, `cairn-power`, `cairn-wifi`, `cairn-session`, `cairn-services` y `cairn` estáticos en la raíz: leen
    las cuentas, escriben el registro y resuelven nombres sin NSS ni bibliotecas
    de la raíz."""
    # `sudo` sale del mismo crate que el login y comparte su verificación de contraseñas.
    static_programs((('cairn-login', 'cairn-login'), ('cairn-login', 'sudo'), ('cairn-login', 'passwd'),
                     ('cairn-logd', 'cairn-logd'), ('cairn-timesync', 'cairn-timesync'),
                     ('cairn-timezone', 'cairn-timezone'),
                     ('cairn-power', 'cairn-power'), ('cairn-wifi', 'cairn-wifi'),
                     ('cairn-session', 'cairn-session'), ('cairn-services', 'cairn-services'),
                     ('cairn-devsync', 'cairn-devsync'),
                     ('cairn-programs', 'cairn')))


def static_programs(programs, extra=None):
    """Compila cada (crate, programa) sin bibliotecas dinámicas y lo deja en el sysroot."""
    for crate, binary_name in programs:
        command(['cargo', 'rustc', '--release', '--offline', '--locked', '--target',
                 'x86_64-unknown-linux-gnu', '-p', crate, '--bin', binary_name, '--',
                 '-C', 'target-feature=+crt-static'], ROOT, binary_name, extra)
        binary = ROOT / 'build/cargo/x86_64-unknown-linux-gnu/release' / binary_name
        dynamic = subprocess.check_output(['readelf', '-d', str(binary)], text=True)
        program = subprocess.check_output(['readelf', '-l', str(binary)], text=True)
        assert 'NEEDED' not in dynamic and 'INTERP' not in program
        if binary_name == 'cairn-session':
            # Va en /usr/lib/cairn; /usr/bin/cairn-session es un enlace fuera del
            # paquete (ver packages/cairn-desktop/cairn-desktop.install).
            target = ROOT / 'sysroot/usr/lib/cairn/cairn-session'
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(binary, target)
            target.chmod(0o755)
            link = ROOT / 'sysroot/usr/bin/cairn-session'
            link.unlink(missing_ok=True)
            link.symlink_to('/usr/lib/cairn/cairn-session')
            continue
        shutil.copy2(binary, ROOT / 'sysroot/usr/bin' / binary_name)
        (ROOT / 'sysroot/usr/bin' / binary_name).chmod(0o755)
        if binary_name in ('cairn-login', 'cairn-power'):
            # Copia que actualiza cairn-desktop; su script de instalación cambia
            # /usr/bin/cairn-login (o cairn-power), que no es de ningún paquete,
            # por un enlace a ella.
            target = ROOT / 'sysroot/usr/lib/cairn' / binary_name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(binary, target)
            target.chmod(0o755)


def tool(extra=None):
    # Binario estático: el mismo archivo sirve en el anfitrión de pruebas y en el
    # sistema instalado, sin depender de la versión de libc de ninguno de los dos.
    command(['cargo', 'rustc', '--release', '--offline', '--locked', '--target',
             'x86_64-unknown-linux-gnu', '-p', 'cairn-boot', '--',
             '-C', 'target-feature=+crt-static'], ROOT, 'boot-tool', extra)
    binary = ROOT / 'build/cargo/x86_64-unknown-linux-gnu/release/cairn-boot'
    dynamic = subprocess.check_output(['readelf', '-d', str(binary)], text=True)
    program = subprocess.check_output(['readelf', '-l', str(binary)], text=True)
    assert 'NEEDED' not in dynamic and 'INTERP' not in program
    shutil.copy2(binary, IMAGES / 'cairn-boot')
    (IMAGES / 'cairn-boot').chmod(0o755)
    print('Herramienta de arranque lista:', IMAGES / 'cairn-boot', flush=True)


def loader():
    # Módulos con un `modinfo.sh` sin las rutas del equipo que compiló (va dentro
    # del cargador como información de compilación).
    modules = WORK / 'loader-modules'
    if modules.exists():
        shutil.rmtree(modules)
    shutil.copytree(BOOT / 'lib/grub/x86_64-efi', modules)
    info = modules / 'modinfo.sh'
    info.write_text(info.read_text().replace(str(ROOT) + '/', ''))
    command([BOOT / 'bin/grub-mkstandalone', '-O', 'x86_64-efi',
             '-d', modules, '--locales=', '--fonts=',
             # Dentro del núcleo: sin ellos GRUB no sabe de qué partición salió (`cmdpath`).
             '--modules=part_gpt part_msdos',
             '-o', IMAGES / 'BOOTX64.EFI',
             f'boot/grub/grub.cfg={ROOT / "config/boot/loader.cfg"}'], ROOT, 'loader')
    print('Cargador EFI listo:', IMAGES / 'BOOTX64.EFI', flush=True)


def boot_root(mode):
    """Raíz de preparación con los artefactos y la plantilla que lee cairn-boot."""
    root = WORK / ('boot-root-' + mode)
    if root.exists():
        shutil.rmtree(root)
    for name in ('usr/lib/cairn/boot', 'usr/share/cairn/boot', 'etc/cairn'):
        (root / name).mkdir(parents=True)
    artifacts = root / 'usr/lib/cairn/boot'
    shutil.copy2(IMAGES / f'vmlinuz-{KERNEL_RELEASE}', artifacts / 'vmlinuz')
    shutil.copy2(IMAGES / 'initramfs.cpio.gz', artifacts / 'initramfs.cpio.gz')
    (artifacts / 'kernel-release').write_text(KERNEL_RELEASE + '\n')
    shutil.copy2(IMAGES / 'BOOTX64.EFI', artifacts / 'BOOTX64.EFI')
    (artifacts / 'loader-release').write_text(LOADER_RELEASE + '\n')
    shutil.copy2(ROOT / 'config/boot/cairn.cfg.in', root / 'usr/share/cairn/boot/cairn.cfg.in')
    if mode.startswith('base'):
        (root / 'etc/cairn/installed').write_text(f'root_uuid={CONFIG["root"]["uuid"]}\n')
    args = []
    if mode == 'base-test':
        args.append('cairn.selftest=base')
    if mode == 'test':
        args.append('cairn.test=1')
    if mode == 'updates':
        args.append('cairn.selftest=updates')
    if args:
        (root / 'etc/cairn/boot-args').write_text(' '.join(args) + '\n')
    return root


def efi(profile='rescue'):
    if not (IMAGES / 'cairn-boot').exists():
        tool()
    if not (IMAGES / 'BOOTX64.EFI').exists():
        loader()
    for testing in (False, True):
        mode = ('test' if testing else 'rescue') if profile == 'rescue' else ('base-test' if testing else 'base')
        esp = IMAGES / ('efi-' + mode + '.img')
        if esp.exists():
            esp.unlink()
        with esp.open('wb') as stream:
            stream.truncate(64 * 1024**2)
        # UUID estable por banco y distinto entre ellos; el instalador deja que
        # mkfs.fat elija uno aleatorio en el disco real.
        serial_hex = hashlib.sha256(f'cairn-{mode}'.encode()).hexdigest()[:8]
        command(['mkfs.vfat', '-F', '32', '-n', 'CAIRN_EFI', '-i', serial_hex, esp], ROOT, 'efi')
        with esp.open('rb') as stream:
            stream.seek(67)
            serial = int.from_bytes(stream.read(4), 'little')
        fat = f'{serial:08X}'
        directory = WORK / ('efi-' + mode)
        if directory.exists():
            shutil.rmtree(directory)
        directory.mkdir(parents=True)
        root = boot_root(mode)
        # Solo las usa el banco de pruebas (testbed.py), que lee la consola serie.
        args = [IMAGES / 'cairn-boot', 'sync', '--root', root, '--esp', directory,
                '--esp-uuid', f'{fat[:4]}-{fat[4:]}', '--console', 'ttyS0']
        if mode.startswith('base'):
            args += ['--root-uuid', CONFIG['root']['uuid']]
        command(args, ROOT, 'efi')
        for required in ('EFI/BOOT/BOOTX64.EFI', 'EFI/BOOT/cairn.cfg', 'EFI/BOOT/grubenv',
                         f'cairn/kernel-{KERNEL_RELEASE}', f'cairn/initramfs-{KERNEL_RELEASE}'):
            if not (directory / required).is_file():
                raise RuntimeError('La ESP quedó incompleta: ' + required)
        command(['mcopy', '-i', esp, '-s', *sorted(directory.iterdir()), '::/'], ROOT, 'efi')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('action', choices=['tools', 'kernel', 'wifi-testbed-kernel', 'initramfs', 'tool', 'loader', 'efi', 'build'])
    parser.add_argument('--profile', choices=['rescue', 'base'], default='rescue')
    args = parser.parse_args()
    for directory in (WORK, WORK / 'home', WORK / 'logs', WORK / 'sources', DOCS, IMAGES, BOOT):
        directory.mkdir(parents=True, exist_ok=True)
    if shutil.disk_usage(ROOT).free < CONFIG['build']['minimum_host_free_gib'] * 1024**3:
        raise RuntimeError('Espacio libre por debajo del mínimo.')
    actions = {'tools': tools, 'kernel': kernel, 'initramfs': initramfs, 'tool': tool,
               'loader': loader, 'efi': lambda: efi(args.profile)}
    chosen = list(actions.values()) if args.action == 'build' else None
    actions['wifi-testbed-kernel'] = lambda: kernel(radios=True)
    for action in chosen or [actions[args.action]]:
        used = int(subprocess.check_output(['du', '-sk', str(ROOT)], text=True).split()[0])
        if used > CONFIG['build']['workspace_budget_gib'] * 1024**2:
            raise RuntimeError('Se excedió el presupuesto de almacenamiento configurado.')
        action()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
