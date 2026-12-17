#!/usr/bin/env python3
"""Publica la imagen USB comprimida como release `usb-live` de GitHub.

Sube `cairnos-usb.img.xz` y su suma (`build_usb.py`), reemplazando la versión
anterior. La release se marca como prelanzamiento: la imagen aún no se ha
probado en hardware real de forma general.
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
    files = [IMAGES / record['compressed'], IMAGES / (record['compressed'] + '.sha256')]
    missing = [str(f) for f in files if not f.exists()]
    if missing:
        raise SystemExit('Falta: ' + ', '.join(missing) + '; ejecuta build_usb.py')
    notes = (f"Imagen para probar CairnOS desde una memoria USB (UEFI, sin Secure Boot).\n\n"
             f"- `{record['compressed']}`: {record['compressed_bytes'] / 1024**2:.0f} MiB comprimida, "
             f"{record['bytes'] / 1024**3:.2f} GiB al grabarla.\n"
             f"- SHA-256 de la imagen sin comprimir: `{record['sha256']}`\n"
             f"- Kernel {record['kernel']}, cargador {record['loader']}.\n\n"
             "Se graba con balenaEtcher o con "
             "`xzcat cairnos-usb.img.xz | sudo dd of=/dev/sdX bs=4M conv=fsync oflag=direct status=progress`. "
             "Instrucciones completas en docs/usb/README.md.")
    exists = subprocess.run(['gh', 'release', 'view', TAG, '--repo', GITHUB], capture_output=True).returncode == 0
    if exists:
        gh('release', 'edit', TAG, '--notes', notes)
    else:
        gh('release', 'create', TAG, '--title', 'CairnOS live para USB', '--prerelease', '--latest=false', '--notes', notes)
    gh('release', 'upload', TAG, '--clobber', *map(str, files))
    print(f'Publicada en https://github.com/{GITHUB}/releases/tag/{TAG}')


if __name__ == '__main__':
    main()
