#!/usr/bin/env python3
"""OpenSSH desde fuentes verificadas; cliente base y servidor opcional."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile

import build_graphics as graphics
from bootstrap import TARGET, target_env

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/ssh'
WORK = ROOT / 'build/ssh'
PACKAGES = json.loads((ROOT / 'config/ssh-sources.json').read_text())
CLIENT = ('ssh', 'scp', 'sftp', 'ssh-keygen', 'ssh-keyscan', 'ssh-agent', 'ssh-add')
HELPERS = ('ssh-pkcs11-helper', 'ssh-sk-helper')
SERVER = ('sshd', 'sshd-session', 'sshd-auth', 'sftp-server')


def paths(server=False):
    if server:
        return ['usr/sbin/sshd', *['usr/lib/openssh/' + n for n in SERVER[1:]],
                'etc/ssh/sshd_config', 'etc/cairn/ssh-service.sh',
                'usr/share/licenses/cairn-ssh-server/LICENCE']
    return ['usr/bin/' + n for n in CLIENT] + ['usr/lib/openssh/' + n for n in HELPERS] + ['etc/ssh/ssh_config', 'usr/share/licenses/cairn-ssh/LICENCE']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=('sources', 'packages'))
    args = parser.parse_args()
    for directory in (WORK / 'logs', WORK / 'home', DOCS, graphics.DOWNLOADS):
        directory.mkdir(parents=True, exist_ok=True)
    graphics.WORK, graphics.DOCS, graphics.PACKAGES = WORK, DOCS, PACKAGES
    if args.action == 'sources':
        graphics.sources(verify_gpg=False)
        return
    p = PACKAGES[0]
    archive = graphics.DOWNLOADS / p['archive']
    for algorithm in ('sha256', 'sha512'):
        if hashlib.file_digest(archive.open('rb'), algorithm).hexdigest() != p[algorithm]:
            raise RuntimeError('Fuente alterada: ' + algorithm)
    if not (DOCS / 'sources.lock.json').exists():
        raise RuntimeError('Ejecuta primero build_ssh.py sources')
    source = WORK / ('openssh-' + p['version'])
    if not source.exists():
        with tarfile.open(archive) as tar:
            tar.extractall(WORK, filter='data')
    build = WORK / 'objects'
    build.mkdir(exist_ok=True)
    env = target_env()
    env['PATH'] = str(ROOT / 'build/toolchain/bin') + ':' + os.environ['PATH']
    env['HOME'] = str(WORK / 'home')
    # Fuera del contenedor el compilador cruzado necesita librerías del anfitrión
    # (libisl de build/host-libs); se respetan si vienen en el entorno.
    if os.environ.get('LD_LIBRARY_PATH'):
        env['LD_LIBRARY_PATH'] = os.environ['LD_LIBRARY_PATH']
    graphics.run([source / 'configure', '--prefix=/usr', '--sysconfdir=/etc/ssh',
                  '--libexecdir=/usr/lib/openssh', '--with-privsep-user=sshd',
                  '--with-privsep-path=/var/empty/sshd', '--without-pam',
                  '--without-kerberos5', '--without-selinux', '--without-libedit', '--without-rpath',
                  '--without-zlib', '--with-default-path=/usr/bin:/bin',
                  '--with-ssl-dir=' + str(graphics.SYSROOT / 'usr'),
                  '--host=' + TARGET, '--build=x86_64-pc-linux-gnu'], build, 'openssh', env)
    graphics.run(['make', '-j4'], build, 'openssh', env)
    # No ejecutar make install: generaría claves del equipo de compilación.
    for program in (*CLIENT, *HELPERS, *SERVER):
        relative = ('usr/bin/' if program in CLIENT else 'usr/sbin/' if program == 'sshd' else 'usr/lib/openssh/') + program
        dest = graphics.SYSROOT / relative
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(build / program, dest)
        graphics.run([ROOT / 'build/toolchain/bin' / (TARGET + '-strip'), '--strip-unneeded', dest], build, 'openssh', env)
    for server in (False, True):
        package = 'cairn-ssh-server' if server else 'cairn-ssh'
        dest = graphics.SYSROOT / 'usr/share/licenses' / package / 'LICENCE'
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source / 'LICENCE', dest)
    for name in ('ssh_config', 'sshd_config'):
        dest = graphics.SYSROOT / 'etc/ssh' / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / 'config/ssh' / name, dest)
    records = []
    for relative in paths() + paths(True):
        src = ROOT / 'config/base' / relative if relative == 'etc/cairn/ssh-service.sh' else graphics.SYSROOT / relative
        records.append({'file': relative, 'sha256': hashlib.sha256(src.read_bytes()).hexdigest()})
    (DOCS / 'files.json').write_text(json.dumps({'version': p['version'], 'files': records}, indent=2) + '\n')


if __name__ == '__main__':
    main()
