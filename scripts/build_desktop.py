#!/usr/bin/env python3
"""Recetas de fuentes verificadas para servicios de escritorio de CairnOS
(D-Bus, PipeWire, WirePlumber, BlueZ, xdg-desktop-portal y dependencias).
"""
import argparse
import concurrent.futures
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tarfile

from bootstrap import digest, download

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/desktop'
DOCS = ROOT / 'docs/desktop'
DOWNLOADS = ROOT / 'downloads'
PACKAGES = json.loads((ROOT / 'config/desktop-sources.json').read_text())


def sha512_digest(path: Path) -> str:
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha512').hexdigest()


def extract_licenses(archive: Path, license_dir: Path) -> list[str]:
    license_dir.mkdir(parents=True, exist_ok=True)
    extracted = []
    with tarfile.open(archive) as tar:
        for member in tar.getmembers():
            if not member.isfile():
                continue
            parts = Path(member.name).parts
            if len(parts) != 2:
                continue
            base = parts[-1]
            if (
                base.startswith('COPYING')
                or base.startswith('LICENCE')
                or base.startswith('LICENSE')
                or base == 'README'
            ):
                if base == 'README' and any(x.startswith(('COPYING', 'LICENSE')) for x in extracted):
                    continue
                src = tar.extractfile(member)
                if src is not None:
                    (license_dir / base).write_bytes(src.read())
                    extracted.append(base)
    return sorted(set(extracted))


def sources():
    old = (
        json.loads((DOCS / 'sources.lock.json').read_text())
        if (DOCS / 'sources.lock.json').exists()
        else {}
    )
    records = dict(old)

    def fetch(p):
        archive = DOWNLOADS / p['archive']
        download(p['url'], archive)
        sig = None
        if p.get('signature_url'):
            sig = DOWNLOADS / (p['archive'] + p.get('signature', '.sig'))
            download(p['signature_url'], sig)
        return p, archive, sig

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        fetched = list(pool.map(fetch, PACKAGES))

    for p, archive, sig in fetched:
        name = p['name']
        sha256 = digest(archive)
        sha512 = sha512_digest(archive)
        if name in old and old[name].get('sha256') != sha256:
            raise RuntimeError('Fuente alterada respecto al lock: ' + name)
        if sha256 != p['sha256'] or sha512 != p['sha512']:
            raise RuntimeError(f'No coincide la doble verificación SHA-256/SHA-512 de {name}')

        extracted = extract_licenses(archive, DOCS / 'licenses' / name)
        record = {
            **p,
            'size_bytes': archive.stat().st_size,
            'verified': True,
            'license_files': extracted,
        }
        if sig is not None:
            record['signature_sha256'] = digest(sig)
        records[name] = record
        print(
            f'Fuente verificada: {name} {p["version"]} '
            f'(sha256={sha256[:16]}…, {archive.stat().st_size} bytes)',
            flush=True,
        )

    (DOCS / 'sources.lock.json').write_text(
        json.dumps(records, indent=2, ensure_ascii=False) + '\n'
    )


def main():
    global PACKAGES
    names = [p['name'] for p in PACKAGES]
    parser = argparse.ArgumentParser(
        description='Fuentes verificadas de servicios cotidianos de escritorio CairnOS'
    )
    parser.add_argument('action', choices=['sources'])
    parser.add_argument('--only', nargs='+', choices=names)
    args = parser.parse_args()
    if args.only:
        PACKAGES = [p for p in PACKAGES if p['name'] in args.only]
    for directory in (WORK, DOWNLOADS, DOCS):
        directory.mkdir(parents=True, exist_ok=True)
    sources()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
