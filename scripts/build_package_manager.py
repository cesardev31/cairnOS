#!/usr/bin/env python3
"""Gestor de paquetes de CairnOS: pacman y sus bibliotecas desde fuentes firmadas.

pacman 7 usa libarchive (paquetes `.pkg.tar.zst`), OpenSSL (sumas), curl
(descargas) y GPGME con GnuPG (firmas de paquetes y bases de datos). Todo se
compila con la misma compilación cruzada de `build_graphics.py`, con su propio
manifiesto `config/package-manager-sources.json` y la evidencia en
`docs/packages/`.

- `sources`: descarga, comprueba SHA-256/SHA-512 fijados, la firma PGP contra la
  huella fijada del autor y las sumas que publica upstream.
- `packages`: compila e instala en `sysroot/`.
- `tools`: pacman, makepkg y repo-add para el equipo de compilación (en
  `build/package-manager/native`), con los que se construye el repositorio.
  No entran en la imagen.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile

import build_graphics as graphics
from bootstrap import digest, download

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/packages'
WORK = ROOT / 'build/package-manager'
NATIVE = WORK / 'native'
DOWNLOADS = ROOT / 'downloads'
PACKAGES = json.loads((ROOT / 'config/package-manager-sources.json').read_text())


def verify_upstream():
    """Firmas PGP contra la huella fijada y sumas publicadas por upstream.

    Las publicaciones de GnuPG llevan varias firmas en el mismo archivo; basta con
    que una de ellas sea válida y de la huella fijada."""
    gnupg = WORK / 'gnupg'
    gnupg.mkdir(parents=True, exist_ok=True, mode=0o700)
    gnupg.chmod(0o700)
    log, signers = [], {}
    for p in PACKAGES:
        archive = DOWNLOADS / p['archive']
        download(p['url'], archive)
        key = DOWNLOADS / p['signing_key']
        download(p['signing_key_url'], key)
        subprocess.run(['gpg', '--homedir', str(gnupg), '--batch', '--quiet', '--import', str(key)],
                       check=True, capture_output=True)
        sig = DOWNLOADS / (p['archive'] + p['signature'])
        download(p['signature_url'], sig)
        result = subprocess.run(['gpg', '--homedir', str(gnupg), '--batch', '--status-fd', '1',
                                 '--verify', str(sig), str(archive)], capture_output=True, text=True,
                                errors='replace')
        log.append(f'== {p["archive"]}\n' + result.stdout + result.stderr)
        valid = [line.split()[2] for line in result.stdout.splitlines()
                 if line.startswith('[GNUPG:] VALIDSIG ')]
        bad = [line for line in result.stdout.splitlines() if line.startswith('[GNUPG:] BADSIG ')]
        if result.returncode or bad or p['signer_fingerprint'] not in valid:
            raise RuntimeError(f'Firma PGP no válida o de otra clave: {p["name"]}')
        signers[p['name']] = p['signer_fingerprint']
        print(f'Firma verificada: {p["name"]} {p["version"]} ({p["signer_fingerprint"]})', flush=True)
        if p.get('sha256sum_url'):
            sums = DOWNLOADS / (p['archive'] + '.sha256sum')
            download(p['sha256sum_url'], sums)
            listed = [line.split()[0] for line in sums.read_text().splitlines()
                      if line.split() and line.split()[-1].lstrip('*') == p['archive']]
            if listed != [p['sha256']]:
                raise RuntimeError(f'SHA-256 upstream no coincide: {p["name"]}')
            print(f'SHA-256 upstream verificado: {p["name"]} {p["version"]}', flush=True)
    (DOCS / 'signatures.log').write_text('\n'.join(log))
    return signers


def build_zstd(p, source, build, env):
    """zstd se compila con su Makefile dentro del árbol; se copia a `build`."""
    shutil.copytree(source, build, dirs_exist_ok=True, symlinks=True)
    # CC/CFLAGS/LDFLAGS por entorno: en la línea de órdenes anularían los `+=` del
    # Makefile (p. ej. `-shared` de la biblioteca).
    env = {**env, 'LDFLAGS': '-Wl,-z,relro,-z,now'}
    common = ['PREFIX=/usr', 'LIBDIR=/usr/lib', 'HAVE_LZMA=0', 'HAVE_LZ4=0', 'HAVE_ZLIB=0']
    graphics.run(['make', '-C', 'lib', '-j4', 'lib-mt', *common], build, p['name'], env)
    graphics.run(['make', '-C', 'programs', '-j4', 'zstd', *common], build, p['name'], env)
    for part in ('lib', 'programs'):
        graphics.run(['make', '-C', part, 'install', f'DESTDIR={graphics.SYSROOT}', *common],
                     build, p['name'], env)
    for archive in (graphics.SYSROOT / 'usr/lib').glob('libzstd.a'):
        archive.unlink()


def build_openssl(p, source, build, env):
    """OpenSSL usa su propio Configure (Perl) con el compilador cruzado en CC."""
    graphics.run(['perl', str(source / 'Configure'), 'linux-x86_64', '--prefix=/usr', '--libdir=lib',
                  '--openssldir=/etc/ssl', 'shared', 'no-tests', 'no-docs', 'no-static-engine',
                  '-Wl,-z,relro,-z,now'], build, p['name'], env)
    graphics.run(['make', '-j4'], build, p['name'], env)
    graphics.run(['make', f'DESTDIR={graphics.SYSROOT}', 'install_sw', 'install_ssldirs'],
                 build, p['name'], env)
    for archive in ('libssl.a', 'libcrypto.a'):
        (graphics.SYSROOT / 'usr/lib' / archive).unlink(missing_ok=True)


def build_gnupg(p, source, build, env):
    """Autotools de la familia GnuPG. Sus configure buscan `gpgrt-config` y los
    `*-config` en el PATH, que en el equipo de compilación son los del anfitrión:
    se les indica el sysroot (`SYSROOT` y los prefijos) para no mezclar bibliotecas.
    Los `.la` se quitan tras cada paquete porque apuntan a /usr/lib del anfitrión."""
    sysroot = graphics.SYSROOT
    env = {**env, 'SYSROOT': str(sysroot)}
    prefixes = [] if p['name'] == 'libgpg-error' else [
        f'--with-{name}-prefix={sysroot}/usr'
        for name in ('libgpg-error', 'libgcrypt', 'libassuan', 'ksba', 'npth')]
    graphics.run([source / 'configure', '--prefix=/usr', f'--host={graphics.TARGET}',
                  '--build=x86_64-pc-linux-gnu', '--disable-static', '--libdir=/usr/lib',
                  '--sysconfdir=/etc', '--localstatedir=/var', *prefixes,
                  *p.get('configure_options', [])], build, p['name'], env)
    graphics.run(['make', '-j4'], build, p['name'], env)
    graphics.run(['make', f'DESTDIR={sysroot}', 'install'], build, p['name'], env)
    for archive in (sysroot / 'usr/lib').glob('*.la'):
        archive.unlink()


def ca_certificates():
    """Autoridades raíz de Mozilla para HTTPS (curl, OpenSSL y los mirrors de pacman).

    `certdata.txt` sale del tarball de NSS ya verificado para las apps y lo convierte
    a PEM `mk-ca-bundle.pl`, del tarball verificado de curl, sin descargar nada."""
    nss = next(p for p in json.loads((ROOT / 'config/apps-sources.json').read_text())
               if p['name'] == 'nss')
    curl = next(p for p in PACKAGES if p['name'] == 'curl')
    archives = {DOWNLOADS / nss['archive']: nss, DOWNLOADS / curl['archive']: curl}
    for archive, p in archives.items():
        if digest(archive) != p['sha256']:
            raise RuntimeError('Hash alterado: ' + archive.name)
    work = WORK / 'ca-certificates'
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    members = {DOWNLOADS / nss['archive']: f'nss-{nss["version"]}/nss/lib/ckfw/builtins/certdata.txt',
               DOWNLOADS / curl['archive']: f'curl-{curl["version"]}/scripts/mk-ca-bundle.pl'}
    for archive, member in members.items():
        with tarfile.open(archive) as tar:
            info = tar.getmember(member)
            info.name = Path(member).name
            tar.extract(info, work, filter='data')
    subprocess.run(['perl', 'mk-ca-bundle.pl', '-n', '-f', '-q', 'ca-certificates.crt'], cwd=work,
                   check=True)
    bundle = (work / 'ca-certificates.crt').read_text()
    count = bundle.count('BEGIN CERTIFICATE')
    if count < 50:
        raise RuntimeError('Paquete de autoridades incompleto')
    target = graphics.SYSROOT / 'etc/ssl/certs/ca-certificates.crt'
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(bundle)
    cert = graphics.SYSROOT / 'etc/ssl/cert.pem'
    cert.unlink(missing_ok=True)
    cert.symlink_to('certs/ca-certificates.crt')
    (DOCS / 'ca-certificates.json').write_text(json.dumps({
        'source': f'NSS {nss["version"]} certdata.txt (sha256 del tarball {nss["sha256"]})',
        'converter': f'curl {curl["version"]} scripts/mk-ca-bundle.pl -n',
        'license': 'MPL-2.0',
        'certificates': count,
        'sha256': digest(target),
        'path': '/etc/ssl/certs/ca-certificates.crt',
    }, indent=2) + '\n')


def tools():
    """pacman nativo para construir el repositorio (makepkg, repo-add, pacman).

    Usa las mismas fuentes verificadas de pacman y las bibliotecas de desarrollo
    del contenedor de compilación (libarchive, GPGME, curl, OpenSSL)."""
    p = next(p for p in PACKAGES if p['name'] == 'pacman')
    if digest(DOWNLOADS / p['archive']) != p['sha256']:
        raise RuntimeError('Ejecuta primero `build_package_manager.py sources`')
    # Enlazado con las bibliotecas de quien compila: se rehace si cambia el equipo
    # (contenedor de compilación o anfitrión Linux). El sufijo cambia con las
    # opciones de enlace para que un árbol anterior se recompile.
    builder = digest(Path('/etc/os-release').resolve()) + ' ' + p['sha256'] + ' rpath-origin'
    stamp = NATIVE / f'pacman-{p["version"]}.complete'
    if stamp.exists() and stamp.read_text().strip() == builder:
        return
    shutil.rmtree(NATIVE, ignore_errors=True)
    shutil.rmtree(WORK / 'objects/pacman-native', ignore_errors=True)
    sources = WORK / 'sources'
    sources.mkdir(parents=True, exist_ok=True)
    source = sources / f'pacman-{p["version"]}'
    if not (source / '.cairn-source-complete').exists():
        with tarfile.open(DOWNLOADS / p['archive']) as tar:
            tar.extractall(sources, filter='data')
        (source / '.cairn-source-complete').touch()
    build = WORK / 'objects/pacman-native'
    # Sin /usr/share/pkgconfig: bash-completion instalaría fuera de `native`.
    # `$ORIGIN/../lib`: los programas usan el libalpm recién compilado y no el del
    # equipo de compilación, que puede ser de otra versión (escribe claves que el
    # libalpm de la imagen no conoce).
    env = {**os.environ, 'PKG_CONFIG_SYSROOT_DIR': '', 'PKG_CONFIG_LIBDIR':
           '/usr/lib/pkgconfig:/usr/lib/x86_64-linux-gnu/pkgconfig',
           'LDFLAGS': '-Wl,-rpath,$ORIGIN/../lib'}
    options = [o for o in p['meson_options'] if not o.startswith(('-Dscriptlet-shell', '-Dldconfig'))]
    setup = ['meson', 'setup', str(build), str(source), f'--prefix={NATIVE}', '--libdir=lib',
             f'--sysconfdir={NATIVE}/etc', f'--localstatedir={NATIVE}/var', '--buildtype=release',
             *options]
    if (build / 'meson-private/coredata.dat').exists():
        setup.insert(2, '--reconfigure')
    for args in (setup, ['ninja', '-C', str(build)], ['ninja', '-C', str(build), 'install']):
        subprocess.run(args, cwd=ROOT, env=env, check=True)
    # El programa se enlaza con el libalpm de `native/lib`, no con el del anfitrión.
    shared = subprocess.run(['ldd', str(NATIVE / 'bin/pacman')], capture_output=True,
                            text=True, check=True).stdout
    alpm = next((Path(line.split('=>')[-1].split('(')[0].strip())
                 for line in shared.splitlines() if 'libalpm.so' in line), None)
    if alpm is None or alpm.resolve().parent != (NATIVE / 'lib').resolve():
        raise RuntimeError('pacman nativo enlazado con el libalpm del anfitrión')
    stamp.write_text(builder + '\n')


def main():
    parser = argparse.ArgumentParser(description='Gestor de paquetes pacman de CairnOS')
    parser.add_argument('action', choices=['sources', 'packages', 'tools'])
    args = parser.parse_args()
    for directory in (WORK, DOCS, DOWNLOADS):
        directory.mkdir(parents=True, exist_ok=True)
    # Firmas y sumas upstream se comprueban aquí; el motor común fija SHA-256/SHA-512,
    # registra el lock y extrae las licencias.
    graphics.PACKAGES = [{k: v for k, v in p.items() if k != 'sha256sum_url'} for p in PACKAGES]
    graphics.DOCS = DOCS
    graphics.CUSTOM_BUILDS.update(zstd=build_zstd, openssl=build_openssl, gnupg=build_gnupg)
    if args.action == 'sources':
        signers = verify_upstream()
        graphics.sources(verify_gpg=False)
        lock = json.loads((DOCS / 'sources.lock.json').read_text())
        for p in PACKAGES:
            lock[p['name']]['pgp_verified'] = True
            lock[p['name']]['signer_fingerprint'] = signers[p['name']]
            lock[p['name']]['upstream_sha256_verified'] = bool(p.get('sha256sum_url'))
        (DOCS / 'sources.lock.json').write_text(json.dumps(lock, indent=2, ensure_ascii=False) + '\n')
    elif args.action == 'tools':
        tools()
    else:
        for directory in (graphics.WORK, graphics.WORK / 'home', graphics.WORK / 'logs'):
            directory.mkdir(parents=True, exist_ok=True)
        graphics.packages()
        # Directorios de estado de pacman; los archivos libtool no van al sistema.
        for directory in ('var/lib/pacman', 'var/cache/pacman/pkg', 'etc/pacman.d'):
            (graphics.SYSROOT / directory).mkdir(parents=True, exist_ok=True)
        for archive in (graphics.SYSROOT / 'usr/lib').glob('*.la'):
            archive.unlink()
        # `unzip` es el de libarchive, que entiende las mismas opciones.
        unzip = graphics.SYSROOT / 'usr/bin/unzip'
        unzip.unlink(missing_ok=True)
        unzip.symlink_to('bsdunzip')
        ca_certificates()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
