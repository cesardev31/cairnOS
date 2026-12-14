#!/usr/bin/env python3
"""Credenciales locales: sin contraseñas predeterminadas ni secretos en Git."""
import getpass
import os
from pathlib import Path
import subprocess
import secrets

ROOT = Path(__file__).resolve().parent.parent
SECRETS = ROOT / 'build/secrets'
HASH = SECRETS / 'account-password.hash'


def prepare():
    SECRETS.mkdir(mode=0o700, exist_ok=True)
    SECRETS.chmod(0o700)


def private_write(path, value):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, 'w') as stream: stream.write(value)
    path.chmod(0o600)


def hash_password(password):
    salt = 'rounds=200000$' + secrets.token_hex(8)
    return subprocess.check_output(['openssl', 'passwd', '-6', '-salt', salt, '-stdin'], input=password + '\n', text=True).strip()


def shadow(password_hash='!'):
    if password_hash != '!' and (not password_hash.startswith('$6$') or '\n' in password_hash or ':' in password_hash):
        raise ValueError('Hash de contraseña inválido.')
    return 'root:!:20000:0:99999:7:::\n' + f'cairn:{password_hash}:20000:0:99999:7:::\n'


def configure():
    prepare()
    first = getpass.getpass('Contraseña de cairn (mínimo 12 caracteres): ')
    if len(first) < 12 or len(first.encode()) > 128 or first != getpass.getpass('Repite la contraseña: '):
        raise SystemExit('Las contraseñas deben coincidir: mínimo 12 caracteres y máximo 128 bytes.')
    value = hash_password(first)
    private_write(HASH, value + '\n')
    from root_image import IMAGE, install_shadow
    if IMAGE.exists(): install_shadow(IMAGE, value)
    print('Credencial actualizada fuera de Git. Root permanece bloqueado.')


if __name__ == '__main__': configure()
