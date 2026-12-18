#!/usr/bin/env python3
"""Servicios de escritorio de CairnOS desde fuentes verificadas.

PipeWire y WirePlumber (sonido y captura de pantalla), `xdg-desktop-portal` y lo
que necesita: FUSE para compartir un solo archivo y bubblewrap para aislar.
Usa la misma compilación cruzada que `build_graphics.py`.

- `sources`: descarga y comprueba los SHA-256/SHA-512 fijados.
- `packages`: compila e instala en `sysroot/`.
"""
import argparse
import json
from pathlib import Path
import shutil
import subprocess

import build_apps as apps
import build_graphics as graphics
from bootstrap import TARGET

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop'
PACKAGES = json.loads((ROOT / 'config/desktop-sources.json').read_text())


def build_lua(p, source, build, env):
    """Lua no trae biblioteca compartida ni pkg-config: se enlaza estática en WirePlumber."""
    shutil.copytree(source, build, dirs_exist_ok=True, symlinks=True)
    graphics.run(['make', '-C', 'src', '-j4', 'liblua.a', 'CC=' + env['CC'],
                  f'AR={TARGET}-ar rcu', f'RANLIB={TARGET}-ranlib',
                  'MYCFLAGS=-O2 -g0 -fPIC -DLUA_USE_POSIX -DLUA_USE_DLOPEN'], build, p['name'], env)
    usr = graphics.SYSROOT / 'usr'
    for header in ('lua.h', 'luaconf.h', 'lualib.h', 'lauxlib.h', 'lua.hpp'):
        shutil.copy2(build / 'src' / header, usr / 'include' / header)
    shutil.copy2(build / 'src/liblua.a', usr / 'lib/liblua.a')
    (usr / 'lib/pkgconfig/lua-5.4.pc').write_text(
        f'Name: Lua\nDescription: Lua\nVersion: {p["version"]}\n'
        'Libs: -L/usr/lib -llua -lm -ldl\nCflags: -I/usr/include\n')


def build_libcap(p, source, build, env):
    """libcap tiene su propio Makefile; `_makenames` corre en el equipo de compilación."""
    shutil.copytree(source, build, dirs_exist_ok=True, symlinks=True)
    options = ['CC=' + env['CC'], f'AR={TARGET}-ar', f'RANLIB={TARGET}-ranlib',
               f'OBJCOPY={TARGET}-objcopy', 'BUILD_CC=gcc', 'GOLANG=no', 'PAM_CAP=no', 'SHARED=yes',
               'lib=lib', 'prefix=/usr', 'RAISE_SETFCAP=no', f'DESTDIR={graphics.SYSROOT}']
    graphics.run(['make', '-C', 'libcap', '-j4', *options], build, p['name'], env)
    graphics.run(['make', '-C', 'libcap', 'install', *options], build, p['name'], env)
    for archive in (graphics.SYSROOT / 'usr/lib').glob('lib[cp][as][px]*.a'):
        if archive.name in ('libcap.a', 'libpsx.a'):
            archive.unlink()


def build_bluez(p, source, build, env):
    """Autotools como los demás, pero sin la ruta de compilación en sus mensajes
    (bluetoothd nombra el archivo fuente en cada aviso)."""
    env = {**env, 'CFLAGS': env.get('CFLAGS', '') + f' -ffile-prefix-map={source}={source.name}'}
    graphics.run([source / 'configure', '--prefix=/usr', f'--host={TARGET}', '--build=x86_64-pc-linux-gnu',
                  '--disable-static', '--libdir=/usr/lib', '--sysconfdir=/etc', '--localstatedir=/var',
                  *p.get('configure_options', [])], build, p['name'], env)
    graphics.run(['make', '-j4'], build, p['name'], env)
    graphics.run(['make', f'DESTDIR={graphics.SYSROOT}', 'install'], build, p['name'], env)


def main():
    parser = argparse.ArgumentParser(description='Servicios de escritorio de CairnOS')
    parser.add_argument('action', choices=['sources', 'packages'])
    args = parser.parse_args()
    for directory in (graphics.WORK / 'logs', graphics.WORK / 'home', DOCS, graphics.DOWNLOADS):
        directory.mkdir(parents=True, exist_ok=True)
    graphics.PACKAGES = apps.PACKAGES = PACKAGES
    graphics.DOCS = DOCS
    graphics.CUSTOM_BUILDS.update({'make': build_lua, 'libcap': build_libcap, 'bluez': build_bluez})
    if args.action == 'sources':
        graphics.sources(verify_gpg=False)
    else:
        apps.apply_patches()
        graphics.packages()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
