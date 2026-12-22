#!/usr/bin/env python3
"""Prepara una actualización de `cairn-desktop` sin reconstruir el resto del repositorio.

La usa `tools/publish` en un equipo con CairnOS instalado, con las herramientas
de `build_host_tools.py`.

- `programs`: compila `cairn` y `cairn-power` estáticos y los deja en el sysroot.
- `package`: empaqueta y firma `cairn-desktop` y rehace la base de datos con los
  demás paquetes tal como están publicados (`build/package-manager/published`).
"""
import argparse
import os
import shutil
import subprocess
from pathlib import Path

import package_repo as repo

ROOT = repo.ROOT
PUBLISHED = repo.WORK / 'published'
CANDIDATE = repo.WORK / 'update/cairn/os/x86_64'
# La clave con la que ya confían los equipos instalados: nunca se crea otra aquí.
FINGERPRINT = 'A191413DBE59292406D95AE8132AF11659AB4735'


def programs():
    import build_boot as boot
    for directory in (boot.WORK / 'logs', boot.WORK / 'home'):
        directory.mkdir(parents=True, exist_ok=True)
    env = {**boot.env(), 'PATH': os.environ['PATH'],
           'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER': str(ROOT / 'build/graphics/target-linker.sh')}
    boot.static_programs((('cairn-power', 'cairn-power'), ('cairn-programs', 'cairn')), env)


def portable_script(name):
    """makepkg y repo-add son scripts: sirven tal cual aunque el pacman nativo se
    haya compilado en otro equipo."""
    path = repo.NATIVE / 'bin' / name
    if name not in ('makepkg', 'repo-add') or '7.1.0' not in subprocess.check_output([path, '--version'], text=True):
        raise RuntimeError('Herramienta de pacman inesperada: ' + name)
    return path


def package():
    repo.tool = portable_script
    repo.REPO = CANDIDATE
    os.environ.update({'MAKEPKG_LIBRARY': str(repo.NATIVE / 'share/makepkg'), 'PACMAN': '/usr/bin/pacman'})
    if not (repo.SIGNING / 'pubring.kbx').exists() or repo.signing_key() != FINGERPRINT:
        raise RuntimeError('No está la clave de firma del repositorio')
    verify(PUBLISHED / 'cairn.db')
    shutil.rmtree(repo.WORK / 'update', ignore_errors=True)
    CANDIDATE.mkdir(parents=True)
    for path in sorted(PUBLISHED.glob('*.pkg.tar.zst')):
        verify(path)
        if not path.name.startswith('cairn-desktop-'):
            for source in (path, signature(path)):
                shutil.copy2(source, CANDIDATE / source.name)
    files, version = repo.desktop_files()
    repo.makepkg(ROOT / 'packages/cairn-desktop', CANDIDATE, fingerprint=FINGERPRINT, files=files, version=version)
    packages = sorted(CANDIDATE.glob('*.pkg.tar.zst'))
    repo.repo_add(CANDIDATE, packages, fingerprint=FINGERPRINT)
    for path in (CANDIDATE / 'cairn.db', *packages):
        verify(path)
    print('Preparado y verificado: cairn-desktop', version)


def signature(path):
    return path.with_name(path.name + '.sig')


def verify(path):
    repo.gpg(repo.SIGNING, '--verify', str(signature(path)), str(path), capture_output=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('action', choices=['programs', 'package'])
    {'programs': programs, 'package': package}[parser.parse_args().action]()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
