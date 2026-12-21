#!/usr/bin/env python3
"""Recetas de fuentes y compilación cruzada de la pila gráfica de CairnOS.

Sigue el patrón de `scripts/build_base.py`:
- `sources`: descarga, verifica hashes SHA-256/SHA-512 fijados (y firmas/checksums upstream),
  extrae licencias a `docs/graphics/licenses/` y actualiza `docs/graphics/sources.lock.json`.
- `packages`: prepara compilación cruzada con Meson/Autotools hacia `sysroot/` (para Linux).
"""
import argparse
import concurrent.futures
import datetime
import hashlib
import json
import os
from pathlib import Path
import shutil
import shlex
import subprocess
import tarfile

from bootstrap import digest, download, target_env, environment, extract, step

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/graphics'
DOCS = ROOT / 'docs/graphics'
DOWNLOADS = ROOT / 'downloads'
SYSROOT = ROOT / 'sysroot'
TARGET = 'x86_64-cairn-linux-gnu'
PACKAGES = json.loads((ROOT / 'config/graphics-sources.json').read_text())
# Recetas con sistema de compilación propio que registran otros scripts (p. ej. NSS).
CUSTOM_BUILDS = {}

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
    with (DOCS / 'packages.log').open('a') as summary:
        summary.write('\n$ ' + ' '.join(map(str, args)) + '\n')
        summary.write('returncode=' + str(result.returncode) + '\n')
        summary.write('\n'.join(log.read_text(errors='replace').splitlines()[-8:]) + '\n')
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
needs_exe_wrapper = true

[host_machine]
system = 'linux'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
"""
    )
    return cross_file


def compiler_runtime():
    """Completa C++ y los runtimes del target después del bootstrap de glibc."""
    def build_runtime(build, log):
        from bootstrap import run as bootstrap_run
        source = extract('gcc')
        env = environment()
        env['CXX'] = 'g++ -std=gnu++17'
        tools = ROOT / 'build/toolchain'
        bootstrap_run([source / 'configure', f'--prefix={tools}', f'--target={TARGET}',
                       f'--with-sysroot={SYSROOT}', '--enable-languages=c,c++',
                       '--disable-bootstrap', '--disable-multilib', '--disable-nls',
                       '--enable-shared', '--enable-threads=posix', '--disable-libsanitizer',
                       '--disable-libgomp', '--disable-libquadmath', '--disable-libvtv',
                       '--disable-werror'], build, log, env)
        bootstrap_run(['make', '-j4', 'all-gcc', 'all-target-libgcc', 'all-target-libstdc++-v3', 'all-target-libatomic'], build, log, env)
        bootstrap_run(['make', 'install-gcc', 'install-target-libgcc', 'install-target-libstdc++-v3', 'install-target-libatomic'], build, log, env)
        # Solo bibliotecas recién compiladas desde el GCC firmado, nunca las del host.
        # libatomic: la piden programas de fuera (Node.js oficial, por ejemplo).
        for pattern in ('libgcc_s.so*', 'libstdc++.so*', 'libatomic.so*'):
            for library in (build / TARGET).rglob(pattern):
                if library.parent.name != '.libs' and not pattern.startswith('libgcc_s'):
                    continue
                dest = SYSROOT / 'usr/lib' / library.name
                if dest.exists() or dest.is_symlink():
                    dest.unlink()
                if library.is_symlink():
                    dest.symlink_to(os.readlink(library))
                else:
                    shutil.copy2(library, dest)
    step('compiler-runtime', build_runtime)
    # Los símbolos quedan como caché de diagnóstico fuera de la imagen.
    symbols = WORK / 'symbols'
    symbols.mkdir(parents=True, exist_ok=True)
    tool = ROOT / 'build/toolchain/bin' / TARGET
    for name in ('libgcc_s.so.1', 'libstdc++.so.6', 'libatomic.so.1'):
        library = (SYSROOT / 'usr/lib' / name).resolve()
        sections = subprocess.check_output(['readelf', '-S', library], text=True)
        if '.debug_info' in sections:
            debug = symbols / (library.name + '.debug')
            subprocess.run([str(tool) + '-objcopy', '--only-keep-debug', library, debug], check=True)
            subprocess.run([str(tool) + '-strip', '--strip-debug', library], check=True)
            subprocess.run([str(tool) + '-objcopy', '--add-gnu-debuglink=' + str(debug), library], check=True)
    stamp = ROOT / 'build/bootstrap/stamps/compiler-runtime.json'
    (DOCS / 'compiler-runtime-validation.json').write_text(json.dumps({
        'passed': True, 'build': json.loads(stamp.read_text()),
        'libraries': {name: digest(SYSROOT / 'usr/lib' / name)
                      for name in ('libgcc_s.so.1', 'libstdc++.so.6', 'libatomic.so.1')},
    }, indent=2) + '\n')


def mesa_tools(source):
    """Generadores de shaders nativos, compilados de la misma fuente que Mesa."""
    build = WORK / 'objects/mesa-tools'
    native_env = {**os.environ, 'PKG_CONFIG_SYSROOT_DIR': '',
                  'PKG_CONFIG_LIBDIR': '/usr/lib/pkgconfig:/usr/share/pkgconfig:/usr/lib/x86_64-linux-gnu/pkgconfig'}
    llvm = shutil.which('llvm-config') or shutil.which('llvm-config-19')
    if not llvm:
        raise RuntimeError('El builder necesita LLVM/Clang y SPIRV-Tools para mesa_clc; no se instalan en el target')
    native_env['LLVM_CONFIG'] = llvm
    args = ['meson', 'setup', build, source, f'--prefix={WORK}/native', '--libdir=lib',
            '--buildtype=release', '--wrap-mode=nofallback', '-Dplatforms=',
            '-Dgallium-drivers=', '-Dvulkan-drivers=', '-Dmesa-clc=enabled',
            '-Dinstall-mesa-clc=true', '-Dllvm=enabled', '-Dshared-llvm=enabled',
            '-Dgles1=disabled', '-Dgles2=disabled', '-Dopengl=false', '-Degl=disabled',
            '-Dgbm=disabled', '-Dglx=disabled', '-Dglvnd=disabled', '-Dvideo-codecs=',
            '-Dzstd=disabled', '-Dbuild-tests=false', '-Dmicrosoft-clc=disabled']
    if (build / 'meson-private/coredata.dat').exists():
        args.insert(2, '--reconfigure')
    run(args, ROOT, 'mesa-tools', native_env)
    paths = ('src/compiler/clc/mesa_clc', 'src/compiler/spirv/vtn_bindgen2')
    run(['ninja', '-C', build, '-j4', *paths], ROOT, 'mesa-tools', native_env)
    destination = WORK / 'native/bin'
    destination.mkdir(parents=True, exist_ok=True)
    for path in paths:
        shutil.copy2(build / path, destination / Path(path).name)
    (DOCS / 'mesa-tools.json').write_text(json.dumps({
        'passed': True, 'scope': 'builder-only',
        'llvm_version': subprocess.check_output([llvm, '--version'], text=True).strip(),
        'mesa_source_sha256': next(p['sha256'] for p in PACKAGES if p['name'] == 'mesa'),
        'tools': {Path(path).name: digest(build / path) for path in paths},
    }, indent=2) + '\n')


def packages():
    """Compila e instala la pila gráfica en `sysroot/` (requiere host Linux + Meson/Ninja)."""
    if not (DOCS / 'sources.lock.json').exists():
        raise RuntimeError('Ejecuta primero `python3 scripts/build_graphics.py sources`')
    records = json.loads((DOCS / 'sources.lock.json').read_text())
    for tool in ('meson', 'ninja', 'pkg-config'):
        if not shutil.which(tool):
            raise RuntimeError('Falta herramienta del builder: ' + tool)
    if not (SYSROOT / 'usr/lib/libc.so').exists():
        raise RuntimeError('Construye primero el bootstrap y glibc')
    cross_file = write_meson_cross_file()
    native_pkg_config = WORK / 'native-pkg-config.sh'
    native_libdir = ':'.join((str(WORK / 'native/lib/pkgconfig'), '/usr/lib/pkgconfig',
                             '/usr/share/pkgconfig', '/usr/lib/x86_64-linux-gnu/pkgconfig'))
    native_pkg_config.write_text('#!/bin/sh\nexport PKG_CONFIG_SYSROOT_DIR=\n'
                                 'export PKG_CONFIG_PATH=\nexport PKG_CONFIG_LIBDIR=' +
                                 shlex.quote(native_libdir) + '\nexec /usr/bin/pkg-config "$@"\n')
    native_pkg_config.chmod(0o755)
    native_file = WORK / 'meson-native.ini'
    native_file.write_text(f"""[binaries]
c = 'gcc'
cpp = 'g++'
pkg-config = '{native_pkg_config}'
wayland-scanner = '{WORK}/native/bin/wayland-scanner'

[properties]
sys_root = ''
pkg_config_libdir = ['{WORK}/native/lib/pkgconfig', '/usr/lib/pkgconfig', '/usr/share/pkgconfig', '/usr/lib/x86_64-linux-gnu/pkgconfig']
""")

    for p in PACKAGES:
        name = p['name']
        archive = DOWNLOADS / p['archive']
        if digest(archive) != p['sha256'] or records[name]['sha256'] != p['sha256']:
            raise RuntimeError('Hash alterado o lock desactualizado: ' + name)
        stamp = WORK / (name + '.complete')
        recipe_hash = hashlib.sha256(json.dumps(p, sort_keys=True).encode() + Path(__file__).read_bytes()).hexdigest()
        if stamp.exists() and stamp.read_text().strip() == recipe_hash:
            continue

        if p.get('kind') == 'font':
            dest_dir = SYSROOT / 'usr/share/fonts/cairn'
            dest_dir.mkdir(parents=True, exist_ok=True)
            shutil.copy2(archive, dest_dir / p['archive'])
            stamp.write_text(recipe_hash + '\n')
            continue

        source_root = WORK / 'sources'
        source_root.mkdir(parents=True, exist_ok=True)
        with tarfile.open(archive) as tar:
            top = tar.getnames()[0].split('/')[0]
            source = source_root / top
            marker = source / '.cairn-source-complete'
            if not marker.exists():
                tar.extractall(source_root, filter='data')
                marker.touch()

        build = WORK / 'objects' / name
        build.mkdir(parents=True, exist_ok=True)
        env = target_env()
        env['HOME'] = str(WORK / 'home')
        env['CXX'] = f'{ROOT}/build/toolchain/bin/{TARGET}-g++ --sysroot={SYSROOT}'
        env['CXXFLAGS'] = '-O2 -g0'
        env['CPP'] = env['CC'] + ' -E'
        env['CXXCPP'] = env['CXX'] + ' -E'
        env['PKG_CONFIG_SYSROOT_DIR'] = str(SYSROOT)
        env['PKG_CONFIG_LIBDIR'] = f'{SYSROOT}/usr/lib/pkgconfig:{SYSROOT}/usr/share/pkgconfig'
        # Las herramientas del builder pueden vivir en un venv; las bibliotecas
        # del target siguen restringidas al sysroot por pkg-config y el compilador.
        env['PATH'] = str(WORK / 'native/bin') + ':' + str(ROOT / 'build/toolchain/bin') + ':' + os.environ['PATH']

        build_system = p.get('build_system', 'meson')
        if name == 'mesa':
            mesa_tools(source)
        if name == 'wayland':
            native_build = WORK / 'objects/wayland-scanner'
            host_env = {**os.environ, 'PKG_CONFIG_SYSROOT_DIR': '', 'PKG_CONFIG_LIBDIR':
                        '/usr/lib/pkgconfig:/usr/share/pkgconfig:/usr/lib/x86_64-linux-gnu/pkgconfig'}
            setup = ['meson', 'setup', str(native_build), str(source),
                     f'--prefix={WORK}/native', '--libdir=lib', '--buildtype=release',
                     '-Dlibraries=false', '-Dscanner=true', '-Ddocumentation=false',
                     '-Dtests=false', '-Ddtd_validation=false']
            if (native_build / 'meson-private/coredata.dat').exists():
                setup.insert(2, '--reconfigure')
            run(setup, ROOT, 'wayland-scanner', host_env)
            run(['ninja', '-C', native_build, '-j4'], ROOT, 'wayland-scanner', host_env)
            run(['ninja', '-C', native_build, 'install'], ROOT, 'wayland-scanner', host_env)
        if p.get('kind') == 'build-tool':
            host_env = {**os.environ, 'CFLAGS': '-O2 -g0', 'CXXFLAGS': '-O2 -g0 -std=gnu++17'}
            run([source / 'configure', f'--prefix={WORK}/native'], build, name, host_env)
            run(['make', '-j4'], build, name, host_env)
            run(['make', 'install'], build, name, host_env)
        elif build_system == 'meson':
            meson_args = [
                'meson',
                'setup',
                str(build),
                str(source),
                f'--cross-file={cross_file}',
                f'--native-file={native_file}',
                '--prefix=/usr',
                '--libdir=lib',
                '--sysconfdir=/etc',
                '--localstatedir=/var',
                '--wrap-mode=nofallback',
                '--buildtype=release',
                '-Ddebug=false',
                *p.get('meson_options', []),
            ]
            if (build / 'meson-private/coredata.dat').exists():
                meson_args.insert(2, '--reconfigure')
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
                    '--libdir=/usr/lib',
                    '--sysconfdir=/etc',
                    '--localstatedir=/var',
                    *p.get('configure_options', []),
                ],
                build,
                name,
                env,
            )
            run(['make', '-j4'], build, name, env)
            run(['make', f'DESTDIR={SYSROOT}', 'install'], build, name, env)
        elif build_system == 'zlib':
            env['CHOST'] = TARGET
            run([source / 'configure', '--prefix=/usr', '--libdir=/usr/lib'], build, name, env)
            run(['make', '-j4'], build, name, env)
            run(['make', f'DESTDIR={SYSROOT}', 'install'], build, name, env)
        elif build_system == 'libelf':
            run([source / 'configure', '--prefix=/usr', '--libdir=/usr/lib',
                 f'--host={TARGET}', '--build=x86_64-pc-linux-gnu', '--disable-nls',
                 '--disable-debuginfod', '--disable-libdebuginfod', '--disable-werror',
                 '--without-bzlib', '--without-lzma', '--without-zstd'], build, name, env)
            run(['make', '-C', 'lib', '-j4'], build, name, env)
            run(['make', '-C', 'libelf', '-j4'], build, name, env)
            run(['make', '-C', 'libelf', f'DESTDIR={SYSROOT}', 'install'], build, name, env)
        elif build_system in CUSTOM_BUILDS:
            CUSTOM_BUILDS[build_system](p, source, build, env)
        else:
            raise RuntimeError(f'Sistema de compilación no soportado: {build_system}')

        stamp.write_text(recipe_hash + '\n')

    (DOCS / 'packages-validation.json').write_text(json.dumps({
        'passed': True,
        'completed_at': datetime.datetime.now(datetime.timezone.utc).isoformat(),
        'packages': [p['name'] for p in PACKAGES],
        'sources_lock_sha256': digest(DOCS / 'sources.lock.json'),
        'sysroot': str(SYSROOT),
    }, indent=2) + '\n')


def main():
    global PACKAGES
    names = [p['name'] for p in PACKAGES]
    parser = argparse.ArgumentParser(
        description='Fuentes verificadas y compilación de la pila gráfica de CairnOS'
    )
    parser.add_argument('action', choices=['sources', 'packages', 'compiler-runtime'])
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
    elif args.action == 'packages':
        packages()
    else:
        compiler_runtime()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
