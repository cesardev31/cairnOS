#!/usr/bin/env python3
"""Recetas de fuentes y compilación cruzada de la pila gráfica de CairnOS.

Sigue el patrón de `scripts/build_base.py`:
- `sources`: descarga, verifica hashes SHA-256/SHA-512 fijados (y firmas/checksums upstream),
  extrae licencias a `docs/graphics/licenses/` y actualiza `docs/graphics/sources.lock.json`.
- `packages`: prepara compilación cruzada con Meson/Autotools hacia `sysroot/` (para Linux).
"""
import argparse
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile

from bootstrap import digest, download, target_env

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/graphics'
DOCS = ROOT / 'docs/graphics'
DOWNLOADS = ROOT / 'downloads'
SYSROOT = ROOT / 'sysroot'
TARGET = 'x86_64-cairn-linux-gnu'
PACKAGES = json.loads((ROOT / 'config/graphics-sources.json').read_text())

LICENSE_NAMES = (
    'COPYING',
    'COPYING.LESSER',
    'COPYING.MIT',
    'LICENCE',
    'LICENSE',
    'LICENSE.TXT',
    'LICENSE.md',
    'OFL.txt',
    'docs/FTL.TXT',
    'docs/GPLv2.TXT',
    'docs/LICENSE.TXT',
    'docs/license.rst',
)


def sha512_digest(path: Path) -> str:
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha512').hexdigest()


def run(args, cwd, name, env=None, input=None):
    log = WORK / 'logs' / (name + '.log')
    print('Ejecutando:', ' '.join(map(str, args)), flush=True)
    with log.open('a') as stream:
        stream.write('\n$ ' + ' '.join(map(str, args)) + '\n')
        stream.flush()
        result = subprocess.run(
            list(map(str, args)),
            cwd=cwd,
            env=env or target_env(),
            stdout=stream,
            stderr=subprocess.STDOUT,
            input=input,
            text=True,
        )
    if result.returncode:
        print('\n'.join(log.read_text(errors='replace').splitlines()[-20:]))
        raise RuntimeError('Falló ' + name + '; consultar ' + str(log))


def extract_licenses_from_archive(archive: Path, license_dir: Path) -> list[str]:
    """Extrae únicamente los archivos de licencia sin descomprimir árboles completos."""
    license_dir.mkdir(parents=True, exist_ok=True)
    extracted = []
    with tarfile.open(archive) as tar:
        for member in tar.getmembers():
            if not member.isfile():
                continue
            parts = Path(member.name).parts
            if len(parts) < 2:
                continue
            rel = '/'.join(parts[1:])
            base = parts[-1]
            if rel in LICENSE_NAMES or (
                len(parts) == 2
                and (
                    base.startswith('COPYING')
                    or base.startswith('LICENCE')
                    or base.startswith('LICENSE')
                )
            ):
                dest = license_dir / base
                src = tar.extractfile(member)
                if src is not None:
                    dest.write_bytes(src.read())
                    extracted.append(base)
    return sorted(set(extracted))


def sources(verify_gpg: bool = False):
    old = (
        json.loads((DOCS / 'sources.lock.json').read_text())
        if (DOCS / 'sources.lock.json').exists()
        else {}
    )
    records = dict(old)
    gnupg = ROOT / 'build/bootstrap/gnupg'
    has_gpg = shutil.which('gpg') is not None

    def fetch(p):
        archive = DOWNLOADS / p['archive']
        download(p['url'], archive)
        sig = None
        if p.get('signature_url'):
            sig = DOWNLOADS / (p['archive'] + p.get('signature', '.sig'))
            download(p['signature_url'], sig)
        sha_file = None
        if p.get('sha256sum_url'):
            sha_file = DOWNLOADS / (p['archive'] + '.sha256sum')
            download(p['sha256sum_url'], sha_file)
        license_file = None
        if p.get('license_url'):
            license_file = DOWNLOADS / f'{p["name"]}-OFL.txt'
            download(p['license_url'], license_file)
        return p, archive, sig, sha_file, license_file

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        fetched = list(pool.map(fetch, PACKAGES))

    for p, archive, sig, sha_file, license_file in fetched:
        name = p['name']
        sha256 = digest(archive)
        sha512 = sha512_digest(archive)

        if name in old and old[name].get('sha256') != sha256:
            raise RuntimeError('Fuente alterada respecto al lock: ' + name)
        if sha256 != p['sha256'] or sha512 != p['sha512']:
            raise RuntimeError(
                f'No coincide la doble verificación SHA-256/SHA-512 de {name}:\n'
                f'  esperado sha256={p["sha256"]}\n'
                f'  obtenido sha256={sha256}\n'
                f'  esperado sha512={p["sha512"]}\n'
                f'  obtenido sha512={sha512}'
            )

        upstream_sha_verified = False
        if sha_file is not None:
            upstream_sha = sha_file.read_text(errors='replace').strip().split()[0]
            if upstream_sha != sha256:
                raise RuntimeError(
                    f'Checksum upstream no coincide para {name}: {upstream_sha} != {sha256}'
                )
            upstream_sha_verified = True

        pgp_verified = False
        signer_fingerprint = None
        if sig is not None and verify_gpg:
            if not has_gpg:
                raise RuntimeError('Se solicitó --verify-gpg pero gpg no está instalado')
            result = subprocess.run(
                [
                    'gpg',
                    '--homedir',
                    str(gnupg),
                    '--batch',
                    '--status-fd',
                    '1',
                    '--verify',
                    str(sig),
                    str(archive),
                ],
                capture_output=True,
                text=True,
            )
            with (WORK / 'logs/signatures.log').open('a') as stream:
                stream.write(result.stdout + result.stderr)
            valid = [
                line.split()[2]
                for line in result.stdout.splitlines()
                if line.startswith('[GNUPG:] VALIDSIG ')
            ]
            if result.returncode or not valid:
                raise RuntimeError('Firma PGP no válida: ' + name + '\n' + result.stderr)
            pgp_verified = True
            signer_fingerprint = valid[0]

        license_dir = DOCS / 'licenses' / name
        if p.get('kind') == 'font':
            license_dir.mkdir(parents=True, exist_ok=True)
            extracted_licenses = []
            if license_file is not None:
                if p.get('license_sha256') and digest(license_file) != p['license_sha256']:
                    raise RuntimeError('Hash de licencia alterado para ' + name)
                shutil.copy2(license_file, license_dir / 'OFL.txt')
                extracted_licenses.append('OFL.txt')
        else:
            extracted_licenses = extract_licenses_from_archive(archive, license_dir)

        record = {
            **p,
            'size_bytes': archive.stat().st_size,
            'verified': True,
            'upstream_sha256_verified': upstream_sha_verified,
            'pgp_verified': pgp_verified,
            'license_files': extracted_licenses,
        }
        if sig is not None:
            record['signature_sha256'] = digest(sig)
        if signer_fingerprint is not None:
            record['signer_fingerprint'] = signer_fingerprint

        records[name] = record
        print(
            f'Fuente verificada: {name} {p["version"]} '
            f'(sha256={sha256[:16]}…, {archive.stat().st_size} bytes)',
            flush=True,
        )

    (DOCS / 'sources.lock.json').write_text(
        json.dumps(records, indent=2, ensure_ascii=False) + '\n'
    )


def write_meson_cross_file() -> Path:
    cross_file = WORK / 'meson-cross-x86_64.ini'
    toolchain = ROOT / 'build/toolchain/bin'
    cross_file.write_text(
        f"""[binaries]
c = '{toolchain}/{TARGET}-gcc'
cpp = '{toolchain}/{TARGET}-g++'
ar = '{toolchain}/{TARGET}-ar'
strip = '{toolchain}/{TARGET}-strip'
pkg-config = 'pkg-config'

[built-in options]
c_args = ['-O2', '-g0', '-fstack-protector-strong']
cpp_args = ['-O2', '-g0', '-fstack-protector-strong']
c_link_args = ['-Wl,-z,relro,-z,now']
cpp_link_args = ['-Wl,-z,relro,-z,now']

[properties]
sys_root = '{SYSROOT}'
pkg_config_libdir = '{SYSROOT}/usr/lib/pkgconfig:{SYSROOT}/usr/share/pkgconfig'

[host_machine]
system = 'linux'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
"""
    )
    return cross_file


def packages():
    """Compila e instala la pila gráfica en `sysroot/` (requiere host Linux + Meson/Ninja)."""
    if not (DOCS / 'sources.lock.json').exists():
        raise RuntimeError('Ejecuta primero `python3 scripts/build_graphics.py sources`')
    records = json.loads((DOCS / 'sources.lock.json').read_text())
    cross_file = write_meson_cross_file()

    for p in PACKAGES:
        name = p['name']
        archive = DOWNLOADS / p['archive']
        assert digest(archive) == records[name]['sha256'], f'Hash alterado en {name}'
        stamp = WORK / (name + '.complete')
        if stamp.exists():
            continue

        if p.get('kind') == 'font':
            dest_dir = SYSROOT / 'usr/share/fonts/cairn'
            dest_dir.mkdir(parents=True, exist_ok=True)
            shutil.copy2(archive, dest_dir / p['archive'])
            stamp.write_text(records[name]['sha256'] + '\n')
            continue

        source_root = WORK / 'sources'
        source_root.mkdir(parents=True, exist_ok=True)
        with tarfile.open(archive) as tar:
            top = tar.getnames()[0].split('/')[0]
            source = source_root / top
            if not source.exists():
                tar.extractall(source_root, filter='data')

        build = WORK / 'objects' / name
        build.mkdir(parents=True, exist_ok=True)
        env = target_env()
        env['HOME'] = str(WORK / 'home')
        env['PKG_CONFIG_SYSROOT_DIR'] = str(SYSROOT)
        env['PKG_CONFIG_LIBDIR'] = f'{SYSROOT}/usr/lib/pkgconfig:{SYSROOT}/usr/share/pkgconfig'

        build_system = p.get('build_system', 'meson')
        if build_system == 'meson':
            meson_args = [
                'meson',
                'setup',
                str(build),
                str(source),
                f'--cross-file={cross_file}',
                '--prefix=/usr',
                '--buildtype=release',
                '-Ddebug=false',
                *p.get('meson_options', []),
            ]
            run(meson_args, ROOT, name, env)
            run(['ninja', '-C', str(build), '-j4'], ROOT, name, env)
            install_env = {**env, 'DESTDIR': str(SYSROOT)}
            run(['ninja', '-C', str(build), 'install'], ROOT, name, install_env)
        elif build_system == 'autotools':
            run(
                [
                    source / 'configure',
                    '--prefix=/usr',
                    f'--host={TARGET}',
                    '--build=x86_64-pc-linux-gnu',
                    '--disable-static',
                ],
                build,
                name,
                env,
            )
            run(['make', '-j4'], build, name, env)
            run(['make', f'DESTDIR={SYSROOT}', 'install'], build, name, env)
        else:
            raise RuntimeError(f'Sistema de compilación no soportado: {build_system}')

        stamp.write_text(records[name]['sha256'] + '\n')


def main():
    global PACKAGES
    names = [p['name'] for p in PACKAGES]
    parser = argparse.ArgumentParser(
        description='Fuentes verificadas y compilación de la pila gráfica de CairnOS'
    )
    parser.add_argument('action', choices=['sources', 'packages'])
    parser.add_argument('--only', nargs='+', choices=names)
    parser.add_argument(
        '--verify-gpg',
        action='store_true',
        help='Verifica también firmas PGP (.sig) cuando estén disponibles (requiere gpg)',
    )
    args = parser.parse_args()
    if args.only:
        PACKAGES = [p for p in PACKAGES if p['name'] in args.only]
    for directory in (WORK, WORK / 'home', WORK / 'logs', WORK / 'sources', DOWNLOADS, DOCS):
        directory.mkdir(parents=True, exist_ok=True)
    if args.action == 'sources':
        sources(verify_gpg=args.verify_gpg)
    else:
        packages()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
