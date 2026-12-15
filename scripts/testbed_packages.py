#!/usr/bin/env python3
"""Banco de pruebas de pacman sobre la raíz persistente.

Prepara repositorios [cairn] de prueba firmados con la clave del repositorio,
los copia a una copia de `images/cairn-root.ext4` y arranca con
`cairn.selftest=packages`: init ejecuta `tests/guest/packages-root.sh` como
root (instalar, actualizar, rechazar una actualización rota, volver atrás y
eliminar) y después el usuario comprueba que no puede instalar. Evidencia en
`docs/packages/`.
"""
import json
import os
from pathlib import Path
import secrets
import selectors
import shutil
import subprocess
import time

import package_repo as repo
from accounts import hash_password, prepare
from platform_tools import run_linux
from root_image import IMAGE, WORK, install_shadow
from testbed_base import command

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/packages'
STAGES = repo.WORK / 'test-repos'
FOREIGN = repo.WORK / 'test-foreign-key'
RECIPE = ROOT / 'tests/packages/cairn-prueba'
MARKERS = ['CAIRN_PKG_BASE_OK', 'CAIRN_PKG_KEYRING_TOOL_OK', 'CAIRN_PKG_INSTALL_OK', 'CAIRN_PKG_UPDATE_OK',
           'CAIRN_PKG_BAD_SIGNATURE_REJECTED', 'CAIRN_PKG_CONFLICT_REJECTED',
           'CAIRN_PKG_FOREIGN_DATABASE_REJECTED', 'CAIRN_PKG_ROLLBACK_OK', 'CAIRN_PKG_REMOVE_OK',
           'CAIRN_PACKAGES_ROOT_OK', 'CAIRN_PKG_USER_DENIED', 'CAIRN_USER_RC=0']
FAILURES = ['CAIRN_INIT_FAILED', 'CAIRN_PRIVILEGED_CHECK_FAILED', 'Kernel panic',
            'CAIRN_SERVICE_DISABLED']


def stage_repos():
    """Un repositorio por etapa, cada uno con su base de datos firmada."""
    if STAGES.exists():
        shutil.rmtree(STAGES)
    built = STAGES / 'paquetes'
    packages = {}
    for version, extra in (('1.0', {}), ('1.1', {}), ('1.2', {}), ('1.3', {'CAIRN_PRUEBA_CONFLICTO': '1'})):
        packages[version] = repo.makepkg(RECIPE, built / version,
                                         extra_env={'CAIRN_PRUEBA_VERSION': version, **extra})[0]
    # 1.2: la firma no corresponde al contenido, como un paquete alterado después de
    # firmarlo (la de 1.1, de la clave de confianza).
    signature = packages['1.2'].with_name(packages['1.2'].name + '.sig')
    shutil.copy2(packages['1.1'].with_name(packages['1.1'].name + '.sig'), signature)
    foreign = repo.signing_key(FOREIGN, 'Clave ajena de prueba')
    plan = {'inicial': ('1.0', None), 'actualizada': ('1.1', None), 'firma-rota': ('1.2', None),
            'conflicto': ('1.3', None), 'base-ajena': ('1.1', foreign)}
    for stage, (version, key) in plan.items():
        directory = STAGES / stage / repo.REPO_NAME / 'os' / repo.ARCH
        directory.mkdir(parents=True)
        package = packages[version]
        for path in (package, package.with_name(package.name + '.sig')):
            shutil.copy2(path, directory / path.name)
        if key:
            repo.repo_add(directory, [directory / package.name], home=FOREIGN, fingerprint=key)
        else:
            repo.repo_add(directory, [directory / package.name])
    return plan


def inject(image):
    """Scripts de prueba y repositorios dentro de la copia de la imagen (debugfs)."""
    lines = ['mkdir /usr/libexec/cairn-tests', 'mkdir /srv', 'mkdir /srv/cairn-pruebas']
    for source in sorted((ROOT / 'tests/guest').glob('packages-*.sh')):
        destination = '/usr/libexec/cairn-tests/' + source.name
        lines += [f'write {source} {destination}', f'set_inode_field {destination} uid 0',
                  f'set_inode_field {destination} gid 0', f'set_inode_field {destination} mode 0100755']
    for path in sorted(STAGES.rglob('*')):
        relative = path.relative_to(STAGES)
        if relative.parts[0] == 'paquetes':
            continue
        destination = '/srv/cairn-pruebas/' + str(relative)
        if path.is_dir():
            lines += [f'mkdir {destination}', f'set_inode_field {destination} mode 040755']
        else:
            # Los enlaces de repo-add (cairn.db → cairn.db.tar.gz) se copian como archivos.
            lines += [f'write {path} {destination}', f'set_inode_field {destination} mode 0100644']
        lines += [f'set_inode_field {destination} uid 0', f'set_inode_field {destination} gid 0']
    commands = WORK / 'packages-test.debugfs'
    commands.write_text('\n'.join(lines) + '\n')
    run_linux(['debugfs', '-w', '-f', str(commands), str(image)],
              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)


def boot(image, password):
    args = command(image, True, selftest='packages')
    process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    selector = selectors.DefaultSelector()
    selector.register(process.stdout, selectors.EVENT_READ)
    data, state, pos, started, timeout = bytearray(), 0, 0, time.monotonic(), False
    try:
        while process.poll() is None:
            if time.monotonic() - started > 240:
                timeout = True
                process.kill()
                break
            for key, _ in selector.select(timeout=0.2):
                chunk = os.read(key.fileobj.fileno(), 65536)
                if chunk:
                    data.extend(chunk)
            tail = bytes(data[pos:])
            outgoing = None
            if state == 0 and b'login:' in tail:
                outgoing, state = b'cairn\n', 1
            elif state == 1 and b'Password:' in tail:
                outgoing, state = password.encode() + b'\n', 2
            elif state == 2 and b'cairn$ ' in tail:
                outgoing, state = (b'sh /usr/libexec/cairn-tests/packages-user.sh; '
                                   b'echo CAIRN_USER_RC=$?; exit\n'), 3
            if outgoing:
                process.stdin.write(outgoing)
                process.stdin.flush()
                pos = len(data)
        process.wait(timeout=5)
        data.extend(process.stdout.read())
    finally:
        selector.close()
        if process.poll() is None:
            process.kill()
            process.wait()
    transcript = data.decode(errors='replace').replace(password, '[REDACTED]')
    return args, process.returncode, timeout, transcript, round(time.monotonic() - started, 2)


def test():
    if not IMAGE.exists():
        raise RuntimeError('Falta la imagen; ejecuta `make base-system`')
    prepare()
    DOCS.mkdir(parents=True, exist_ok=True)
    plan = stage_repos()
    image = WORK / 'packages-test.ext4'
    image.unlink(missing_ok=True)
    run_linux(['cp', '--reflink=auto', '--sparse=always', str(IMAGE), str(image)], check=True)
    image.chmod(0o600)
    password = secrets.token_urlsafe(24)
    install_shadow(image, hash_password(password))
    inject(image)
    args, returncode, timeout, transcript, seconds = boot(image, password)
    (DOCS / 'testbed.log').write_text(transcript)
    fsck = run_linux(['e2fsck', '-fn', str(image)], capture_output=True, text=True)
    missing = [m for m in MARKERS if m not in transcript]
    failures = [m for m in FAILURES if m in transcript]
    checks = {
        'base_package_registered': 'CAIRN_PKG_BASE_OK' in transcript,
        'keyring_tool_available': 'CAIRN_PKG_KEYRING_TOOL_OK' in transcript,
        'install_from_signed_repo': 'CAIRN_PKG_INSTALL_OK' in transcript,
        'update': 'CAIRN_PKG_UPDATE_OK' in transcript,
        'tampered_package_rejected_without_changes': 'CAIRN_PKG_BAD_SIGNATURE_REJECTED' in transcript,
        'conflicting_update_rejected_without_changes': 'CAIRN_PKG_CONFLICT_REJECTED' in transcript,
        'foreign_database_signature_rejected': 'CAIRN_PKG_FOREIGN_DATABASE_REJECTED' in transcript,
        'rollback_from_cache': 'CAIRN_PKG_ROLLBACK_OK' in transcript,
        'remove': 'CAIRN_PKG_REMOVE_OK' in transcript,
        'user_cannot_install': 'CAIRN_PKG_USER_DENIED' in transcript,
        # La base local la escriben las mismas versiones de pacman y libalpm que la
        # leen: una clave desconocida delata un enlace con otra copia del anfitrión.
        'database_keys_known': 'unknown key' not in transcript,
        'clean_poweroff': 'CAIRN_POWEROFF' in transcript,
        'filesystem_clean': fsck.returncode == 0,
    }
    passed = not missing and not failures and not timeout and returncode == 0 and all(checks.values())
    report = {
        'passed': passed,
        'command': args,
        'returncode': returncode,
        'timeout': timeout,
        'seconds': seconds,
        'signing_key': repo.signing_key(),
        'foreign_key': repo.signing_key(FOREIGN, 'Clave ajena de prueba'),
        'stages': {stage: {'cairn-prueba': version, 'database_signed_by_foreign_key': bool(key)}
                   for stage, (version, key) in plan.items()},
        'missing': missing,
        'failures': failures,
        'checks': checks,
    }
    (DOCS / 'testbed.json').write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n')
    print(transcript[-6000:], flush=True)
    if not passed:
        raise RuntimeError('Falló la prueba de pacman; consulta ' + str(DOCS / 'testbed.json'))
    print('pacman: instalar, actualizar, rechazar, revertir y eliminar: correcto.')


if __name__ == '__main__':
    try:
        test()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
