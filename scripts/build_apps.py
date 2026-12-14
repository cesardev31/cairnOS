#!/usr/bin/env python3
"""Aplicaciones del sistema de CairnOS compiladas desde fuentes libres verificadas.

Cada aplicación es un programa independiente. La terminal es foot (MIT) con sus
bibliotecas pixman, tllist y fcft. Reutiliza la compilación cruzada de
`build_graphics.py` (mismo sysroot, archivo cruzado de Meson y wayland-scanner)
con su propio manifiesto `config/apps-sources.json`, y deja la evidencia en
`docs/apps/`.

- `sources`: descarga, comprueba SHA-256/SHA-512 fijados, la firma PGP con la
  huella fijada del autor y el SHA-512 que publica upstream.
- `packages`: compila e instala en `sysroot/`.
"""
import argparse
import json
from pathlib import Path
import subprocess

import build_graphics as graphics
from bootstrap import download

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/apps'
WORK = ROOT / 'build/apps'
DOWNLOADS = ROOT / 'downloads'
PACKAGES = json.loads((ROOT / 'config/apps-sources.json').read_text())


def verify_upstream():
    """Firmas PGP contra la huella fijada y sumas publicadas por upstream."""
    gnupg = WORK / 'gnupg'
    gnupg.mkdir(parents=True, exist_ok=True, mode=0o700)
    gnupg.chmod(0o700)
    log = []
    for p in PACKAGES:
        archive = DOWNLOADS / p['archive']
        download(p['url'], archive)
        if p.get('signature_url'):
            key = DOWNLOADS / p['signing_key']
            download(p['signing_key_url'], key)
            subprocess.run(['gpg', '--homedir', str(gnupg), '--batch', '--quiet', '--import', str(key)],
                           check=True, capture_output=True)
            sig = DOWNLOADS / (p['archive'] + p['signature'])
            download(p['signature_url'], sig)
            result = subprocess.run(['gpg', '--homedir', str(gnupg), '--batch', '--status-fd', '1',
                                     '--verify', str(sig), str(archive)], capture_output=True, text=True)
            log.append(result.stdout + result.stderr)
            valid = [line.split()[2] for line in result.stdout.splitlines()
                     if line.startswith('[GNUPG:] VALIDSIG ')]
            if result.returncode or valid != [p['signer_fingerprint']]:
                raise RuntimeError(f'Firma PGP no válida o de otra clave: {p["name"]}')
            print(f'Firma verificada: {p["name"]} {p["version"]} ({valid[0]})', flush=True)
        if p.get('sha512sum_url'):
            sums = DOWNLOADS / (p['archive'] + '.sha512')
            download(p['sha512sum_url'], sums)
            if sums.read_text().split()[0] != p['sha512']:
                raise RuntimeError(f'SHA-512 upstream no coincide: {p["name"]}')
            print(f'SHA-512 upstream verificado: {p["name"]} {p["version"]}', flush=True)
    (DOCS / 'signatures.log').write_text(''.join(log))


def main():
    parser = argparse.ArgumentParser(description='Aplicaciones del sistema de CairnOS')
    parser.add_argument('action', choices=['sources', 'packages'])
    args = parser.parse_args()
    for directory in (WORK, DOCS, DOWNLOADS):
        directory.mkdir(parents=True, exist_ok=True)
    graphics.PACKAGES = PACKAGES
    graphics.DOCS = DOCS
    if args.action == 'sources':
        verify_upstream()
        graphics.sources(verify_gpg=False)
        lock = json.loads((DOCS / 'sources.lock.json').read_text())
        for p in PACKAGES:
            lock[p['name']]['pgp_verified'] = bool(p.get('signature_url'))
            lock[p['name']]['upstream_sha512_verified'] = bool(p.get('sha512sum_url'))
        (DOCS / 'sources.lock.json').write_text(json.dumps(lock, indent=2, ensure_ascii=False) + '\n')
    else:
        for directory in (graphics.WORK, graphics.WORK / 'home', graphics.WORK / 'logs'):
            directory.mkdir(parents=True, exist_ok=True)
        graphics.packages()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
