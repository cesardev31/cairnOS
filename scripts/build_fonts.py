#!/usr/bin/env python3
"""Instala las fuentes upstream verificadas sin reconstruir la pila gráfica."""
import hashlib
import shutil
import build_graphics as graphics

if __name__ == '__main__':
    graphics.PACKAGES = [p for p in graphics.PACKAGES if p.get('kind') == 'font']
    graphics.DOCS = graphics.ROOT / 'docs/fonts'
    graphics.DOCS.mkdir(parents=True, exist_ok=True)
    (graphics.WORK / 'logs').mkdir(parents=True, exist_ok=True)
    graphics.DOWNLOADS.mkdir(parents=True, exist_ok=True)
    graphics.sources(verify_gpg=False)
    destination = graphics.SYSROOT / 'usr/share/fonts/cairn'
    destination.mkdir(parents=True, exist_ok=True)
    for package in graphics.PACKAGES:
        source = graphics.DOWNLOADS / package['archive']
        if hashlib.sha256(source.read_bytes()).hexdigest() != package['sha256']:
            raise RuntimeError('Fuente alterada: ' + package['name'])
        shutil.copy2(source, destination / package['archive'])
