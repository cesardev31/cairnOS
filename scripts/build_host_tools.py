#!/usr/bin/env python3
"""Herramientas de compilación construidas dentro de CairnOS.

Con ellas un equipo instalado compila y publica el escritorio sin tomar nada de
otra distribución. Son de quien compila: viven en `build/host` y no entran en el
sistema.

- `sources`: descarga y verifica (firma PGP y SHA-256 fijado).
- `rust`: Rust oficial, con la biblioteca estándar en fuentes (la pide build-std).
- `make`, `m4`: GNU, con el compilador cruzado. make se compila sin make.
- `toolchain`: binutils y GCC, compilados aquí por el primer GCC (`bootstrap.py`),
  que genera programas para la misma glibc que usa CairnOS.
- `scanner`: wayland-scanner, de la fuente de Wayland del sistema.
- `own`: las propias, escritas en Tarn (`tools/`).
- `adopt`: pone el GCC compilado aquí en `build/toolchain`, donde lo buscan todas
  las recetas. El anterior queda en `build/toolchain-seed`.
"""
import argparse
import os
import shutil
import subprocess
import sys
import tarfile
import tomllib
import json
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from bootstrap import DOWNLOADS, ROOT, SYSROOT, TARGET, digest, download, extract, run, save  # noqa: E402

CONFIG = json.loads((ROOT / 'config/host-tools-sources.json').read_text())
HOST = ROOT / 'build/host'
WORK = HOST / 'work'
BIN = HOST / 'bin'
CURRENT = ROOT / 'build/toolchain'
KEPT = ROOT / 'build/toolchain-seed'
SEED = KEPT if KEPT.exists() else CURRENT
NATIVE = HOST / 'toolchain'
DOCS = ROOT / 'docs/toolchain'
JOBS = os.cpu_count()


def environment(tools=None):
    """Solo lo compilado aquí y lo del propio CairnOS; nada de la sesión."""
    tools = tools or (NATIVE if (NATIVE / f'bin/{TARGET}-gcc').exists() else SEED)
    env = {'PATH': f'{WORK}/cc:{BIN}:/usr/bin:/bin', 'HOME': str(WORK), 'LC_ALL': 'C', 'TZ': 'UTC',
           'CONFIG_SITE': '/dev/null', 'MAKEINFO': 'true', 'CFLAGS': '-O2 -g0', 'CXXFLAGS': '-O2 -g0',
           'SOURCE_DATE_EPOCH': '1767225600'}
    # El primer GCC se compiló en otro equipo y necesita sus bibliotecas al lado.
    prefix = f'LD_LIBRARY_PATH={ROOT}/build/host-libs ' if tools == SEED else ''
    folder = WORK / 'cc'
    folder.mkdir(parents=True, exist_ok=True)
    for name, program in (('cc', 'gcc'), ('gcc', 'gcc'), ('g++', 'g++'), ('c++', 'g++'), ('cpp', 'cpp')):
        write(folder / name, f'{prefix}exec {tools}/bin/{TARGET}-{program} --sysroot={SYSROOT} "$@"')
    for name in ('ar', 'as', 'ld', 'nm', 'ranlib', 'strip', 'objcopy', 'objdump', 'readelf'):
        write(folder / name, f'{prefix}exec {tools}/bin/{TARGET}-{name} "$@"')
    return env


def write(path, command):
    path.unlink(missing_ok=True)
    path.write_text(f'#!/bin/sh\n{command}\n')
    path.chmod(0o755)


def gpg_verify(key, signature, signed, fingerprint=None):
    home = WORK / 'gnupg'
    home.mkdir(parents=True, exist_ok=True, mode=0o700)
    subprocess.run(['gpg', '--homedir', home, '--batch', '--quiet', '--import', key], check=False,
                   capture_output=True)
    done = subprocess.run(['gpg', '--homedir', home, '--batch', '--status-fd', '1', '--verify', signature, signed],
                          capture_output=True, text=True)
    valid = [line.split() for line in done.stdout.splitlines() if line.startswith('[GNUPG:] VALIDSIG ')]
    # El último campo es la huella de la clave principal; se pudo firmar con una subclave.
    if done.returncode or not valid or (fingerprint and valid[0][-1] != fingerprint):
        raise RuntimeError(f'Firma no válida: {signed.name}\n{done.stderr}')
    return valid[0][-1]


def rust_components():
    rust = CONFIG['rust']
    manifest = DOWNLOADS / Path(rust['manifest_url']).name
    packages = tomllib.loads(manifest.read_text())['pkg']
    for name in rust['components']:
        target = packages[name]['target']
        entry = target.get('x86_64-unknown-linux-gnu') or target['*']
        yield name, entry['xz_url'], entry['xz_hash']


def sources():
    records = {}
    rust = CONFIG['rust']
    manifest = DOWNLOADS / Path(rust['manifest_url']).name
    key = DOWNLOADS / Path(rust['signing_key_url']).name
    download(rust['signing_key_url'], key)
    download(rust['manifest_url'], manifest)
    download(rust['manifest_url'] + '.asc', DOWNLOADS / (manifest.name + '.asc'))
    signer = gpg_verify(key, DOWNLOADS / (manifest.name + '.asc'), manifest, rust['signer_fingerprint'])
    for name, url, sha in rust_components():
        archive = DOWNLOADS / Path(url).name
        download(url, archive)
        if digest(archive) != sha:
            raise RuntimeError(f'SHA-256 no coincide: {archive.name}')
        records[name] = {'url': url, 'sha256': sha, 'signer_fingerprint': signer, 'license': rust['license']}
        print('Verificado:', archive.name, flush=True)
    keyring = DOWNLOADS / 'gnu-keyring.gpg'
    download('https://ftp.gnu.org/gnu/gnu-keyring.gpg', keyring)
    for p in CONFIG['gnu']:
        archive, signature = DOWNLOADS / p['archive'], DOWNLOADS / (p['archive'] + '.sig')
        download(p['url'], archive)
        download(p['url'] + '.sig', signature)
        if digest(archive) != p['sha256']:
            raise RuntimeError(f'SHA-256 no coincide: {archive.name}')
        records[p['name']] = {**p, 'signer_fingerprint': gpg_verify(keyring, signature, archive)}
        print('Firma verificada:', archive.name, records[p['name']]['signer_fingerprint'], flush=True)
    save(DOCS / 'host-tools.lock.json', records)


def rust():
    target = HOST / 'rust'
    if target.exists():
        shutil.rmtree(target)
    target.mkdir(parents=True)
    unpacked = WORK / 'rust'
    for name, url, sha in rust_components():
        archive = DOWNLOADS / Path(url).name
        if digest(archive) != sha:
            raise RuntimeError(f'Fuente alterada: {archive.name}')
        shutil.rmtree(unpacked, ignore_errors=True)
        unpacked.mkdir(parents=True)
        subprocess.run(['tar', '-xJf', archive, '-C', unpacked, '--strip-components=1', '--no-same-owner'], check=True)
        for component in (unpacked / 'components').read_text().split():
            shutil.copytree(unpacked / component, target, symlinks=True, dirs_exist_ok=True,
                            ignore=shutil.ignore_patterns('manifest.in'))
    shutil.rmtree(unpacked)
    # build_compositor.py toma de aquí la dirección y el hash de rust-src.
    shutil.copy2(DOWNLOADS / Path(CONFIG['rust']['manifest_url']).name,
                 target / 'lib/rustlib/multirust-channel-manifest.toml')
    print(subprocess.check_output([target / 'bin/rustc', '--version'], text=True).strip(), flush=True)


def fresh(name):
    build = WORK / name
    shutil.rmtree(build, ignore_errors=True)
    build.mkdir(parents=True)
    log = WORK / f'{name}.log'
    log.unlink(missing_ok=True)
    return build, log


def gnu(name):
    p = next(p for p in CONFIG['gnu'] if p['name'] == name)
    archive = DOWNLOADS / p['archive']
    if digest(archive) != p['sha256']:
        raise RuntimeError(f'Fuente alterada: {archive.name}')
    build, log = fresh(name)
    with tarfile.open(archive) as tar:
        tar.extractall(build, filter='data')
    source = build / f'{name}-{p["version"]}'
    env = environment()
    options = ['--without-guile'] if name == 'make' else []
    run(['./configure', f'--prefix={HOST}', '--disable-nls', '--disable-dependency-tracking', *options], source, log, env)
    BIN.mkdir(exist_ok=True)
    if name == 'make':
        run(['sh', './build.sh'], source, log, env)
        shutil.copy2(source / 'make', BIN / 'make')
    else:
        run(['make', f'-j{JOBS}'], source, log, env)
        shutil.copy2(source / 'src/m4', BIN / 'm4')
    print('Compilado:', name, flush=True)


def toolchain():
    # Siempre con el primer compilador y en una carpeta aparte: si algo falla,
    # el que ya funciona sigue intacto.
    env = environment(SEED)
    shutil.rmtree(NATIVE, ignore_errors=True)
    (ROOT / 'build/bootstrap/sources').mkdir(parents=True, exist_ok=True)
    common = [f'--prefix={NATIVE}', f'--with-sysroot={SYSROOT}', f'--target={TARGET}',
              '--build=x86_64-pc-linux-gnu', '--host=x86_64-pc-linux-gnu', '--disable-nls', '--disable-werror']
    build, log = fresh('binutils')
    source = extract('binutils')
    run([source / 'configure', *common, '--enable-gprofng=no', '--enable-new-dtags',
         '--enable-default-hash-style=gnu', '--disable-gdb', '--without-debuginfod'], build, log, env)
    run(['make', f'-j{JOBS}'], build, log, env)
    run(['make', 'install'], build, log, env)
    print('Compilado: binutils', flush=True)
    build, log = fresh('gcc')
    source = extract('gcc')
    for name in ('gmp', 'mpfr', 'mpc'):
        link = source / name
        link.unlink(missing_ok=True)
        link.symlink_to(extract(name), target_is_directory=True)
    conf = source / 'gcc/config/i386/t-linux64'
    conf.write_text(conf.read_text().replace('m64=../lib64', 'm64=../lib'))
    # Las mismas opciones que el compilador del que sale (`gcc -v`).
    run([source / 'configure', *common, '--enable-languages=c,c++', '--disable-bootstrap', '--disable-multilib',
         '--enable-shared', '--enable-threads=posix', '--disable-libsanitizer', '--disable-libgomp',
         '--disable-libquadmath', '--disable-libvtv', '--without-isl'], build, log, env)
    # Lo que GCC compila para el sistema usa los binutils recién hechos.
    env['PATH'] = f'{NATIVE}/bin:' + env['PATH']
    run(['make', f'-j{JOBS}'], build, log, env)
    run(['make', 'install'], build, log, env)
    environment(NATIVE)
    print('Compilado: gcc', flush=True)


def scanner():
    env = environment()
    build, log = fresh('scanner')
    archive = DOWNLOADS / 'wayland-1.26.0.tar.xz'
    wayland = next(p for p in json.loads((ROOT / 'config/graphics-sources.json').read_text()) if p['name'] == 'wayland')
    if digest(archive) != wayland['sha256']:
        raise RuntimeError('Fuente alterada: wayland')
    with tarfile.open(archive) as tar:
        tar.extractall(build, filter='data')
    source = build / f'wayland-{wayland["version"]}'
    (build / 'config.h').write_text(f'#define WAYLAND_VERSION "{wayland["version"]}"\n#define HAVE_STRNDUP 1\n')
    # Meson genera la cabecera de versión; sin la validación DTD no hace falta libxml2.
    major, minor, micro = wayland['version'].split('.')
    header = (source / 'src/wayland-version.h.in').read_text()
    for key, value in (('MAJOR', major), ('MINOR', minor), ('MICRO', micro)):
        header = header.replace(f'@WAYLAND_VERSION_{key}@', value)
    (build / 'wayland-version.h').write_text(header.replace('@WAYLAND_VERSION@', wayland['version']))
    run(['cc', '-O2', '-D_GNU_SOURCE', '-include', build / 'config.h', f'-I{build}', f'-I{source}/src',
         source / 'src/scanner.c', source / 'src/wayland-util.c', '-lexpat', '-o', BIN / 'wayland-scanner'],
        build, log, env)
    print('Compilado: wayland-scanner', flush=True)


def own():
    env = environment()
    tarn = shutil.which('tarn') or str(Path.home() / '.local/bin/tarn')
    for name in ('fakeroot', 'gettext', 'ngettext', 'publish'):
        build, log = fresh(f'own-{name}')
        run([tarn, 'build', ROOT / f'tools/{name}/main.tarn', '-o', BIN / name], ROOT, log, env)
        print('Compilado:', name, flush=True)


def adopt():
    probe = subprocess.run([NATIVE / f'bin/{TARGET}-g++', f'--sysroot={SYSROOT}', '-x', 'c++', '-o', WORK / 'probe', '-'],
                           input='#include <iostream>\nint main() { std::cout << "ok"; }\n', text=True)
    if probe.returncode or subprocess.check_output([WORK / 'probe'], text=True) != 'ok':
        raise RuntimeError('El GCC compilado aquí no genera programas que funcionen')
    if not CURRENT.is_symlink():
        CURRENT.rename(KEPT)
        CURRENT.symlink_to(NATIVE.relative_to(CURRENT.parent))
    # Las recetas también llaman a estas dos por su nombre corto.
    for name in ('readelf', 'strip'):
        link = BIN / name
        link.unlink(missing_ok=True)
        link.symlink_to(Path('../toolchain/bin') / f'{TARGET}-{name}')
    print('En uso:', CURRENT, '->', NATIVE, flush=True)


def record():
    programs = [*sorted(p for p in BIN.iterdir() if p.is_file()),
                *(NATIVE / f'bin/{TARGET}-{n}' for n in ('gcc', 'g++', 'ld', 'as'))]
    save(DOCS / 'host-tools.json', {
        'system': dict(line.split('=', 1) for line in Path('/etc/os-release').read_text().replace('"', '').splitlines()
                       if '=' in line).get('NAME'),
        'compiler': subprocess.check_output([NATIVE / f'bin/{TARGET}-gcc', '--version'], text=True).splitlines()[0],
        'rust': subprocess.check_output([HOST / 'rust/bin/rustc', '--version'], text=True).strip(),
        'programs': {str(p.relative_to(HOST)): digest(p) for p in programs}})


STEPS = {'sources': sources, 'rust': rust, 'make': lambda: gnu('make'), 'm4': lambda: gnu('m4'),
         'toolchain': toolchain, 'scanner': scanner, 'own': own, 'adopt': adopt, 'record': record}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('steps', nargs='*', choices=[*STEPS, []], help='todos si no se indica ninguno')
    for directory in (WORK, BIN, DOWNLOADS, DOCS):
        directory.mkdir(parents=True, exist_ok=True)
    for name in parser.parse_args().steps or STEPS:
        STEPS[name]()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
