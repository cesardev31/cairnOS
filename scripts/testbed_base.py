#!/usr/bin/env python3
"""Sesión autenticada y pruebas de la raíz persistente."""
import argparse
import json
import os
import re
from pathlib import Path
import secrets
import tomllib
import selectors
import shutil
import subprocess
import time

from accounts import HASH, hash_password, prepare
from root_image import IMAGE, ROOT, WORK, install_shadow
from testbed import qemu
from platform_tools import run_linux

DOCS = ROOT / 'docs/testbed'
ROOT_UUID = tomllib.loads((ROOT / 'config/resources.toml').read_text())['root']['uuid']


def command(image, testing=False, uefi=False, selftest='base'):
    args = qemu('uefi' if uefi else 'direct', testing if uefi else False, profile='base')
    for index, value in enumerate(args):
        if value.startswith(f'file={ROOT}/images/cairn-test.qcow2,'):
            args[index] = f'file={image},format=raw,if=none,id=rootfs'
            args[index + 1:index + 1] = ['-device', 'virtio-blk-pci,drive=rootfs']
        if 'restrict=on' in value: args[index] = value.replace(',restrict=on', '')
    if not uefi:
        args[args.index('-append') + 1] += f' cairn.rootuuid={ROOT_UUID}' + (f' cairn.selftest={selftest}' if testing else '')
    # La prueba base arranca con el reloj atrasado para demostrar la sincronización NTP.
    late = testing and selftest == 'base'
    args += ['-rtc', 'base=2020-01-01T00:00:00,clock=host' if late else 'base=utc,clock=host']
    return args


def live_command(image):
    """Arranque directo del medio live: raíz de solo lectura con capa en memoria."""
    from build_install_media import live_args
    args = command(image)
    args[args.index('-append') + 1] += ' ' + live_args()
    return args


def boot_test(image, password, stage, uefi=False):
    name = 'persistent-' + stage
    args = command(image, True, uefi)
    process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    selector = selectors.DefaultSelector(); selector.register(process.stdout, selectors.EVENT_READ)
    data = bytearray(); state = 0; pos = 0; started = time.monotonic()
    timeout = False
    try:
        while process.poll() is None:
            if time.monotonic() - started > 100:
                timeout = True; process.kill(); break
            for key, _ in selector.select(timeout=0.2):
                chunk = os.read(key.fileobj.fileno(), 65536)
                if chunk: data.extend(chunk)
            tail = bytes(data[pos:])
            outgoing = None
            if state in (0, 2) and b'login:' in tail:
                outgoing = b'cairn\n'; state += 1
            elif state in (1, 3) and b'Password:' in tail:
                outgoing = (b'wrong-password\n' if state == 1 else password.encode() + b'\n'); state += 1
            elif state == 4 and b'cairn$ ' in tail:
                outgoing = f"sh /usr/libexec/cairn-tests/security-user.sh {stage}; rc=$?; echo CAIRN_USER_RC=$rc\n".encode(); state = 5
            # Las comillas de los marcadores evitan que el eco de la orden cuente como resultado.
            # sudo: un miembro de wheel pasa a root con su contraseña (pedida en /dev/tty).
            elif state == 5 and re.search(rb'CAIRN_USER_RC=\d', tail):
                outgoing = b"sudo -k; sudo id -u > /tmp/sudo-uid; echo CAIRN_SUDO_RC=$?\n"; state = 6
            elif state == 6 and b'[sudo] contrase' in tail:
                outgoing = password.encode() + b'\n'; state = 7
            elif state in (6, 7) and re.search(rb'CAIRN_SUDO_RC=\d', tail):
                outgoing = (b"test \"$(cat /tmp/sudo-uid)\" = 0 && echo CAIRN_SUDO_\"ROOT\"; "
                            b"sudo -n true && echo CAIRN_SUDO_\"CACHED\"; "
                            b"TERM=xterm-256color clear >/dev/null && TERM=xterm-256color tput cols >/dev/null && echo CAIRN_CLEAR_\"OK\"; exit\n"); state = 8
            if outgoing:
                process.stdin.write(outgoing); process.stdin.flush(); pos = len(data)
        process.wait(timeout=5); data.extend(process.stdout.read())
    finally:
        selector.close()
        if process.poll() is None: process.kill(); process.wait()
    # No conservar credenciales ni siquiera si un terminal defectuoso las repite.
    transcript = data.decode(errors='replace').replace(password, '[REDACTED]')
    log_path = WORK / 'testbed-logs' / (name + '.log')
    log_path.parent.mkdir(parents=True, exist_ok=True)
    log_path.write_text(transcript)
    markers = ['CAIRN_PRIVILEGED_OK', 'Login incorrect', 'CAIRN_USER_SECURITY_OK', 'CAIRN_USER_RC=0',
               'CAIRN_LOOPBACK_OK', 'CAIRN_DNS_RESOLUTION_OK', 'CAIRN_NTP_SYNC_OK', 'CAIRN_TCP_CONNECT_OK',
               'CAIRN_ROOT_READONLY', 'CAIRN_POWEROFF', 'CAIRN_SUDO_RC=0', 'CAIRN_SUDO_ROOT',
               'CAIRN_SUDO_CACHED', 'CAIRN_CLEAR_OK']
    if stage == 'verify':
        # El registro del sistema conserva el mensaje del usuario del arranque anterior.
        markers.append('CAIRN_USER_LOG_PERSISTED')
    missing = [m for m in markers if m not in transcript]
    failures = [m for m in ['CAIRN_INIT_FAILED', 'CAIRN_ROOT_REMOUNT_FAILED', 'Kernel panic', 'CAIRN_SERVICE_DISABLED'] if m in transcript]
    passed = not missing and not failures and not timeout and process.returncode == 0
    report = {'passed': passed, 'stage': stage, 'uefi': uefi, 'command': args,
              'returncode': process.returncode,
              'timeout': timeout, 'missing': missing, 'failures': failures,
              'checks': {'dns_resolution_as_user': 'CAIRN_DNS_RESOLUTION_OK' in transcript,
                         'clock_sync_visible_to_user': 'CAIRN_NTP_SYNC_OK' in transcript,
                         'loopback_as_user': 'CAIRN_LOOPBACK_OK' in transcript,
                         'tcp_connection_as_user': 'CAIRN_TCP_CONNECT_OK' in transcript,
                         'sudo_as_wheel_member': 'CAIRN_SUDO_ROOT' in transcript,
                         'sudo_grace_period': 'CAIRN_SUDO_CACHED' in transcript,
                         'clear_and_tput': 'CAIRN_CLEAR_OK' in transcript},
              'seconds': round(time.monotonic() - started, 2)}
    (DOCS / (name + '.json')).write_text(json.dumps(report, indent=2) + '\n')
    print(transcript[-5000:], flush=True)
    if not passed: raise RuntimeError('Falló ' + name + '; consulta ' + str(DOCS / (name + '.json')))


def test():
    prepare(); DOCS.mkdir(exist_ok=True)
    image = WORK / 'test-root.ext4'
    if image.exists(): image.unlink()
    run_linux(['cp', '--reflink=auto', '--sparse=always', str(IMAGE), str(image)], check=True)
    image.chmod(0o600)
    password = secrets.token_urlsafe(24)
    install_shadow(image, hash_password(password))
    network = WORK / 'network-check'
    run_linux([str(ROOT / 'build/toolchain/bin/x86_64-cairn-linux-gnu-gcc'),
               f'--sysroot={ROOT / "sysroot"}', '-O2', '-g0',
               '-Wl,-z,relro,-z,now', str(ROOT / 'tests/network-connect.c'), '-o', str(network)], check=True)
    run_linux(['debugfs', '-w', '-R', f'write {network} /usr/bin/network-check', str(image)],
              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    commands = WORK / 'selftest.debugfs'
    lines = ['mkdir /usr/libexec/cairn-tests']
    for source in sorted((ROOT / 'tests/guest').glob('*.sh')):
        destination = '/usr/libexec/cairn-tests/' + source.name
        lines += [f'write {source} {destination}', f'set_inode_field {destination} uid 0',
                  f'set_inode_field {destination} gid 0', f'set_inode_field {destination} mode 0100755']
    commands.write_text('\n'.join(lines) + '\n')
    run_linux(['debugfs', '-w', '-f', str(commands), str(image)],
              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    boot_test(image, password, 'seed')
    boot_test(image, password, 'verify', uefi=True)
    result = run_linux(['e2fsck', '-fn', str(image)], capture_output=True, text=True)
    (DOCS / 'filesystem-check.txt').write_text(result.stdout + result.stderr)
    if result.returncode: raise RuntimeError('El sistema de archivos no pasó la comprobación offline.')
    print('Autenticación, permisos, persistencia y sistema de archivos: correctos.')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('action', choices=['test', 'run'])
    parser.add_argument('--uefi', action='store_true')
    args = parser.parse_args()
    if not IMAGE.exists(): raise RuntimeError('Primero ejecutar make root-image.')
    if args.action == 'test': test()
    else:
        if not HASH.exists():
            from accounts import configure
            configure()
        subprocess.run(command(IMAGE, uefi=args.uefi), check=True)


if __name__ == '__main__':
    try: main()
    except (RuntimeError, subprocess.CalledProcessError) as error: raise SystemExit(str(error))
