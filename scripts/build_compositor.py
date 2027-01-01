#!/usr/bin/env python3
"""Compila el compositor y su cliente para el sysroot, incluyendo Rust std desde fuentes."""
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tomllib

from bootstrap import ROOT, SYSROOT, TARGET, TOOLS, digest, download

DOCS = ROOT / 'docs/graphics'
WORK = ROOT / 'build/graphics'
RUST_TARGET = 'x86_64-unknown-linux-gnu'


def run(command, env=None):
    with (DOCS / 'compositor-build.log').open('a') as log:
        log.write('$ ' + shlex.join(map(str, command)) + '\n')
        log.flush()
        subprocess.run(list(map(str, command)), cwd=ROOT, env=env, stdout=log, stderr=log, check=True)


def cargo_sources(env):
    command = ['cargo', 'tree', '--locked', '-p', 'cairn-compositor', '-p', 'cairn-wayland-check',
               '-p', 'cairn-shell', '-p', 'cairn-installer', '-p', 'xdg-desktop-portal-cairn',
               '-p', 'cairn-screencast', '-p', 'cairn-login', '--no-default-features',
               '--features', 'cairn-compositor/backend-drm,cairn-shell/wayland-layer-shell',
               '--target', RUST_TARGET, '--edges', 'normal,build', '--prefix', 'none', '--format', '{p}']
    tree = subprocess.check_output(command, cwd=ROOT, env=env, text=True)
    selected = {match.groups() for line in tree.splitlines()
                if (match := re.match(r'(\S+) v(\S+)', line))}
    registry = Path(env.get('CARGO_HOME', str(Path.home() / '.cargo'))) / 'registry'
    records = []
    supplements = {(p['name'], p['version']): p['licenses']
                   for p in json.loads((ROOT / 'config/graphics-cargo-licenses.json').read_text())}
    for package in tomllib.loads((ROOT / 'Cargo.lock').read_text())['package']:
        if (package['name'], package['version']) not in selected or not package.get('source', '').startswith('registry+'):
            continue
        name = package['name'] + '-' + package['version']
        source = next((registry / 'src').glob('*/' + name))
        archive = next((registry / 'cache').glob('*/' + name + '.crate'))
        if digest(archive) != package['checksum']:
            raise RuntimeError('Checksum incorrecto de crate: ' + name)
        metadata = tomllib.loads((source / 'Cargo.toml').read_text())['package']
        destination = DOCS / 'licenses/cargo' / name
        destination.mkdir(parents=True, exist_ok=True)
        files = []
        for path in source.iterdir():
            if path.is_file() and path.name.upper().startswith(('LICENSE', 'COPYING', 'COPYRIGHT', 'NOTICE')):
                shutil.copy2(path, destination / path.name)
                files.append(path.name)
        external = supplements.get((package['name'], package['version']), [])
        for item in external:
            path = destination / item['file']
            download(item['url'], path)
            if digest(path) != item['sha256']:
                raise RuntimeError('Licencia upstream alterada: ' + name)
            files.append(item['file'])
        declaration_only = not files
        if declaration_only:
            # Algunas publicaciones Cargo omiten el archivo legal. Conservar
            # su declaración exacta y los textos SPDX, sin inventar titulares.
            shutil.copy2(source / 'Cargo.toml', destination / 'LICENSE-DECLARATION.toml')
            files.append('LICENSE-DECLARATION.toml')
            for identifier in (metadata.get('license') or '').split(' OR '):
                standard = DOCS / 'licenses/rust' / (identifier + '.txt')
                if not standard.exists():
                    raise RuntimeError('Falta texto de licencia para ' + name + ': ' + identifier)
                filename = 'SPDX-' + identifier + '.txt'
                shutil.copy2(standard, destination / filename)
                files.append(filename)
            notice = destination / 'NOTICE.txt'
            notice.write_text('The upstream Cargo archive declares the license in LICENSE-DECLARATION.toml '
                              'but includes no standalone license file. SPDX files are standard license '
                              'templates; no copyright holder has been invented.\n')
            files.append(notice.name)
        records.append({**{k: package[k] for k in ('name', 'version', 'source')},
                        'sha256': package['checksum'], 'license': metadata.get('license'),
                        'license_files': sorted(set(files)), 'external_licenses': external,
                        'upstream_declaration_only': declaration_only})
    (DOCS / 'cargo-sources.lock.json').write_text(json.dumps(records, indent=2) + '\n')


def main():
    WORK.mkdir(parents=True, exist_ok=True)
    DOCS.mkdir(parents=True, exist_ok=True)
    (DOCS / 'compositor-build.log').write_text('')
    compiler = TOOLS / 'bin' / (TARGET + '-gcc')
    if not compiler.exists() or not (SYSROOT / 'usr/lib/libseat.so').exists():
        raise RuntimeError('Construye primero bootstrap, compiler-runtime y graphics-packages')
    rust_sysroot = Path(subprocess.check_output(['rustc', '--print', 'sysroot'], text=True).strip())
    source = rust_sysroot / 'lib/rustlib/src/rust/library'
    if not source.exists():
        raise RuntimeError('Falta rust-src de la toolchain activa: rustup component add rust-src')
    channel = rust_sysroot / 'lib/rustlib/multirust-channel-manifest.toml'
    manifest = tomllib.loads(channel.read_text())
    component = manifest['pkg']['rust-src']['target']['*']
    archive = ROOT / 'downloads' / Path(component['xz_url']).name
    download(component['xz_url'], archive)
    if digest(archive) != component['xz_hash']:
        raise RuntimeError('Hash incorrecto del archivo rust-src')
    licenses = DOCS / 'licenses/rust'
    licenses.mkdir(parents=True, exist_ok=True)
    shutil.copytree(rust_sysroot / 'share/doc/rust/licenses', licenses, dirs_exist_ok=True)
    for name in ('COPYRIGHT.html', 'COPYRIGHT-library.html'):
        path = rust_sysroot / 'share/doc/rust' / name
        if path.exists():
            shutil.copy2(path, licenses / name)
    linker = WORK / 'target-linker.sh'
    linker.write_text('#!/bin/sh\nexec ' + shlex.quote(str(compiler)) + ' --sysroot=' + shlex.quote(str(SYSROOT)) + ' "$@"\n')
    linker.chmod(0o755)
    env = {**os.environ,
           'RUSTC_BOOTSTRAP': '1',  # build-std sigue siendo una opción de Cargo inestable.
           'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER': str(linker),
           'PKG_CONFIG_ALLOW_CROSS': '1',
           'PKG_CONFIG_SYSROOT_DIR': str(SYSROOT),
           'PKG_CONFIG_LIBDIR': f'{SYSROOT}/usr/lib/pkgconfig:{SYSROOT}/usr/share/pkgconfig',
           'PKG_CONFIG_PATH': '',
           'CC_x86_64_unknown_linux_gnu': str(compiler),
           'CFLAGS_x86_64_unknown_linux_gnu': f'--sysroot={SYSROOT}',
           'CARGO_ENCODED_RUSTFLAGS': f'-Clink-arg=-Wl,-rpath-link,{SYSROOT}/usr/lib',
           'SOURCE_DATE_EPOCH': '1767225600'}
    run(['cargo', 'build', '--locked', '--release', '--target', RUST_TARGET,
         '-Zbuild-std=std,panic_abort', '--no-default-features', '--features',
         'cairn-compositor/backend-drm,cairn-wayland-check/font-check,cairn-shell/wayland-layer-shell',
         '-p', 'cairn-compositor', '-p', 'cairn-wayland-check', '-p', 'cairn-shell', '-p', 'cairn-installer',
         '-p', 'xdg-desktop-portal-cairn', '-p', 'cairn-screencast', '-p', 'cairn-login'], env)
    cargo_sources(env)
    installed = []
    for name in ('cairn-compositor', 'cairn-wayland-check', 'cairn-shell', 'cairn-onboarding', 'cairn-greeter', 'cairn-settings', 'cairn-monitor', 'cairn-calculator', 'cairn-games', 'cairn-console', 'cairn-notes', 'cairn-files', 'cairn-store',
                 'cairn-dialog', 'cairn-terminal', 'cairn-screencast', 'cairn-installer', 'xdg-desktop-portal-cairn', 'cairn-lock-auth', 'cairn-icon-theme'):
        binary = ROOT / 'build/cargo' / RUST_TARGET / 'release' / name
        dynamic = subprocess.check_output(['readelf', '-d', binary], text=True)
        if re.search(r'\((?:RPATH|RUNPATH)\)', dynamic):
            raise RuntimeError('Ruta de bibliotecas embebida en ' + name)
        needed = re.findall(r'\(NEEDED\).*?\[(.*?)\]', dynamic)
        for library in needed:
            if not (SYSROOT / 'usr/lib' / library).exists():
                raise RuntimeError(f'{name}: falta {library} en sysroot')
        # El portal lo arranca D-Bus; no es una orden para la terminal.
        dest = SYSROOT / ('usr/lib/cairn' if name in ('cairn-lock-auth', 'cairn-icon-theme') else 'usr/libexec' if name.startswith('xdg-') else 'usr/bin') / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(binary, dest)
        if name == 'cairn-lock-auth':
            dest.chmod(0o4755)  # comprueba la contraseña de quien lo ejecuta al desbloquear
        installed.append({'file': str(dest.relative_to(SYSROOT)), 'sha256': digest(dest), 'needed': needed})
    (DOCS / 'compositor-build.json').write_text(json.dumps({
        'passed': True, 'target': RUST_TARGET, 'binaries': installed,
        'rustc': subprocess.check_output(['rustc', '--version'], text=True).strip(),
        'rust_std': 'compiled-from-rust-src',
        'rust_source': {'url': component['xz_url'], 'sha256': digest(archive)},
        'cargo_lock_sha256': digest(ROOT / 'Cargo.lock'),
        'graphics_sources_lock_sha256': digest(DOCS / 'sources.lock.json'),
        'limits': ['ELF audit and compilation; runtime validation is recorded separately'],
    }, indent=2) + '\n')
    metadata = SYSROOT / 'usr/share/cairnos'
    metadata.mkdir(parents=True, exist_ok=True)
    for filename in ('sources.lock.json', 'cargo-sources.lock.json', 'compositor-build.json'):
        shutil.copy2(DOCS / filename, metadata / ('graphics-' + filename))
    shutil.copy2(source / 'Cargo.lock', metadata / 'rust-std-sources.lock')
    shutil.copytree(DOCS / 'licenses', SYSROOT / 'usr/share/licenses/graphics', dirs_exist_ok=True)


if __name__ == '__main__':
    main()
