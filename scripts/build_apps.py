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
import os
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
        if p.get('sha256sum_url'):
            sums = DOWNLOADS / (p['archive'] + '.sha256sum')
            download(p['sha256sum_url'], sums)
            listed = [line.split()[0] for line in sums.read_text().splitlines()
                      if line.split() and line.split()[-1].lstrip('*') == p['archive']]
            if listed != [p['sha256']]:
                raise RuntimeError(f'SHA-256 upstream no coincide: {p["name"]}')
            print(f'SHA-256 upstream verificado: {p["name"]} {p["version"]}', flush=True)
        if p.get('sha512sum_url'):
            sums = DOWNLOADS / (p['archive'] + '.sha512')
            download(p['sha512sum_url'], sums)
            if sums.read_text().split()[0] != p['sha512']:
                raise RuntimeError(f'SHA-512 upstream no coincide: {p["name"]}')
            print(f'SHA-512 upstream verificado: {p["name"]} {p["version"]}', flush=True)
    (DOCS / 'signatures.log').write_text(''.join(log))


def native_glib():
    """GLib del anfitrión de compilación con sus herramientas (glib-compile-resources,
    glib-compile-schemas, gdbus-codegen…), que GTK y Xfce ejecutan al compilar.
    Vive en `build/graphics/native` y nunca entra en la imagen."""
    p = next(p for p in PACKAGES if p['name'] == 'glib')
    native = graphics.WORK / 'native'
    stamp = native / f'glib-{p["version"]}.complete'
    if stamp.exists():
        return
    import tarfile
    source_root = graphics.WORK / 'sources'
    source_root.mkdir(parents=True, exist_ok=True)
    source = source_root / f'glib-{p["version"]}'
    if not (source / '.cairn-source-complete').exists():
        with tarfile.open(DOWNLOADS / p['archive']) as tar:
            tar.extractall(source_root, filter='data')
        (source / '.cairn-source-complete').touch()
    build = graphics.WORK / 'objects/glib-native'
    env = {**os.environ, 'PKG_CONFIG_SYSROOT_DIR': '', 'PKG_CONFIG_LIBDIR':
           '/usr/lib/pkgconfig:/usr/share/pkgconfig:/usr/lib/x86_64-linux-gnu/pkgconfig'}
    setup = ['meson', 'setup', str(build), str(source), f'--prefix={native}', '--libdir=lib',
             '--buildtype=release', '--wrap-mode=nofallback', '-Dintrospection=disabled',
             '-Dtests=false', '-Dnls=disabled', '-Dman-pages=disabled', '-Ddocumentation=false',
             '-Dsysprof=disabled', '-Dlibelf=disabled', '-Dlibmount=disabled', '-Dselinux=disabled']
    if (build / 'meson-private/coredata.dat').exists():
        setup.insert(2, '--reconfigure')
    graphics.run(setup, ROOT, 'glib-native', env)
    graphics.run(['ninja', '-C', str(build), '-j4'], ROOT, 'glib-native', env)
    graphics.run(['ninja', '-C', str(build), 'install'], ROOT, 'glib-native', env)
    stamp.write_text(p['sha256'] + '\n')


def apply_patches():
    """Extrae y parchea las fuentes con `patches` antes de compilarlas."""
    import tarfile
    source_root = graphics.WORK / 'sources'
    for p in PACKAGES:
        if not p.get('patches'):
            continue
        with tarfile.open(DOWNLOADS / p['archive']) as tar:
            top = tar.getnames()[0].split('/')[0]
            source = source_root / top
            marker = source / '.cairn-source-complete'
            if not marker.exists():
                tar.extractall(source_root, filter='data')
                marker.touch()
        for patch in p['patches']:
            applied = source / f'.cairn-patch-{patch}'
            if applied.exists():
                continue
            subprocess.run(['patch', '-p1', '-N', '-d', str(source_root), '-i', str(ROOT / 'patches' / patch)],
                           check=True)
            applied.touch()


def drop_libtool_archives():
    """Tras cada instalación con Autotools borra los `.la` del sysroot: apuntan a
    `/usr/lib` y libtool los resolvería contra el anfitrión al enlazar."""
    original = graphics.run

    def run(args, cwd, name, env=None, input=None):
        result = original(args, cwd, name, env, input)
        if any(str(a).startswith('DESTDIR=') for a in args):
            for archive in (graphics.SYSROOT / 'usr/lib').glob('*.la'):
                archive.unlink()
        return result

    graphics.run = run


def icon_theme():
    """Tema de iconos Cairn (PNG desde lucide) y recompresión con zlib."""
    import struct
    import zlib
    target = graphics.SYSROOT / 'usr/share/icons/Cairn'
    if target.exists():
        import shutil
        shutil.rmtree(target)
    subprocess.run(['cargo', 'run', '--quiet', '--release', '--locked', '-p', 'cairn-shell',
                    '--bin', 'cairn-icon-theme', '--target-dir', str(ROOT / 'build/cargo'), '--', str(target)],
                   cwd=ROOT, check=True)
    for png in target.rglob('*.png'):
        data = png.read_bytes()
        out, i, idat = bytearray(data[:8]), 8, b''
        while i < len(data):
            n = struct.unpack('>I', data[i:i + 4])[0]
            kind, body = data[i + 4:i + 8], data[i + 8:i + 8 + n]
            i += 12 + n
            if kind == b'IDAT':
                idat += body
                continue
            if kind == b'IEND':
                packed = zlib.compress(zlib.decompress(idat), 9)
                out += struct.pack('>I', len(packed)) + b'IDAT' + packed
                out += struct.pack('>I', zlib.crc32(b'IDAT' + packed))
            out += struct.pack('>I', n) + kind + body + struct.pack('>I', zlib.crc32(kind + body))
        png.write_bytes(bytes(out))


def gsettings_schemas():
    """Compila los esquemas de GSettings instalados (GTK, Xfce) para el sistema."""
    subprocess.run([str(graphics.WORK / 'native/bin/glib-compile-schemas'),
                    str(graphics.SYSROOT / 'usr/share/glib-2.0/schemas')], check=True)


def main():
    parser = argparse.ArgumentParser(description='Aplicaciones del sistema de CairnOS')
    parser.add_argument('action', choices=['sources', 'packages'])
    args = parser.parse_args()
    for directory in (WORK, DOCS, DOWNLOADS):
        directory.mkdir(parents=True, exist_ok=True)
    # Las sumas upstream ya se comprueban aquí, por línea de archivo.
    graphics.PACKAGES = [{k: v for k, v in p.items() if k != 'sha256sum_url'} for p in PACKAGES]
    graphics.DOCS = DOCS
    if args.action == 'sources':
        verify_upstream()
        graphics.sources(verify_gpg=False)
        lock = json.loads((DOCS / 'sources.lock.json').read_text())
        for p in PACKAGES:
            lock[p['name']]['pgp_verified'] = bool(p.get('signature_url'))
            lock[p['name']]['upstream_sha512_verified'] = bool(p.get('sha512sum_url'))
            lock[p['name']]['upstream_sha256_verified'] = bool(p.get('sha256sum_url'))
        (DOCS / 'sources.lock.json').write_text(json.dumps(lock, indent=2, ensure_ascii=False) + '\n')
    else:
        for directory in (graphics.WORK, graphics.WORK / 'home', graphics.WORK / 'logs'):
            directory.mkdir(parents=True, exist_ok=True)
        native_glib()
        for archive in (graphics.SYSROOT / 'usr/lib').glob('*.la'):
            archive.unlink()
        drop_libtool_archives()
        apply_patches()
        graphics.packages()
        gsettings_schemas()
        icon_theme()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
