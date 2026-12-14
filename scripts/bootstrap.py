#!/usr/bin/env python3
"""Bootstrap cruzado CairnOS. Instala únicamente en rutas del proyecto."""
import argparse
import concurrent.futures
import datetime
import hashlib
import json
import lzma
import os
import posixpath
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import sys
import tarfile
import time
import tomllib

ROOT = Path(__file__).resolve().parent.parent
CONFIG = json.loads((ROOT / 'config/bootstrap-sources.json').read_text())
PACKAGES = {p['name']: p for p in CONFIG['packages']}
TARGET = CONFIG['target']
WORK = ROOT / 'build/bootstrap'
TOOLS = ROOT / 'build/toolchain'
SYSROOT = ROOT / 'sysroot'
DOWNLOADS = ROOT / 'downloads'
DOCS = ROOT / 'docs/bootstrap'
LOCK = DOCS / 'sources.lock.json'
RESOURCES = tomllib.loads((ROOT / 'config/resources.toml').read_text())
JOBS = RESOURCES['build']['jobs']


def save(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + '.tmp')
    tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False) + '\n')
    tmp.replace(path)


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def environment():
    # Evitar flags, bibliotecas y toolchains de la sesión del host.
    return {'PATH': f'{TOOLS}/bin:/usr/bin:/bin', 'HOME': str(WORK / 'home'),
            'LC_ALL': 'C', 'LANG': 'C', 'TZ': 'UTC', 'CONFIG_SITE': '/dev/null',
            'MAKEFLAGS': f'-j{JOBS}', 'CFLAGS': '-O2 -g0', 'CXXFLAGS': '-O2 -g0',
            'SOURCE_DATE_EPOCH': '1767225600'}


def run(args, cwd, log, env=None, input=None):
    with log.open('a') as stream:
        stream.write('\n$ ' + ' '.join(map(str, args)) + '\n')
        stream.flush()
        result = subprocess.run(list(map(str, args)), cwd=cwd, env=env or environment(),
                                stdout=stream, stderr=subprocess.STDOUT, input=input, text=True)
    if result.returncode:
        print('\n'.join(log.read_text(errors='replace').splitlines()[-35:]), flush=True)
        raise RuntimeError(f'Falló {args[0]}; consultar {log}')


def download(url, destination):
    if destination.exists():
        return
    temp = destination.with_suffix(destination.suffix + '.partial')
    subprocess.run(['curl', '-fL', '--retry', '2', '--connect-timeout', '20',
                    '--max-time', '600', '--silent', '--show-error', url, '-o', str(temp)], check=True)
    temp.replace(destination)


def fetch():
    print('Descargando y verificando fuentes upstream…', flush=True)
    keyring = DOWNLOADS / 'gnu-keyring.gpg'
    download('https://ftp.gnu.org/gnu/gnu-keyring.gpg', keyring)
    gnupg = WORK / 'gnupg'
    gnupg.mkdir(mode=0o700, exist_ok=True)
    gnupg.chmod(0o700)
    log = WORK / 'logs/signatures.log'
    gpg = ['gpg', '--homedir', str(gnupg), '--batch']
    run(gpg + ['--import', str(keyring)], ROOT, log)
    kernel_key = DOWNLOADS / 'gregkh.asc'
    if not kernel_key.exists():
        download('https://keyserver.ubuntu.com/pks/lookup?op=get&search=0x647F28654894E3BD457199BE38DBBDC86092693E', kernel_key)
    keys = subprocess.check_output(gpg + ['--with-colons', '--show-keys', str(kernel_key)], text=True)
    if 'fpr:::::::::647F28654894E3BD457199BE38DBBDC86092693E:' not in keys:
        raise RuntimeError('La clave del kernel no coincide con el fingerprint fijado.')
    run(gpg + ['--import', str(kernel_key)], ROOT, log)

    def get(package):
        archive = DOWNLOADS / package['archive']
        sig = DOWNLOADS / (package['archive'] + '.sig')
        download(package['url'], archive)
        download(package.get('signature_url', package['url'] + '.sig'), sig)
        print('Descargado:', package['name'], flush=True)

    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        list(pool.map(get, CONFIG['packages']))
    previous = json.loads(LOCK.read_text()) if LOCK.exists() else {}
    records = {}
    for package in CONFIG['packages']:
        archive = DOWNLOADS / package['archive']
        signature = DOWNLOADS / (package['archive'] + '.sig')
        sha = digest(archive)
        if package['name'] in previous and previous[package['name']]['sha256'] != sha:
            raise RuntimeError('Cambio de hash respecto al lock: ' + package['name'])
        raw = None
        if package.get('signature_uncompressed'):
            raw = WORK / (package['archive'].removesuffix('.xz'))
            with lzma.open(archive, 'rb') as src, raw.open('wb') as dst:
                shutil.copyfileobj(src, dst)
        result = subprocess.run(gpg + ['--status-fd', '1', '--verify', str(signature), str(raw or archive)],
                                capture_output=True, text=True)
        with log.open('a') as stream:
            stream.write(result.stdout + result.stderr)
        if raw:
            raw.unlink()
        valid = [line.split()[2] for line in result.stdout.splitlines() if line.startswith('[GNUPG:] VALIDSIG ')]
        if result.returncode or not valid:
            raise RuntimeError(f'Firma no válida de {package["name"]}: {result.stderr}')
        records[package['name']] = {**package, 'sha256': sha, 'signature_sha256': digest(signature),
                                    'signer_fingerprint': valid[0], 'verified': True}
        print('Firma válida:', package['name'], valid[0], flush=True)
    save(LOCK, records)
    save(DOCS / 'trust-bootstrap.json', {
        'method': 'Claves upstream obtenidas por HTTPS (TOFU); fingerprints y SHA-256 fijados en sources.lock.json.',
        'gnu_keyring_sha256': digest(keyring), 'kernel_primary_fingerprint': '647F28654894E3BD457199BE38DBBDC86092693E'})


def extract(name):
    package = PACKAGES[name]
    if not LOCK.exists():
        raise RuntimeError('Primero ejecutar fetch para verificar las fuentes.')
    record = json.loads(LOCK.read_text())[name]
    archive = DOWNLOADS / package['archive']
    if digest(archive) != record['sha256']:
        raise RuntimeError('Fuente alterada: ' + name)
    dest = WORK / 'sources' / f'{name}-{package["version"]}'
    if not dest.exists():
        print('Extrayendo:', name, flush=True)
        with tarfile.open(archive) as tar:
            if sys.version_info >= (3, 12):
                tar.extractall(WORK / 'sources', filter='data')
            else:
                destination = WORK / 'sources'
                for member in tar.getmembers():
                    member_path = PurePosixPath(member.name)
                    if member_path.is_absolute() or '..' in member_path.parts:
                        raise RuntimeError(f'Miembro fuera de fuentes: {member.name}')
                    if member.issym() or member.islnk():
                        link = PurePosixPath(member.linkname)
                        if link.is_absolute():
                            raise RuntimeError(f'Enlace fuera de fuentes: {member.name}')
                        if member.issym():
                            resolved_link = posixpath.normpath(posixpath.join(
                                posixpath.dirname(member.name), member.linkname))
                        else:
                            resolved_link = posixpath.normpath(member.linkname)
                        archive_root = member.name.split('/', 1)[0]
                        if resolved_link != archive_root and not resolved_link.startswith(archive_root + '/'):
                            raise RuntimeError(f'Enlace fuera de fuentes: {member.name}')
                tar.extractall(destination)
    licenses = DOCS / 'licenses' / name
    licenses.mkdir(parents=True, exist_ok=True)
    for pattern in ('COPYING*', 'LICENSE*', 'COPYRIGHT*'):
        for source in dest.glob(pattern):
            if source.is_file():
                shutil.copy2(source, licenses / source.name)
    if name == 'linux':
        for relative in ('LICENSES/preferred/GPL-2.0', 'LICENSES/exceptions/Linux-syscall-note'):
            shutil.copy2(dest / relative, licenses / Path(relative).name)
    return dest


def step(name, action):
    stamp = WORK / 'stamps' / (name + '.json')
    if stamp.exists():
        print('Ya construido:', name, flush=True)
        return
    if shutil.disk_usage(ROOT).free < RESOURCES['build']['minimum_host_free_gib'] * 1024**3:
        raise RuntimeError('Espacio libre por debajo del mínimo configurado.')
    # El límite corresponde al workspace, no a todo el disco del anfitrión.
    used_kib = int(subprocess.check_output(['du', '-sk', str(ROOT)], text=True).split()[0])
    if used_kib > RESOURCES['build']['workspace_budget_gib'] * 1024**2:
        raise RuntimeError('El trabajo excede el presupuesto de almacenamiento configurado.')
    print('Construyendo:', name, flush=True)
    started = time.monotonic()
    build = WORK / 'objects' / name
    build.mkdir(parents=True, exist_ok=True)
    log = WORK / 'logs' / (name + '.log')
    action(build, log)
    save(stamp, {'step': name, 'seconds': round(time.monotonic() - started, 2),
                 'completed_at': datetime.datetime.now(datetime.timezone.utc).isoformat(),
                 'sources_lock_sha256': digest(LOCK)})
    print('Completado:', name, flush=True)


def binutils(build, log):
    src = extract('binutils')
    run([src / 'configure', f'--prefix={TOOLS}', f'--with-sysroot={SYSROOT}', f'--target={TARGET}',
         '--disable-nls', '--enable-gprofng=no', '--disable-werror', '--enable-new-dtags',
         '--enable-default-hash-style=gnu', '--disable-gdb'], build, log)
    run(['make'], build, log)
    run(['make', 'install'], build, log)


def gcc(build, log):
    src = extract('gcc')
    for dep in ('gmp', 'mpfr', 'mpc'):
        link = src / dep
        if not link.exists():
            link.symlink_to(extract(dep), target_is_directory=True)
    conf = src / 'gcc/config/i386/t-linux64'
    conf.write_text(conf.read_text().replace('m64=../lib64', 'm64=../lib'))
    env = environment()
    # GCC 16 del host usa C++20 por defecto; GCC 15 requiere C++17 en libcody.
    env['CXX'] = 'g++ -std=gnu++17'
    run([src / 'configure', f'--target={TARGET}', f'--prefix={TOOLS}', f'--with-sysroot={SYSROOT}',
         '--with-glibc-version=2.42', '--with-newlib', '--without-headers', '--enable-default-pie',
         '--enable-default-ssp', '--disable-nls', '--disable-shared', '--disable-multilib',
         '--disable-threads', '--disable-libatomic', '--disable-libgomp', '--disable-libquadmath',
         '--disable-libssp', '--disable-libvtv', '--disable-libstdcxx', '--enable-languages=c',
         '--disable-bootstrap', '--disable-werror'], build, log, env)
    run(['make', 'all-gcc', 'all-target-libgcc'], build, log, env)
    run(['make', 'install-gcc', 'install-target-libgcc'], build, log, env)
    libgcc = subprocess.check_output([str(TOOLS / 'bin' / (TARGET + '-gcc')), '-print-libgcc-file-name'],
                                    env=environment(), text=True).strip()
    (Path(libgcc).parent / 'include/limits.h').write_text(''.join((src / 'gcc' / f).read_text()
                                                              for f in ('limitx.h', 'glimits.h', 'limity.h')))


def headers(build, log):
    src = extract('linux')
    run(['make', '-C', src, f'O={build}', 'ARCH=x86', 'headers_install', f'INSTALL_HDR_PATH={SYSROOT}/usr'], ROOT, log)


def target_env():
    env = environment()
    env.update({key: str(TOOLS / 'bin' / f'{TARGET}-{value}') for key, value in
                (('AR', 'ar'), ('RANLIB', 'ranlib'), ('STRIP', 'strip'))})
    env['CC'] = f'{TOOLS}/bin/{TARGET}-gcc --sysroot={SYSROOT}'
    env['CFLAGS'] = f'-O2 -g0 --sysroot={SYSROOT}'
    env['CXX'] = 'false'
    env['PKG_CONFIG_LIBDIR'] = str(SYSROOT / 'usr/lib/pkgconfig')
    env['PKG_CONFIG_SYSROOT_DIR'] = str(SYSROOT)
    return env


def glibc(build, log):
    src = extract('glibc')
    (build / 'configparms').write_text('rootsbindir=/usr/sbin\n')
    build_triplet = subprocess.check_output(['sh', str(src / 'scripts/config.guess')], text=True).strip()
    env = target_env()
    # Aún no hay runtime C++ objetivo: no detectar el g++ del host como si lo fuera.
    env['CXX'] = 'false'
    run([src / 'configure', '--prefix=/usr', f'--host={TARGET}', f'--build={build_triplet}',
         '--disable-nscd', '--disable-werror', '--enable-kernel=5.4',
         f'--with-headers={SYSROOT}/usr/include', 'libc_cv_slibdir=/usr/lib'], build, log, env)
    run(['make'], build, log, env)
    run(['make', f'DESTDIR={SYSROOT}', 'install'], build, log, env)


def bash(build, log):
    src = extract('bash')
    env = target_env()
    env['bash_cv_strtold_broken'] = 'no'
    run([src / 'configure', '--prefix=/usr', f'--host={TARGET}', '--build=' +
         subprocess.check_output(['sh', str(src / 'support/config.guess')], text=True).strip(),
         f'CC={env["CC"]}', f'CFLAGS={env["CFLAGS"]}',
         '--without-bash-malloc', '--disable-nls', '--disable-readline'], build, log, env)
    run(['make'], build, log, env)
    run(['make', f'DESTDIR={SYSROOT}', 'install'], build, log, env)
    link = SYSROOT / 'usr/bin/sh'
    if not link.exists():
        link.symlink_to('bash')


def coreutils(build, log):
    src = extract('coreutils')
    env = target_env()
    run([src / 'configure', '--prefix=/usr', f'--host={TARGET}', '--build=' +
         subprocess.check_output(['sh', str(src / 'build-aux/config.guess')], text=True).strip(),
         f'CC={env["CC"]}', f'CFLAGS={env["CFLAGS"]}',
         '--disable-nls', '--without-gmp', '--without-libcap', '--without-libacl', '--without-selinux',
         '--enable-no-install-program=kill,uptime'], build, log, env)
    run(['make'], build, log, env)
    run(['make', f'DESTDIR={SYSROOT}', 'install'], build, log, env)


def finalize(build, log):
    (SYSROOT / 'etc/os-release').write_text('NAME="CairnOS"\nID=cairnos\n'
                                           'PRETTY_NAME="CairnOS (bootstrap)"\nBUILD_ID=bootstrap\n')
    license_dir = SYSROOT / 'usr/share/licenses'
    shutil.copytree(DOCS / 'licenses', license_dir, dirs_exist_ok=True)
    metadata = SYSROOT / 'usr/share/cairnos'
    metadata.mkdir(parents=True, exist_ok=True)
    shutil.copy2(LOCK, metadata / 'sources.lock.json')
    shutil.copy2(ROOT / 'config/bootstrap-sources.json', metadata / 'bootstrap-sources.json')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('action', choices=['fetch', 'build'])
    args = parser.parse_args()
    if os.getuid() == 0:
        raise RuntimeError('Ejecutar como usuario normal; no requiere sudo.')
    for directory in (WORK / 'home', WORK / 'logs', WORK / 'sources', WORK / 'stamps', TOOLS, DOWNLOADS, DOCS):
        directory.mkdir(parents=True, exist_ok=True)
    for name in ('bin', 'lib', 'sbin'):
        (SYSROOT / 'usr' / name).mkdir(parents=True, exist_ok=True)
        link = SYSROOT / name
        if not link.exists():
            link.symlink_to(f'usr/{name}', target_is_directory=True)
    if not (SYSROOT / 'lib64').exists():
        (SYSROOT / 'lib64').symlink_to('usr/lib', target_is_directory=True)
    for directory in ('etc', 'tmp', 'var', 'dev', 'proc', 'sys'):
        (SYSROOT / directory).mkdir(exist_ok=True)
    (SYSROOT / 'tmp').chmod(0o1777)
    if args.action == 'fetch':
        fetch()
    else:
        for name, action in [('binutils', binutils), ('gcc', gcc), ('headers', headers),
                             ('glibc', glibc), ('bash', bash), ('coreutils', coreutils),
                             ('finalize', finalize)]:
            step(name, action)


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
