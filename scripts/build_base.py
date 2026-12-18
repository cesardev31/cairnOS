#!/usr/bin/env python3
"""Base persistente CairnOS; genera archivos de imagen, nunca particiones físicas."""
import argparse
import concurrent.futures
from fnmatch import fnmatch
import hashlib
import json
import lzma
import os
from pathlib import Path
import re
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
    # Solo las fuentes actuales: un paquete retirado sale del manifiesto (con
    # `--only` se comprueba una parte, pero el registro sigue siendo de todas).
    names = {p['name'] for p in json.loads((ROOT / 'config/base-sources.json').read_text())}
    records = {name: record for name, record in old.items() if name in names}
    def fetch(p):
        archive = ROOT / 'downloads' / p['url'].split('/')[-1]
        download(p.get('download_url', p['url']), archive)
        download(p.get('signature_url', p['url'] + p['signature']), Path(str(archive) + p['signature']))
        return p, archive
    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        packages = list(pool.map(fetch, PACKAGES))
    for p, archive in packages:
        sha = digest(archive)
        if p['name'] in old and old[p['name']]['sha256'] != sha:
            raise RuntimeError('Fuente alterada: ' + p['name'])
        signature = Path(str(archive) + p['signature'])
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
        # Una selección ampliada también debe extraerse en árboles ya construidos.
        selection = WORK / (p['name'] + '.members')
        selected = json.dumps(p.get('members', []))
        if not source.exists() or (p.get('members') and
                (not selection.exists() or selection.read_text() != selected)):
            with tarfile.open(archive) as tar:
                # De las colecciones enormes solo se extrae lo que usa el sistema.
                wanted = [f'{p["name"]}-{p["version"]}/{pattern}' for pattern in p.get('members', [])]
                members = [m for m in tar if any(fnmatch(m.name, w) for w in wanted)] if wanted else None
                # tzdata no trae carpeta propia dentro del archivo.
                tar.extractall(source if p.get('flat_archive') else WORK / 'sources', members, filter='data')
            if wanted:
                selection.write_text(selected)
        license_dir = DOCS / 'licenses' / p['name']
        license_dir.mkdir(parents=True, exist_ok=True)
        for pattern in ('COPYING*', 'LICENCE*', 'LICENSE*', 'LICENSES/*'):
            for path in source.glob(pattern):
                if path.is_file(): shutil.copy2(path, license_dir / path.name)
        print('Fuente verificada:', p['name'], valid[0], flush=True)
    (DOCS / 'sources.lock.json').write_text(json.dumps(records, indent=2) + '\n')


# Programas retirados de la base: se borran del sysroot para que no lleguen a la imagen.
RETIRED = ('busybox',)


def packages():
    records = json.loads((DOCS / 'sources.lock.json').read_text())
    for name in RETIRED:
        (SYSROOT / 'usr/bin' / name).unlink(missing_ok=True)
    for p in PACKAGES:
        name = p['name']
        assert digest(ROOT / 'downloads' / p['url'].split('/')[-1]) == records[name]['sha256']
        stamp = WORK / (name + '.complete')
        # Las opciones forman parte del sello: cambiarlas recompila el paquete.
        options = ' '.join(p.get('configure_options', []) + p.get('programs', []))
        if name == 'linux-firmware':
            options = json.dumps(p['members']) + digest(ROOT / 'build/kernel/modules.builtin.modinfo') + digest(Path(__file__))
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
        if name == 'tzdata':
            zones(source)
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
        elif name == 'linux-firmware':
            firmware(source)
        elif name == 'wireless-regdb':
            # Sin comprimir: el kernel la pide antes de montar la raíz.
            (SYSROOT / 'usr/lib/firmware').mkdir(parents=True, exist_ok=True)
            for file in ('regulatory.db', 'regulatory.db.p7s'):
                shutil.copy2(source / file, SYSROOT / 'usr/lib/firmware' / file)
        elif name == 'wpa_supplicant':
            # Sin `configure`: sus opciones van en un archivo `.config`.
            lines = [f'CONFIG_{o}' if '=' in o else f'CONFIG_{o}=y' for o in p['configure_options']]
            (source / 'wpa_supplicant/.config').write_text('\n'.join(lines) + '\n')
            # Interpreta como root lo que llega por la radio: direcciones al azar.
            env['EXTRA_CFLAGS'] = env['CPPFLAGS'] + ' -fPIE'
            env['LDFLAGS'] += ' -pie'
            run(['make', '-C', 'wpa_supplicant', 'clean'], source, name, env)
            run(['make', '-C', 'wpa_supplicant', '-j4', *p['programs'], f'CC={env["CC"]}'], source, name, env)
            for program in p['programs']:
                shutil.copy2(source / 'wpa_supplicant' / program, SYSROOT / 'usr/bin' / program)
        elif name == 'bzip2':
            # Sin `configure`; basta el programa, que reconoce los otros dos nombres.
            run(['make', '-j4', 'bzip2', f'CC={env["CC"]}', f'CFLAGS={env["CFLAGS"]} {env["CPPFLAGS"]} -D_FILE_OFFSET_BITS=64',
                 f'LDFLAGS={env["LDFLAGS"]}'], source, name, env)
            shutil.copy2(source / 'bzip2', SYSROOT / 'usr/bin/bzip2')
            for link in ('bunzip2', 'bzcat'):
                (SYSROOT / 'usr/bin' / link).unlink(missing_ok=True)
                (SYSROOT / 'usr/bin' / link).symlink_to('bzip2')
        else:
            flags = [source / 'configure', '--prefix=/usr', f'--host={TARGET}', '--build=x86_64-pc-linux-gnu']
            if name == 'ncurses':
                flags += ['--with-shared', '--without-normal', '--without-debug', '--without-ada',
                          '--without-cxx', '--without-cxx-binding', '--enable-widec', '--without-tests',
                          '--disable-db-install']
            elif name == 'zsh':
                flags += ['--enable-etcdir=/etc/zsh', '--disable-dynamic', '--enable-multibyte',
                          '--disable-gdbm', '--disable-pcre']
                env.update({'zsh_cv_sys_fifo': 'yes', 'zsh_cv_sys_link': 'yes', 'zsh_cv_sys_killesrch': 'yes',
                            'zsh_cv_sys_sigsuspend': 'yes', 'zsh_cv_sys_sigblocking': 'yes',
                            'zsh_cv_sys_siglist': 'yes', 'zsh_cv_sys_tcsetpgrp': 'yes'})
            else:
                flags += p.get('configure_options', [])
            run(flags, build, name, env)
            if name == 'util-linux':
                # Con `--disable-all-programs`, estos programas no tienen opción propia para
                # volver a activarse: se encienden en sus condiciones de compilación.
                status = build / 'config.status'
                text = status.read_text()
                for program in p['programs']:
                    key = f'S["BUILD_{program.upper()}'
                    assert f'{key}_TRUE"]="#"' in text, f'util-linux no conoce {program}'
                    text = text.replace(f'{key}_TRUE"]="#"', f'{key}_TRUE"]=""')
                    text = text.replace(f'{key}_FALSE"]=""', f'{key}_FALSE"]="#"')
                status.write_text(text)
                run(['sh', 'config.status'], build, name, env)
            extra = []
            if name == 'file':
                # La base de tipos la compila el propio programa, con la libc del sysroot.
                extra = [f'FILE_COMPILE={SYSROOT}/usr/lib/ld-linux-x86-64.so.2 --library-path '
                         f'{build}/src/.libs:{SYSROOT}/usr/lib {build}/src/.libs/file', 'FILE_COMPILE_DEP=']
            if name == 'psmisc':
                # Solo busca las variantes sin caracteres anchos; la del sistema es `ncursesw`.
                extra = ['src_pstree_LDADD=-lncursesw']
            run(['make', '-j4', *extra], build, name, env)
            run(['make', f'DESTDIR={SYSROOT}', *extra, 'install'], build, name, env)
            if name == 'libnl':
                # Solo la base y la familia genérica, que es por donde se habla con el Wi-Fi.
                for path in (SYSROOT / 'usr/lib').glob('libnl-*'):
                    if not path.name.startswith(('libnl-3.', 'libnl-genl-3.')):
                        path.unlink()
            if name == 'less':
                # Llamado `more`, less se comporta como tal.
                (SYSROOT / 'usr/bin/more').unlink(missing_ok=True)
                (SYSROOT / 'usr/bin/more').symlink_to('less')
            if name == 'ncurses':
                # Solo `clear`, `tput` y `reset`/`tset` para la terminal; el resto
                # de programas (tic, infocmp…) no se usa en el sistema.
                for program in ('tic', 'infocmp', 'toe', 'tabs', 'captoinfo', 'infotocap'):
                    (SYSROOT / 'usr/bin' / program).unlink(missing_ok=True)
                run(['tic', '-x', '-e', 'vt100,linux,xterm,xterm-256color', '-o', SYSROOT / 'usr/share/terminfo',
                     source / 'misc/terminfo.src'], ROOT, name, os.environ.copy())
        stamp.write_text(expected)


def firmware(source):
    """Firmware que piden los controladores del kernel construido, comprimido con XZ
    tal como lo lee el kernel (CRC32 y diccionario de 2 MiB)."""
    builtin = ROOT / 'build/kernel/modules.builtin.modinfo'
    if not builtin.exists():
        raise RuntimeError('Primero construir el kernel: de él sale la lista de firmware.')
    entries = builtin.read_bytes().decode(errors='replace').split('\0')
    names = {e.split('firmware=', 1)[1] for e in entries if '.firmware=' in e}
    links = {}
    whence = (source / 'WHENCE').read_text()
    for line in whence.splitlines():
        if line.startswith('Link:'):
            link, target = line[5:].split('->')
            links[link.strip()] = target.strip()
    output = SYSROOT / 'usr/lib/firmware'
    for directory in ('amdgpu', 'i915', 'rtl_nic', 'intel/iwlwifi', 'rtl_bt', 'mediatek', 'qca'):
        shutil.rmtree(output / directory, ignore_errors=True)
    for old in output.glob('intel/ibt-*'):
        old.unlink()
    for old in output.glob('iwlwifi-*'):
        old.unlink()
    families = ('amdgpu/', 'i915/', 'rtl_nic/', 'iwlwifi-', 'intel/iwlwifi/')
    wanted = {n for n in names if n.startswith(families)}
    # AMDGPU también construye nombres durante el arranque (p. ej. los ASD
    # del PSP). Incluye las variantes publicadas con la licencia de Radeon.
    if any(n.startswith('amdgpu/') for n in wanted):
        radeon = whence.split('Driver: amdgpu - AMD Radeon', 1)[1].split('Licence:', 1)[0]
        wanted.update(line.split()[1] for line in radeon.splitlines()
                      if line.startswith(('File: amdgpu/', 'Link: amdgpu/')))
    # Bluetooth: los controladores arman el nombre con la versión que les da el
    # chip al arrancar (`intel/ibt-0040-0041.sfi`), así que no lo declaran. Van
    # todos los de los adaptadores que maneja btusb/btintel_pcie.
    bluetooth = ('intel/ibt-', 'rtl_bt/', 'mediatek/BT_RAM_CODE_', 'qca/')
    wanted |= {str(f.relative_to(source)) for f in source.rglob('*')
               if (f.is_file() or f.is_symlink()) and str(f.relative_to(source)).startswith(bluetooth)}
    wanted |= {link for link in links if link.startswith(bluetooth)}
    # Las radios AX210 y posteriores leen además su tabla de plataforma.
    wanted |= {re.sub(r'-c?\d+\.ucode$', '.pnvm', n) for n in wanted if n.endswith('.ucode')}
    installed, missing = [], []
    for name in sorted(wanted):
        real = name
        while real in links and not (source / real).is_file():
            real = os.path.normpath(os.path.join(os.path.dirname(real), links[real]))
        if not (source / real).is_file() and (api := re.fullmatch(r'(.+-)(c?)(\d+)\.ucode', name)):
            # El controlador pide la versión más alta y acepta las anteriores.
            prefix, letter, top = api.group(1), api.group(2), int(api.group(3))
            pattern = re.compile(re.escape(os.path.basename(prefix)) + letter + r'(\d+)\.ucode')
            offered = [(int(m.group(1)), n) for n in [*links, *(str(f.relative_to(source)) for f in source.rglob('*.ucode'))]
                       if (m := pattern.fullmatch(os.path.basename(n))) and int(m.group(1)) <= top]
            if offered:
                name = os.path.join(os.path.dirname(name), os.path.basename(max(offered)[1]))
                real = name
                while real in links and not (source / real).is_file():
                    real = os.path.normpath(os.path.join(os.path.dirname(real), links[real]))
        if not (source / real).is_file():
            if not name.endswith('.pnvm'):
                missing.append(name)
            continue
        target = output / (real + '.xz')
        if not target.exists():
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(lzma.compress((source / real).read_bytes(), check=lzma.CHECK_CRC32,
                                             filters=[{'id': lzma.FILTER_LZMA2, 'preset': 9, 'dict_size': 2 << 20}]))
        if real != name:
            link = output / (name + '.xz')
            link.parent.mkdir(parents=True, exist_ok=True)
            link.symlink_to(os.path.relpath(target, link.parent))
        installed.append({'name': name, 'file': real, 'sha256': digest(source / real)})
    # Sus licencias exigen que el aviso acompañe a los archivos.
    notices = SYSROOT / 'usr/share/licenses/linux-firmware'
    notices.mkdir(parents=True, exist_ok=True)
    for path in (source / 'WHENCE', *(source / 'LICENSES').iterdir()):
        shutil.copy2(path, notices / path.name)
    (DOCS / 'firmware.json').write_text(json.dumps({
        'bytes': sum(f.stat().st_size for f in output.rglob('*') if f.is_file() and not f.is_symlink()),
        'installed': installed, 'not_published': missing}, indent=2) + '\n')
    print('Firmware instalado:', len(installed), 'nombres; sin publicar por su fabricante:', len(missing))


# Archivos de la base IANA con las zonas geográficas, `Etc/*` y los nombres antiguos.
REGIONS = ('africa', 'antarctica', 'asia', 'australasia', 'europe', 'northamerica', 'southamerica',
           'etcetera', 'backward')


def zones(source):
    """Compila la base horaria con el `zic` del sysroot. Formato `fat`: lleva las
    transiciones escritas y lo entienden también los lectores antiguos."""
    output = SYSROOT / 'usr/share/zoneinfo'
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    run([SYSROOT / 'usr/lib/ld-linux-x86-64.so.2', '--library-path', SYSROOT / 'usr/lib',
         SYSROOT / 'usr/sbin/zic', '-b', 'fat', '-d', output, *(source / region for region in REGIONS)],
        ROOT, 'tzdata', os.environ.copy())
    for table in ('zone.tab', 'zone1970.tab', 'iso3166.tab'):
        shutil.copy2(source / table, output / table)


# Locales UTF-8 del sistema: neutro y el idioma por omisión del escritorio
# (español de Colombia, como `DEFAULTS` del prototipo).
def locale_names():
    """C y las regiones que ofrece Ajustes (la lista está en el propio escritorio)."""
    text = (ROOT / 'crates/cairn-shell/src/formats.rs').read_text()
    table = text.split('pub const REGIONS', 1)[1].split('= [', 1)[1].split('];', 1)[0]
    return ['C', *re.findall(r'"([a-z]{2}_[A-Z]{2})"', table)]


def locales():
    """Compila los locales con el `localedef` del sysroot y las fuentes de glibc verificadas."""
    glibc = ROOT / 'build/bootstrap/sources/glibc-2.42/localedata'
    if not (glibc / 'locales').is_dir():
        raise RuntimeError('Faltan las fuentes de glibc; ejecutar primero el bootstrap')
    output = SYSROOT / 'usr/lib/locale'
    output.mkdir(parents=True, exist_ok=True)
    env = {**environment(), 'I18NPATH': str(glibc)}
    names = locale_names()
    for source in names:
        shutil.rmtree(output / f'{source}.UTF-8', ignore_errors=True)
        run([SYSROOT / 'usr/lib/ld-linux-x86-64.so.2', '--library-path', SYSROOT / 'usr/lib',
             SYSROOT / 'usr/bin/localedef', '--no-archive', '-i', glibc / 'locales' / source,
             '-f', glibc / 'charmaps/UTF-8', output / f'{source}.UTF-8'], ROOT, 'locales', env)
    saved = share_locales(output, names)
    (DOCS / 'locales.json').write_text(json.dumps({
        'locales': [f'{name}.UTF-8' for name in names],
        'path': '/usr/lib/locale',
        'source': 'glibc-2.42/localedata',
        'bytes_saved_by_sharing': saved,
    }, indent=2) + '\n')


def share_locales(output, names):
    """Los archivos iguales entre regiones (orden alfabético, tipos de letra) se
    guardan una vez; las demás los enlazan. Devuelve los bytes ahorrados."""
    first, saved = {}, 0
    for name in names:
        for path in sorted((output / f'{name}.UTF-8').rglob('*')):
            if path.is_symlink() or not path.is_file():
                continue
            key = hashlib.sha256(path.read_bytes()).hexdigest()
            if key not in first:
                first[key] = path
                continue
            saved += path.stat().st_size
            path.unlink()
            path.symlink_to(os.path.relpath(first[key], path.parent))
    return saved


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
