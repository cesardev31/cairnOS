#!/usr/bin/env python3
"""Publica la ISO de CairnOS como release `usb-live` de GitHub.

Sube `cairnos.iso` y su suma (`build_usb.py`), reemplaza la versión anterior y
quita los archivos de versiones anteriores. La release se marca como
prelanzamiento: el medio aún no se ha probado en hardware real de forma general.
"""
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parent.parent
IMAGES = ROOT / 'images'
TAG = 'usb-live'
GITHUB = 'cesardev31/cairnOS'


def gh(*args, **kwargs):
    return subprocess.run(['gh', *args, '--repo', GITHUB], check=True, text=True, **kwargs)


def main():
    record = json.loads((ROOT / 'docs/usb/image.json').read_text())
    files = [IMAGES / record['image'], IMAGES / (record['image'] + '.sha256')]
    missing = [str(f) for f in files if not f.exists()]
    if missing:
        raise SystemExit('Falta: ' + ', '.join(missing) + '; ejecuta build_usb.py')
    notes = (f"CairnOS para probar e instalar desde una memoria USB (UEFI, sin Secure Boot).\n\n"
             f"- `{record['image']}`: {record['bytes'] / 1024**3:.2f} GiB.\n"
             f"- SHA-256: `{record['sha256']}`\n"
             f"- Kernel {record['kernel']}, cargador {record['loader']}.\n\n"
             "Cópiala a una memoria con Ventoy o grábala con balenaEtcher, GNOME Discos, Rufus "
             "(modo ISO o DD) o `sudo dd if=cairnos.iso of=/dev/sdX bs=4M conv=fsync oflag=direct status=progress`. "
             "Instrucciones completas en docs/usb/README.md.")
    exists = subprocess.run(['gh', 'release', 'view', TAG, '--repo', GITHUB], capture_output=True).returncode == 0
    if exists:
        gh('release', 'edit', TAG, '--notes', notes)
    else:
        gh('release', 'create', TAG, '--title', 'CairnOS live para USB', '--prerelease', '--latest=false', '--notes', notes)
    gh('release', 'upload', TAG, '--clobber', *map(str, files))
    wanted = {f.name for f in files}
    listed = subprocess.run(['gh', 'release', 'view', TAG, '--repo', GITHUB, '--json', 'assets'],
                            capture_output=True, text=True, check=True)
    for asset in json.loads(listed.stdout)['assets']:
        if asset['name'] not in wanted:
            gh('release', 'delete-asset', TAG, asset['name'], '--yes')
    print(f'Publicada en https://github.com/{GITHUB}/releases/tag/{TAG}')


if __name__ == '__main__':
    main()
