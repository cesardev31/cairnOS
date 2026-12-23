#!/usr/bin/env python3
"""Rehace `cairn.img.gz` y `nube.img.gz`: las particiones de prueba del menú.

Hace falta `mke2fs`. Las imágenes van en el repositorio porque un equipo con CairnOS
no lo trae y así la prueba no depende de él.
"""
import gzip
import struct
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
LOGO = '''<?xml version="1.0"?>
<!-- <svg> de prueba: grupo con transformación, degradado heredado, arco y reglas de relleno -->
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 64 64">
  <defs><linearGradient id="base"><stop offset="0" style="stop-color:#ff0000"/><stop offset="100%" stop-color="#0000ff"/></linearGradient>
  <linearGradient id="g" xlink:href="#base" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2="32"/></defs>
  <g transform="translate(0,32)"><path fill="url(#g)" d="M0 0h64v32H0z"/></g>
  <path fill="#0f0" fill-rule="evenodd" d="M0 0L64 0 64 32 0 32zM32 16m-10 0a10 10 0 1 0 20 0a10 10 0 1 0-20 0"/>
</svg>
'''
SYSTEMS = {
    'cairn': ({'etc/os-release': 'NAME=CairnOS\nID=cairnos\n',
               'etc/passwd': 'root:x:0:0::/root:/bin/sh\nana:x:1000:1000:Ana:/home/ana:/bin/sh\n',
               'home/ana/.config/cairn/desktop.conf': 'mode=dark\nlanguage=de\n'}, 0.95),
    'nube': ({'usr/lib/os-release': 'NAME="Nube OS"\nID=nube\nLOGO="nube-logo"\n',
              'usr/share/icons/nube-logo.svg': LOGO}, 0.5),
}


def build(name, files, used):
    with tempfile.TemporaryDirectory() as directory:
        root, image = Path(directory) / 'root', Path(directory) / 'image'
        for path, text in files.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text)
        if name == 'nube':
            (root / 'etc').mkdir()
            (root / 'etc/os-release').symlink_to('../usr/lib/os-release')
            # Una carpeta de varios bloques y con índice.
            for i in range(600):
                (root / f'usr/lib/a-library-with-a-long-name-{i}.so').touch()
        with open(image, 'wb') as out:
            out.truncate(16 << 20)
        subprocess.run(['mke2fs', '-q', '-t', 'ext4', '-b', '4096', '-O', '^has_journal', '-N', '1024', '-d', root, image], check=True)
        data = bytearray(image.read_bytes())
        # Como si fuera un disco de 500 GB: solo cambia lo que declara el superbloque.
        blocks = 500_000_000_000 // 4096
        struct.pack_into('<I', data, 1024 + 4, blocks)
        struct.pack_into('<I', data, 1024 + 0xc, int(blocks * (1 - used)))
        struct.pack_into('<I', data, 1024 + 0x248, 0)
        (HERE / f'{name}.img.gz').write_bytes(gzip.compress(bytes(data), 9, mtime=0))


for system, (contents, share) in SYSTEMS.items():
    build(system, contents, share)
