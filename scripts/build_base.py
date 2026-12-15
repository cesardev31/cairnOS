#!/usr/bin/env python3
"""Base persistente CairnOS; genera archivos de imagen, nunca particiones físicas."""
import argparse
import concurrent.futures
import hashlib
import json
import lzma
import os
from pathlib import Path
import shutil
import subprocess
import tarfile

from bootstrap import download, digest, environment, target_env

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/base'
DOCS = ROOT / 'docs/base'
SYSROOT = ROOT / 'sysroot'
TARGET = 'x86_64-cairn-linux-gnu'
PACKAGES = json.loads((ROOT / 'config/base-sources.json').read_text())


def run(args, cwd, name, env=None, input=None):
    log = WORK / 'logs' / (name + '.log')
    print('Ejecutando:', ' '.join(map(str, args)), flush=True)
    with log.open('a') as stream:
        stream.write('\n$ ' + ' '.join(map(str, args)) + '\n')
        stream.flush()
        result = subprocess.run(list(map(str, args)), cwd=cwd, env=env or target_env(), stdout=stream, stderr=subprocess.STDOUT, input=input, text=True)
    if result.returncode:
        print('\n'.join(log.read_text(errors='replace').splitlines()[-20:]))
        raise RuntimeError('Falló ' + name + '; consultar ' + str(log))


def sources():
    gnupg = ROOT / 'build/bootstrap/gnupg'
    keys = []
    if any(p['name'] == 'zsh' for p in PACKAGES):
        keys.append(('https://www.zsh.org/pub/zsh-keyring.asc', 'zsh-keyring.asc'))
    # Claves fuera del anillo GNU (kernel.org): se importan y su huella queda fijada.
    for p in PACKAGES:
        if 'signing_key' in p:
            keys.append((p['signing_key']['url'], p['signing_key']['fingerprint'] + '.asc'))
    for socket in gnupg.glob('S.*'):
        if socket.is_socket():
            socket.unlink()
    gpg_env = {**target_env(), 'GNUPGHOME': str(gnupg)}
    for url, name in keys:
        key = ROOT / 'downloads' / name
        download(url, key)
        log = WORK / 'logs/signatures.log'
        with log.open('a') as stream:
            stream.write('\n$ gpg --homedir ' + str(gnupg) + ' --batch --import ' + str(key) + '\n')
            result = subprocess.run(['gpg', '--homedir', str(gnupg), '--batch', '--import', str(key)],
                                    cwd=ROOT, env=gpg_env, stdout=stream, stderr=subprocess.STDOUT)
        if result.returncode:
            # Una clave auxiliar moderna del keyring puede no ser legible por
            # GPG antiguo; la verificación de cada firma abajo sigue siendo obligatoria.
            print('Aviso: el importador rechazó entradas auxiliares del keyring; se verificará cada firma.', flush=True)
    old = json.loads((DOCS / 'sources.lock.json').read_text()) if (DOCS / 'sources.lock.json').exists() else {}
    records = dict(old)
    def fetch(p):
        archive = ROOT / 'downloads' / p['url'].split('/')[-1]
        download(p.get('download_url', p['url']), archive)
        if p.get('verification') != 'pinned-sha256-and-sha512':
            download(p.get('signature_url', p['url'] + p['signature']), Path(str(archive) + p['signature']))
        return p, archive
    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        packages = list(pool.map(fetch, PACKAGES))
    for p, archive in packages:
        sha = digest(archive)
        if p['name'] in old and old[p['name']]['sha256'] != sha:
            raise RuntimeError('Fuente alterada: ' + p['name'])
        signature = Path(str(archive) + p['signature'])
        if p.get('verification') == 'pinned-sha256-and-sha512':
            with archive.open('rb') as stream:
                sha512 = hashlib.file_digest(stream, 'sha512').hexdigest()
            if sha != p['sha256'] or sha512 != p['sha512']:
                raise RuntimeError('No coincide la doble verificación de BusyBox.')
            records[p['name']] = {**p, 'verified': True, 'pgp_verified': False}
            valid = ['hashes SHA-256 y SHA-512 fijados']
        else:
            signed = archive
            if p.get('signature_uncompressed'):
                # kernel.org firma el .tar sin comprimir.
                signed = WORK / 'sources' / (archive.name.rsplit('.', 1)[0])
                with lzma.open(archive) as src, signed.open('wb') as dst:
                    shutil.copyfileobj(src, dst)
            result = subprocess.run(['gpg', '--homedir', str(gnupg), '--batch', '--status-fd', '1',
                                 '--verify', str(signature), str(signed)], capture_output=True, text=True)
            if signed != archive:
                signed.unlink()
            with (WORK / 'logs/signatures.log').open('a') as stream:
                stream.write(result.stdout + result.stderr)
            valid = [line.split()[2] for line in result.stdout.splitlines() if line.startswith('[GNUPG:] VALIDSIG ')]
            if result.returncode or not valid:
                raise RuntimeError('Firma no válida: ' + p['name'] + '\n' + result.stderr)
            expected = p.get('signing_key', {}).get('fingerprint')
            primary = [line.split()[-1] for line in result.stdout.splitlines() if line.startswith('[GNUPG:] VALIDSIG ')]
            if expected and expected not in valid + primary:
                raise RuntimeError('Firma de una clave inesperada: ' + p['name'])
            records[p['name']] = {**p, 'sha256': sha, 'signature_sha256': digest(signature),
                              'signer_fingerprint': valid[0], 'verified': True}
        source = WORK / 'sources' / f'{p["name"]}-{p["version"]}'
        if not source.exists():
            with tarfile.open(archive) as tar:
                tar.extractall(WORK / 'sources', filter='data')
        license_dir = DOCS / 'licenses' / p['name']
        license_dir.mkdir(parents=True, exist_ok=True)
        for pattern in ('COPYING*', 'LICENCE*', 'LICENSE*'):
            for path in source.glob(pattern):
                if path.is_file(): shutil.copy2(path, license_dir / path.name)
        print('Fuente verificada:', p['name'], valid[0], flush=True)
    (DOCS / 'sources.lock.json').write_text(json.dumps(records, indent=2) + '\n')


def packages():
    records = json.loads((DOCS / 'sources.lock.json').read_text())
    for p in PACKAGES:
        name = p['name']
        assert digest(ROOT / 'downloads' / p['url'].split('/')[-1]) == records[name]['sha256']
        stamp = WORK / (name + '.complete')
        # Las opciones forman parte del sello: cambiarlas recompila el paquete.
        options = ' '.join(p.get('configure_options', []) + p.get('programs', []))
        expected = records[name]['sha256'] + ('\n' + options if options else '') + '\n'
        if stamp.exists() and (not options or stamp.read_text() == expected): continue
        source = WORK / 'sources' / f'{name}-{p["version"]}'
        # Algunos paquetes (dhcpcd) solo se compilan dentro de su árbol de fuentes.
        build = source if p.get('in_tree') else WORK / 'objects' / name
        build.mkdir(parents=True, exist_ok=True)
        env = target_env()
        env['HOME'] = str(WORK / 'home')
        env['CFLAGS'] = '-O2 -g0 -fstack-protector-strong'
        env['CPPFLAGS'] = '-D_FORTIFY_SOURCE=2'
        env['LDFLAGS'] = '-Wl,-z,relro,-z,now'
        if name == 'busybox':
            target_cc = f'{ROOT}/build/toolchain/bin/{TARGET}-gcc --sysroot={SYSROOT}'
            run(['make', '-C', source, f'O={build}', f'CROSS_COMPILE={ROOT}/build/toolchain/bin/{TARGET}-',
                 f'CC={target_cc}', 'allnoconfig'], ROOT, name, env)
            config = (build / '.config').read_text()
            # Solo lo que aún usa la base: red (udhcpc, ifconfig, route) y hora (ntpd).
            # Login, registro y las herramientas de texto ya son componentes propios o GNU.
            options = ['BUSYBOX', 'DESKTOP', 'LONG_OPTS', 'SHOW_USAGE', 'FEATURE_VERBOSE_USAGE', 'LFS', 'MULTIUSER', 'PIE',
                       'IFCONFIG', 'FEATURE_IFCONFIG_STATUS',
                       'ROUTE', 'UDHCPC', 'FEATURE_UDHCPC_ARPING', 'FEATURE_UDHCPC_SANITIZEOPT',
                       'NTPD']
            for option in options:
                config = config.replace(f'# CONFIG_{option} is not set', f'CONFIG_{option}=y')
            (build / '.config').write_text(config)
            run(['make', '-C', source, f'O={build}', f'CROSS_COMPILE={ROOT}/build/toolchain/bin/{TARGET}-',
                 f'CC={target_cc}', 'oldconfig'], ROOT, name, env, input='\n' * 10000)
            run(['make', '-C', source, f'O={build}', f'CROSS_COMPILE={ROOT}/build/toolchain/bin/{TARGET}-',
                 f'CC={target_cc}', '-j4'], ROOT, name, env)
            shutil.copy2(build / 'busybox', SYSROOT / 'usr/bin/busybox')
            shutil.copy2(build / '.config', DOCS / 'busybox.config')
        elif name == 'iproute2':
            # Configure propio (no autoconf) y compilación en el árbol de fuentes.
            # Solo los programas de diagnóstico: `ip` (direcciones, rutas, enlaces) y `ss` (sockets).
            env['HOSTCC'] = 'gcc'
            run(['sh', 'configure', '--prefix=/usr'], source, name, env)
            run(['make', '-j4', 'SUBDIRS=lib ip misc', f'CC={env["CC"]}', 'HOSTCC=gcc'], source, name, env)
            for program, path in (('ip', 'ip/ip'), ('ss', 'misc/ss')):
                if program in p['programs']:
                    shutil.copy2(source / path, SYSROOT / 'usr/bin' / program)
                    (SYSROOT / 'usr/bin' / program).chmod(0o755)
        else:
            flags = [source / 'configure', '--prefix=/usr', f'--host={TARGET}', '--build=x86_64-pc-linux-gnu']
            if name == 'ncurses':
                flags += ['--with-shared', '--without-normal', '--without-debug', '--without-ada',
                          '--without-cxx', '--without-cxx-binding', '--enable-widec', '--without-tests',
                          '--without-progs', '--disable-db-install']
            elif name == 'zsh':
                flags += ['--enable-etcdir=/etc/zsh', '--disable-dynamic', '--enable-multibyte',
                          '--disable-gdbm', '--disable-pcre']
                env.update({'zsh_cv_sys_fifo': 'yes', 'zsh_cv_sys_link': 'yes', 'zsh_cv_sys_killesrch': 'yes',
                            'zsh_cv_sys_sigsuspend': 'yes', 'zsh_cv_sys_sigblocking': 'yes',
                            'zsh_cv_sys_siglist': 'yes', 'zsh_cv_sys_tcsetpgrp': 'yes'})
            else:
                flags += p.get('configure_options', [])
            # grep, awk y find eran enlaces a BusyBox: los sustituyen las versiones GNU.
            for command in ('grep', 'egrep', 'fgrep', 'awk', 'find', 'xargs', 'mount', 'umount', 'kill'):
                link = SYSROOT / 'usr/bin' / command
                if link.is_symlink() and os.readlink(link) == 'busybox':
                    link.unlink()
            run(flags, build, name, env)
            run(['make', '-j4'], build, name, env)
            run(['make', f'DESTDIR={SYSROOT}', 'install'], build, name, env)
            if name == 'ncurses':
                run(['tic', '-x', '-e', 'vt100,linux,xterm,xterm-256color', '-o', SYSROOT / 'usr/share/terminfo',
                     source / 'misc/terminfo.src'], ROOT, name, os.environ.copy())
        stamp.write_text(expected)


# Locales UTF-8 del sistema: neutro y el idioma por omisión del escritorio
# (español de Colombia, como `DEFAULTS` del prototipo).
LOCALES = (('C', 'C.UTF-8'), ('es_CO', 'es_CO.UTF-8'))


def locales():
    """Compila los locales con el `localedef` del sysroot y las fuentes de glibc verificadas."""
    glibc = ROOT / 'build/bootstrap/sources/glibc-2.42/localedata'
    if not (glibc / 'locales').is_dir():
        raise RuntimeError('Faltan las fuentes de glibc; ejecutar primero el bootstrap')
    output = SYSROOT / 'usr/lib/locale'
    output.mkdir(parents=True, exist_ok=True)
    env = {**environment(), 'I18NPATH': str(glibc)}
    for source, name in LOCALES:
        run([SYSROOT / 'usr/lib/ld-linux-x86-64.so.2', '--library-path', SYSROOT / 'usr/lib',
             SYSROOT / 'usr/bin/localedef', '--no-archive', '-i', glibc / 'locales' / source,
             '-f', glibc / 'charmaps/UTF-8', output / name], ROOT, 'locales', env)
    (DOCS / 'locales.json').write_text(json.dumps({
        'locales': [name for _, name in LOCALES],
        'path': '/usr/lib/locale',
        'source': 'glibc-2.42/localedata',
    }, indent=2) + '\n')


def main():
    global PACKAGES
    parser = argparse.ArgumentParser()
    parser.add_argument('action', choices=['sources', 'packages', 'locales'])
    parser.add_argument('--only', nargs='+', choices=[p['name'] for p in PACKAGES])
    args = parser.parse_args()
    if args.only:
        PACKAGES = [p for p in PACKAGES if p['name'] in args.only]
    for directory in (WORK, WORK / 'home', WORK / 'logs', WORK / 'sources', DOCS):
        directory.mkdir(parents=True, exist_ok=True)
    {'sources': sources, 'packages': packages, 'locales': locales}[args.action]()


if __name__ == '__main__':
    try: main()
    except (RuntimeError, subprocess.CalledProcessError) as error: raise SystemExit(str(error))
