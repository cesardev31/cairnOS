#!/usr/bin/env python3
"""Actualización de kernel con initramfs roto y vuelta atrás desde GRUB.

El escenario usa la imagen de raíz persistente y una ESP de prueba:

1. Arranque normal con `cairn.selftest=updates`: instala desde un repositorio
   firmado una versión de `cairn-kernel` cuyo initramfs es gzip válido pero no
   llega a los servicios. El hook de pacman sincroniza la ESP.
2. Dos arranques fallidos: GRUB intenta `current` dos veces y pasa a `previous`.
3. El cuarto arranque usa la versión anterior; `cairn-boot mark-good` deja el
   estado en `stable` y el selftest comprueba que la recuperación ocurrió.

Cada arranque fallido termina matando la VM, igual que un corte de corriente:
la prueba demuestra que el estado de GRUB avanza antes de cargar el núcleo.
"""
import gzip
import hashlib
import json
import os
from pathlib import Path
import secrets
import selectors
import shutil
import subprocess
import time
import tomllib

import build_boot
import package_repo as repo
from accounts import hash_password, prepare
from root_image import IMAGE, install_shadow
from testbed import qemu_binary, qemu_host

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/updates'
DOCS = ROOT / 'docs/updates'
CONFIG = tomllib.loads((ROOT / 'config/resources.toml').read_text())
ROOT_UUID = CONFIG['root']['uuid']
OLD = CONFIG['boot']['kernel_release']
NEW_PACKAGE = '7.4.0'
NEW = f'{NEW_PACKAGE}-cairn'
RECIPE = ROOT / 'tests/packages/cairn-kernel-broken'
ENV_SIGNATURE = b'# GRUB Environment Block\n'
MARKERS = ['CAIRN_UPDATES_BOOT', 'CAIRN_UPDATES_INSTALLED', 'CAIRN_UPDATES_FALLBACK_OK',
           'CAIRN_POWEROFF']
FAILURES = ['CAIRN_INIT_FAILED', 'CAIRN_PRIVILEGED_CHECK_FAILED', 'Kernel panic',
            'CAIRN_SERVICE_DISABLED']


def run(arguments, **kwargs):
    return subprocess.run(list(map(str, arguments)), check=True, **kwargs)


def broken_initramfs():
    tree = WORK / 'broken-rootfs'
    if tree.exists():
        shutil.rmtree(tree)
    shutil.copytree(ROOT / 'build/boot/rootfs', tree, symlinks=True)
    init = tree / 'init'
    init.unlink()
    init.write_text('#!/usr/bin/bash\n'
                    'echo CAIRN_BROKEN_INIT\n'
                    'while :; do /usr/bin/sleep 3600; done\n')
    init.chmod(0o755)
    archive = WORK / 'broken-initramfs.cpio'
    build_boot.cpio(tree, archive)
    output = WORK / 'broken-initramfs.cpio.gz'
    with archive.open('rb') as source, output.open('wb') as stream:
        with gzip.GzipFile(fileobj=stream, mode='wb', mtime=0) as compressed:
            shutil.copyfileobj(source, compressed)
    return output


def test_repository(initramfs):
    stage = WORK / 'package'
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True)
    shutil.copy2(ROOT / f'images/vmlinuz-{OLD}', stage / 'vmlinuz')
    shutil.copy2(initramfs, stage / 'initramfs.cpio.gz')
    (stage / 'kernel-release').write_text(NEW + '\n')
    built = WORK / 'package-build'
    if built.exists():
        shutil.rmtree(built)
    packages = repo.makepkg(RECIPE, built, extra_env={'CAIRN_KERNEL_VERSION': NEW_PACKAGE},
                            files=sorted(stage.iterdir()))
    package = packages[-1]
    directory = WORK / 'repo' / repo.REPO_NAME / 'os' / repo.ARCH
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    for path in (package, package.with_name(package.name + '.sig')):
        shutil.copy2(path, directory / path.name)
    repo.repo_add(directory, [directory / package.name])
    return directory


def inject(image, repository):
    work = WORK / 'root'
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True)
    boot_args = work / 'boot-args'
    boot_args.write_text('cairn.selftest=updates\n')
    # Lo escribe el instalador; sin él `cairn-boot sync` no toca la ESP.
    installed = work / 'installed'
    installed.write_text(f'root_uuid={ROOT_UUID}\n')
    lines = ['mkdir /usr/libexec/cairn-tests', 'mkdir /srv', 'mkdir /srv/cairn-updates',
             'mkdir /srv/cairn-updates/repo']
    script = ROOT / 'tests/guest/updates-root.sh'
    lines += [f'write {script} /usr/libexec/cairn-tests/updates-root.sh',
              'set_inode_field /usr/libexec/cairn-tests/updates-root.sh uid 0',
              'set_inode_field /usr/libexec/cairn-tests/updates-root.sh gid 0',
              'set_inode_field /usr/libexec/cairn-tests/updates-root.sh mode 0100755',
              f'write {boot_args} /etc/cairn/boot-args',
              'set_inode_field /etc/cairn/boot-args uid 0',
              'set_inode_field /etc/cairn/boot-args gid 0',
              'set_inode_field /etc/cairn/boot-args mode 0100644',
              f'write {installed} /etc/cairn/installed',
              'set_inode_field /etc/cairn/installed uid 0',
              'set_inode_field /etc/cairn/installed gid 0',
              'set_inode_field /etc/cairn/installed mode 0100644']
    base = WORK / 'repo'
    for path in sorted(base.rglob('*')):
        relative = path.relative_to(base)
        destination = '/srv/cairn-updates/repo/' + str(relative)
        if path.is_dir():
            lines += [f'mkdir {destination}', f'set_inode_field {destination} mode 040755']
        else:
            lines.append(f'write {path} {destination}')
            lines.append(f'set_inode_field {destination} mode 0100644')
        lines += [f'set_inode_field {destination} uid 0', f'set_inode_field {destination} gid 0']
    commands = WORK / 'debugfs'
    commands.write_text('\n'.join(lines) + '\n')
    run(['debugfs', '-w', '-f', str(commands), str(image)], stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL)


def prepare_image(repository):
    prepare()
    image = WORK / 'updates-root.ext4'
    image.unlink(missing_ok=True)
    run(['cp', '--reflink=auto', '--sparse=always', str(IMAGE), str(image)])
    image.chmod(0o600)
    password = secrets.token_urlsafe(24)
    install_shadow(image, hash_password(password))
    inject(image, repository)
    return image, password


def build_esp():
    esp = WORK / 'updates-esp.img'
    esp.unlink(missing_ok=True)
    with esp.open('wb') as stream:
        stream.truncate(64 * 1024**2)
    serial_hex = hashlib.sha256(b'cairn-updates-testbed').hexdigest()[:8]
    run(['mkfs.vfat', '-F', '32', '-n', 'CAIRN_EFI', '-i', serial_hex, esp])
    with esp.open('rb') as stream:
        stream.seek(67)
        serial = int.from_bytes(stream.read(4), 'little')
    fat = f'{serial:08X}'
    directory = WORK / 'esp'
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    tree = build_boot.boot_root('updates')
    run([ROOT / 'images/cairn-boot', 'sync', '--root', tree, '--esp', directory,
         '--root-uuid', ROOT_UUID, '--esp-uuid', f'{fat[:4]}-{fat[4:]}', '--console', 'ttyS0'])
    run(['mcopy', '-i', esp, '-s', *sorted(directory.iterdir()), '::/'])
    return esp


def read_env(image):
    data = subprocess.check_output(['mtype', '-i', str(image), '::/EFI/BOOT/grubenv'])
    if not data.startswith(ENV_SIGNATURE):
        raise RuntimeError('La ESP no contiene un bloque de entorno de GRUB')
    values = {}
    for line in data[len(ENV_SIGNATURE):].split(b'\n'):
        if not line or line.startswith(b'#'):
            break
        name, _, value = line.partition(b'=')
        values[name.decode()] = value.decode()
    return values


def qemu(esp, image, variables):
    accelerator, cpu, code, source = qemu_host()
    if not variables.exists():
        shutil.copy2(source, variables)
    return [qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accelerator}',
            '-cpu', cpu, '-m', '4096', '-smp', '4', '-display', 'none', '-serial', 'stdio',
            '-monitor', 'none', '-no-reboot',
            '-drive', f'if=pflash,format=raw,readonly=on,file={code}',
            '-drive', f'if=pflash,format=raw,file={variables}',
            '-drive', f'file={esp},format=raw,if=none,id=efi,cache=writethrough',
            '-device', 'virtio-blk-pci,drive=efi,bootindex=1',
            '-drive', f'file={image},format=raw,if=none,id=rootfs',
            '-device', 'virtio-blk-pci,drive=rootfs,bootindex=2',
            '-device', 'virtio-rng-pci', '-netdev', 'user,id=net0,restrict=on',
            '-device', 'virtio-net-pci,netdev=net0']


def transcript_run(arguments, password, fallback, timeout=300):
    process = subprocess.Popen(arguments, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT)
    selector = selectors.DefaultSelector()
    selector.register(process.stdout, selectors.EVENT_READ)
    data = bytearray()
    state = 0
    position = 0
    started = time.monotonic()
    ended = False
    try:
        while process.poll() is None:
            if time.monotonic() - started > timeout:
                process.kill()
                break
            for key, _ in selector.select(timeout=0.2):
                chunk = os.read(key.fileobj.fileno(), 65536)
                if chunk:
                    data.extend(chunk)
            tail = bytes(data[position:])
            outgoing = None
            if state == 0 and b'login:' in tail:
                outgoing, state = b'cairn\n', 1
            elif state == 1 and b'Password:' in tail:
                outgoing, state = password.encode() + b'\n', 2
            elif state == 2 and b'cairn$ ' in tail:
                outgoing, state = b'exit\n', 3
            if outgoing:
                process.stdin.write(outgoing)
                process.stdin.flush()
                position = len(data)
            if fallback and b'CAIRN_BROKEN_INIT' in data:
                # Un arranque roto no llega a los servicios: se corta la corriente.
                ended = True
                process.kill()
                break
            if b'CAIRN_INIT_FAILED' in data:
                ended = True
                break
            if state == 3 and b'CAIRN_POWEROFF' in data:
                ended = True
                break
        process.wait(timeout=10)
        data.extend(process.stdout.read())
    finally:
        selector.close()
        if process.poll() is None:
            process.kill()
            process.wait()
    transcript = data.decode(errors='replace').replace(password, '[REDACTED]')
    return process.returncode, transcript, ended, round(time.monotonic() - started, 2)


def test():
    if not IMAGE.exists():
        raise RuntimeError('Falta la imagen; ejecuta `make base-system`')
    for name in ('cairn-boot', 'BOOTX64.EFI'):
        if not (ROOT / 'images' / name).exists():
            raise RuntimeError(f'Falta images/{name}; ejecuta `make boot-tool loader`')
    if not (ROOT / 'build/boot/rootfs/init').exists():
        raise RuntimeError('Falta el initramfs de rescate; ejecuta `make initramfs`')
    WORK.mkdir(parents=True, exist_ok=True)
    DOCS.mkdir(parents=True, exist_ok=True)
    initramfs = broken_initramfs()
    repository = test_repository(initramfs)
    image, password = prepare_image(repository)
    esp = build_esp()
    variables = WORK / 'OVMF-updates.fd'
    variables.unlink(missing_ok=True)
    boots = []
    logs = []

    def boot(phase, fallback=False):
        before = read_env(esp)
        arguments = qemu(esp, image, variables)
        returncode, transcript, ended, seconds = transcript_run(
            arguments, password, fallback)
        after = read_env(esp)
        logs.append(f'===== {phase} =====\n{transcript}\n')
        record = {'phase': phase, 'command': arguments, 'before': before, 'after': after,
                  'returncode': returncode, 'ended': ended, 'seconds': seconds,
                  'markers': [m for m in MARKERS + ['CAIRN_BROKEN_INIT'] if m in transcript],
                  'failures': [m for m in FAILURES if m in transcript]}
        boots.append(record)
        return record, transcript

    first, first_text = boot('instalacion')
    failed_one, _ = boot('intento-1', fallback=True)
    failed_two, _ = boot('intento-2', fallback=True)
    fallback, fallback_text = boot('vuelta-atras')

    checks = {
        'update_installed': 'CAIRN_UPDATES_INSTALLED' in first_text,
        'esp_points_to_new': first['after'].get('cairn_current') == NEW,
        'esp_keeps_previous': first['after'].get('cairn_previous') == OLD,
        'first_failed_boot_ran_new': 'CAIRN_BROKEN_INIT' in ''.join(
            log for log in logs if 'intento-1' in log),
        'second_failed_boot_ran_new': 'CAIRN_BROKEN_INIT' in ''.join(
            log for log in logs if 'intento-2' in log),
        'state_advanced_to_second': failed_one['after'].get('cairn_state') == 'second',
        'state_advanced_to_previous': failed_two['after'].get('cairn_state') == 'previous',
        'fallback_used_previous': 'CAIRN_UPDATES_FALLBACK_OK' in fallback_text,
        'fallback_state_stable': fallback['after'].get('cairn_state') == 'stable',
        'fallback_good_previous': fallback['after'].get('cairn_good') == OLD,
        'clean_shutdown': 'CAIRN_POWEROFF' in fallback_text and fallback['returncode'] == 0,
    }
    # Cada marcador se busca en el arranque donde debe aparecer.
    missing = [marker for marker in MARKERS if marker not in first_text + fallback_text]
    failures = [marker for marker in FAILURES if marker in first_text + fallback_text]
    passed = all(checks.values()) and not failures and not missing
    report = {
        'passed': passed,
        'kernel_previous': OLD,
        'kernel_broken': NEW,
        'root_uuid': ROOT_UUID,
        'esp_uuid': read_env(esp).get('cairn_esp_uuid'),
        'broken_initramfs_sha256': hashlib.sha256(initramfs.read_bytes()).hexdigest(),
        'boots': boots,
        'checks': checks,
        'missing_in_fallback': missing,
        'failures': failures,
        'repository': str(repository),
    }
    (DOCS / 'testbed.json').write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n')
    (DOCS / 'testbed.log').write_text(''.join(logs))
    print(fallback_text[-5000:], flush=True)
    if not passed:
        raise RuntimeError('Falló la prueba de actualizaciones; consulta ' + str(DOCS / 'testbed.json'))
    print('Actualización rota, dos arranques fallidos y vuelta atrás: correcto.')


if __name__ == '__main__':
    try:
        test()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
