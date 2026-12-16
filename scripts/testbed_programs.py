#!/usr/bin/env python3
"""Prueba `cairn`, el gestor de programas, en una copia de la raíz y con internet.

Una cuenta normal instala programas de Nixpkgs, los usa, deshace y limpia; al
final los archivos del sistema tienen que ser los mismos.
"""
import json
import os
import re
import secrets
import selectors
import subprocess
import time

from accounts import hash_password, prepare
from platform_tools import run_linux
from root_image import IMAGE, ROOT, WORK, install_shadow
from testbed_base import command

DOCS = ROOT / 'docs/programs'
MARKERS = tuple('CAIRN_PROGRAMS_' + name for name in (
    'INSTALL_OK', 'GIT_OK', 'MORE_OK', 'ROLLBACK_OK', 'CLEAN_OK', 'SYSTEM_UNTOUCHED', 'RC=0'))


def boot(image, password):
    args = command(image)
    process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    selector = selectors.DefaultSelector()
    selector.register(process.stdout, selectors.EVENT_READ)
    # Cada paso espera un texto y contesta. Las comillas de los marcadores evitan
    # que el eco de la orden cuente como resultado.
    steps = [(rb'login:', 'cairn'), (rb'Password:', password),
             (rb'cairn\$ ', 'until test -f /run/network.ready; do sleep 1; done; sudo -v; echo CAIRN_AUTH_"DONE"'),
             (rb'\[sudo\] contrase', password),
             (rb'CAIRN_AUTH_DONE', 'sh /usr/libexec/cairn-tests/programs-user.sh; '
                                   'echo CAIRN_PROGRAMS_RC=$?; sync; echo CAIRN_"SYNCED"'),
             (rb'CAIRN_SYNCED', None)]
    data, pos, started, finished = bytearray(), 0, time.monotonic(), False
    try:
        while process.poll() is None and not finished and time.monotonic() - started < 480:
            for key, _ in selector.select(timeout=0.2):
                data.extend(os.read(key.fileobj.fileno(), 65536))
            if re.search(steps[0][0], bytes(data[pos:])):
                answer = steps.pop(0)[1]
                if answer is None:
                    finished = True
                else:
                    process.stdin.write(answer.encode() + b'\n')
                    process.stdin.flush()
                    pos = len(data)
    finally:
        selector.close()
        process.kill()
        data.extend(process.communicate()[0] or b'')
    transcript = data.decode(errors='replace').replace(password, '[REDACTED]')
    return args, finished, transcript, round(time.monotonic() - started, 2)


def test():
    if not IMAGE.exists():
        raise RuntimeError('Falta la imagen; ejecuta `make base-system`')
    prepare()
    DOCS.mkdir(parents=True, exist_ok=True)
    image = WORK / 'programs-test.ext4'
    image.unlink(missing_ok=True)
    run_linux(['cp', '--reflink=auto', '--sparse=always', str(IMAGE), str(image)], check=True)
    image.chmod(0o600)
    password = secrets.token_urlsafe(24)
    install_shadow(image, hash_password(password))
    script = '/usr/libexec/cairn-tests/programs-user.sh'
    commands = WORK / 'programs-test.debugfs'
    commands.write_text('mkdir /usr/libexec/cairn-tests\n'
                        f'write {ROOT}/tests/guest/programs-user.sh {script}\n'
                        f'set_inode_field {script} uid 0\nset_inode_field {script} gid 0\n'
                        f'set_inode_field {script} mode 0100755\n')
    run_linux(['debugfs', '-w', '-f', str(commands), str(image)],
              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    args, finished, transcript, seconds = boot(image, password)
    image.unlink()
    (DOCS / 'testbed.log').write_text(transcript)
    missing = [marker for marker in MARKERS if marker not in transcript]
    passed = finished and not missing
    (DOCS / 'testbed.json').write_text(json.dumps({
        'passed': passed, 'finished': finished, 'seconds': seconds, 'missing': missing,
        'command': args}, indent=2, ensure_ascii=False) + '\n')
    print(transcript[-7000:], flush=True)
    if not passed:
        raise RuntimeError(f'Falló la prueba de programas; consulta {DOCS}/testbed.json')
    print('cairn: instalar, usar, deshacer y limpiar: correcto.')


if __name__ == '__main__':
    try:
        test()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
