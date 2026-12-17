#!/usr/bin/env python3
"""Medio live e instalador en una sola imagen del sistema.

`images/cairn-live.ext4` es la raíz de CairnOS con la marca del medio
(`/usr/share/cairnos/installer/manifest.json`). La sesión live la monta en solo
lectura con una capa en memoria (`cairn.live=1`) y el instalador copia esa misma
partición, verificada con la suma y el tamaño que el cargador pasa al kernel
(`cairn.livehash=`, `cairn.livebytes=`; ver `live_args()`). Al instalar se borra
la marca. Así el sistema no viaja dos veces en el medio.
"""
import json
import shutil
import subprocess

from bootstrap import ROOT, SYSROOT, digest
from root_image import build, install_shadow, offline

WORK = ROOT / 'build/installer'
PAYLOAD = WORK / 'payload'
DOCS = ROOT / 'docs/install'
LIVE = ROOT / 'images/cairn-live.ext4'
RECORD = DOCS / 'payload.json'


def live_args():
    """Parámetros del kernel que arrancan la imagen live y permiten instalarla."""
    record = json.loads(RECORD.read_text())
    return f"cairn.live=1 cairn.livehash={record['root_sha256']} cairn.livebytes={record['root_bytes']}"


def main():
    WORK.mkdir(parents=True, exist_ok=True)
    DOCS.mkdir(parents=True, exist_ok=True)
    for name in ['cairn-onboarding', 'cairn-installer']:
        if not (SYSROOT / 'usr/bin' / name).exists():
            raise RuntimeError('Construye primero build_compositor.py')
    shutil.copytree(DOCS / 'licenses', SYSROOT / 'usr/share/licenses/installer-tools', dirs_exist_ok=True)
    for f in ['tools-sources.lock.json', 'fat-tools-sources.lock.json']:
        shutil.copy2(DOCS / f, SYSROOT / 'usr/share/cairnos' / f)
    if PAYLOAD.exists():
        shutil.rmtree(PAYLOAD)
    PAYLOAD.mkdir()
    (PAYLOAD / 'manifest.json').write_text(json.dumps({'medium': 'live', 'source': 'cairn.livehash'}, indent=2) + '\n')
    if LIVE.exists():
        offline(LIVE)
        LIVE.unlink()
    build(LIVE, installer_payload=PAYLOAD)
    # Sin cuenta con contraseña: el medio entra solo y la cuenta se crea al instalar.
    install_shadow(LIVE, '!')
    with (DOCS / 'payload-build.log').open('w') as log:
        result = subprocess.run(['e2fsck', '-fy', LIVE], stdout=log, stderr=log)
        if result.returncode not in (0, 1):
            raise RuntimeError('e2fsck del medio falló')
        subprocess.run(['resize2fs', '-M', LIVE], stdout=log, stderr=log, check=True)
    info = subprocess.run(['dumpe2fs', '-h', LIVE], capture_output=True, text=True, check=True).stdout
    field = lambda name: int(next(l for l in info.splitlines() if l.startswith(name + ':')).split()[-1])
    size = field('Block count') * field('Block size')
    with LIVE.open('r+b') as stream:
        stream.truncate(size)
    record = {'image': LIVE.name, 'root_sha256': digest(LIVE), 'root_bytes': size}
    RECORD.write_text(json.dumps(record, indent=2) + '\n')
    print('Medio preparado:', LIVE, f'({size / 1024**3:.2f} GiB)')


if __name__ == '__main__':
    main()
