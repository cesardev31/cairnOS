#!/usr/bin/env python3
"""Compatibilidad con X11 de CairnOS desde fuentes verificadas.

Xwayland, `xkbcomp`, la parte GLX de libglvnd y `xwayland-satellite` (el puente que deja a las apps X11
dibujar en el compositor como ventanas normales). Se enlazan contra lo que el
sistema ya compila (Mesa, libdrm, libxcb, libX11, pixman, epoxy, xkbcommon):
nada de una segunda copia de esas bibliotecas. Usa la compilación cruzada de
`build_graphics.py`; el puente, la de `build_compositor.py`.

- `sources`: descarga y comprueba los SHA-256/SHA-512 fijados.
- `packages`: compila e instala en `sysroot/` y escribe la lista de archivos
  que lleva el paquete `cairn-x11` (`docs/x11/files.json`).
"""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tomllib

import build_apps as apps
import build_graphics as graphics
from bootstrap import SYSROOT, TARGET, TOOLS, digest

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/x11'
PACKAGES = json.loads((ROOT / 'config/x11-sources.json').read_text())
RUST_TARGET = 'x86_64-unknown-linux-gnu'
# Lo que necesita el equipo para usar la capa (sin cabeceras ni pkg-config).
RUNTIME = ('usr/bin/Xwayland', 'usr/bin/xkbcomp', 'usr/bin/xwayland-satellite',
           'usr/lib/libxkbfile.so*', 'usr/lib/libfontenc.so*', 'usr/lib/libXfont2.so*',
           'usr/lib/libxshmfence.so*', 'usr/lib/libxcvt.so*', 'usr/lib/libxcb-util.so*',
           'usr/lib/libxcb-render-util.so*', 'usr/lib/libxcb-image.so*', 'usr/lib/libxcb-cursor.so*',
           # GLX de Xwayland: libglvnd sin EGL ni GLES (esos son de Mesa), aparte.
           'usr/lib/xwayland/libGL.so*', 'usr/lib/xwayland/libGLX.so*', 'usr/lib/xwayland/libGLdispatch.so*',
           'usr/lib/xorg/protocol.txt', 'usr/share/licenses/x11/**')


# libglvnd solo le sirve a Xwayland para enlazar su GLX. Va en una carpeta propia:
# en /usr/lib, libepoxy (GTK) cargaría su libGL.so.1, que no tiene detrás ningún
# proveedor porque Mesa se compila sin glvnd, y OpenGL de escritorio dejaría de
# funcionar. Xwayland la encuentra por su RPATH.
GLVND = 'usr/lib/xwayland'
GLVND_LIBRARIES = ('libGL.so', 'libGLX.so', 'libGLdispatch.so', 'libOpenGL.so')


def private_glvnd():
    """Pasa libglvnd a `GLVND` y deja su pkg-config apuntando allí."""
    target = SYSROOT / GLVND
    target.mkdir(parents=True, exist_ok=True)
    for path in list((SYSROOT / 'usr/lib').iterdir()):
        if path.name.startswith(GLVND_LIBRARIES) and (path.is_file() or path.is_symlink()):
            destination = target / path.name
            if destination.exists() or destination.is_symlink():
                destination.unlink()
            path.rename(destination)
    for name in ('gl.pc', 'glx.pc', 'opengl.pc', 'libglvnd.pc'):
        pc = SYSROOT / 'usr/lib/pkgconfig' / name
        if pc.exists():
            pc.write_text(re.sub(r'^libdir=.*$', 'libdir=/usr/lib/xwayland', pc.read_text(), flags=re.M))


def xwayland_link_options():
    """RPATH (no RUNPATH) para que también libGLX y libGLdispatch salgan de `GLVND`."""
    return ["-Dc_link_args=['-Wl,-z,relro,-z,now','-Wl,--disable-new-dtags,-rpath,/" + GLVND + "',"
            "'-Wl,-rpath-link," + str(SYSROOT / GLVND) + "']"]


def cargo_env():
    compiler = TOOLS / 'bin' / (TARGET + '-gcc')
    linker = graphics.WORK / 'target-linker.sh'
    linker.write_text('#!/bin/sh\nexec ' + shlex.quote(str(compiler)) + ' --sysroot=' + shlex.quote(str(SYSROOT)) + ' "$@"\n')
    linker.chmod(0o755)
    return {**os.environ,
            'RUSTC_BOOTSTRAP': '1',  # build-std: la biblioteca estándar también desde fuentes.
            'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER': str(linker),
            'PKG_CONFIG_ALLOW_CROSS': '1',
            'PKG_CONFIG_SYSROOT_DIR': str(SYSROOT),
            'PKG_CONFIG_LIBDIR': f'{SYSROOT}/usr/lib/pkgconfig:{SYSROOT}/usr/share/pkgconfig',
            'PKG_CONFIG_PATH': '',
            'CC_x86_64_unknown_linux_gnu': str(compiler),
            'CFLAGS_x86_64_unknown_linux_gnu': f'--sysroot={SYSROOT}',
            'CARGO_ENCODED_RUSTFLAGS': f'-Clink-arg=-Wl,-rpath-link,{SYSROOT}/usr/lib',
            # Sin repositorio git: la versión sale de la etiqueta publicada.
            'VERGEN_IDEMPOTENT': '1',
            'SOURCE_DATE_EPOCH': '1767225600'}


def cargo_licenses(lock: Path, env):
    """Crates del puente con su suma de Cargo.lock y sus textos de licencia."""
    registry = Path(env.get('CARGO_HOME', str(Path.home() / '.cargo'))) / 'registry'
    records = []
    for package in tomllib.loads(lock.read_text())['package']:
        if not package.get('source', '').startswith('registry+'):
            continue
        name = package['name'] + '-' + package['version']
        archive = next((registry / 'cache').glob('*/' + name + '.crate'), None)
        source = next((registry / 'src').glob('*/' + name), None)
        if archive is None or source is None:
            continue  # Solo para pruebas o de otra plataforma: Cargo no lo descargó.
        if digest(archive) != package['checksum']:
            raise RuntimeError('Checksum incorrecto de crate: ' + name)
        destination = DOCS / 'licenses/cargo' / name
        destination.mkdir(parents=True, exist_ok=True)
        files = []
        for path in source.iterdir():
            if path.is_file() and path.name.upper().startswith(('LICENSE', 'COPYING', 'COPYRIGHT', 'NOTICE')):
                shutil.copy2(path, destination / path.name)
                files.append(path.name)
        if not files:
            shutil.copy2(source / 'Cargo.toml', destination / 'LICENSE-DECLARATION.toml')
            files.append('LICENSE-DECLARATION.toml')
        license = tomllib.loads((source / 'Cargo.toml').read_text())['package'].get('license')
        records.append({'name': package['name'], 'version': package['version'], 'sha256': package['checksum'],
                        'license': license, 'license_files': sorted(files)})
    (DOCS / 'cargo-sources.lock.json').write_text(json.dumps(records, indent=2) + '\n')


def build_satellite(p, source, build, env):
    env = cargo_env()
    graphics.run(['cargo', 'build', '--locked', '--release', '--target', RUST_TARGET,
                  '-Zbuild-std=std,panic_abort', '--target-dir', str(build)], source, p['name'], env)
    binary = build / RUST_TARGET / 'release/xwayland-satellite'
    dynamic = subprocess.check_output(['readelf', '-d', binary], text=True)
    if re.search(r'\((?:RPATH|RUNPATH)\)', dynamic):
        raise RuntimeError('Ruta de bibliotecas embebida en xwayland-satellite')
    for library in re.findall(r'\(NEEDED\).*?\[(.*?)\]', dynamic):
        if not (SYSROOT / 'usr/lib' / library).exists():
            raise RuntimeError('xwayland-satellite: falta ' + library + ' en sysroot')
    shutil.copy2(binary, SYSROOT / 'usr/bin/xwayland-satellite')
    licenses = SYSROOT / 'usr/share/licenses/x11/xwayland-satellite'
    licenses.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source / 'LICENSE', licenses / 'LICENSE')
    cargo_licenses(source / 'Cargo.lock', env)
    shutil.copytree(DOCS / 'licenses/cargo', licenses / 'cargo', dirs_exist_ok=True)


def manifest():
    """Archivos de `cairn-x11`, con su suma: lo que el paquete instala en el equipo."""
    files = set()
    for pattern in RUNTIME:
        files.update(p for p in SYSROOT.glob(pattern) if p.is_file() or p.is_symlink())
    missing = [pattern for pattern in RUNTIME[:3] if not (SYSROOT / pattern).exists()]
    if missing:
        raise RuntimeError('Faltan en el sysroot: ' + ', '.join(missing))
    records = []
    for path in sorted(files):
        relative = str(path.relative_to(SYSROOT))
        records.append({'file': relative, 'link': os.readlink(path)} if path.is_symlink()
                       else {'file': relative, 'sha256': digest(path)})
    needed = {}
    for binary in RUNTIME[:3]:
        dynamic = subprocess.check_output(['readelf', '-d', SYSROOT / binary], text=True)
        needed[binary] = re.findall(r'\(NEEDED\).*?\[(.*?)\]', dynamic)
    (DOCS / 'files.json').write_text(json.dumps({'files': records, 'needed': needed}, indent=2) + '\n')


def main():
    parser = argparse.ArgumentParser(description='Compatibilidad con X11 de CairnOS')
    parser.add_argument('action', choices=['sources', 'packages'])
    args = parser.parse_args()
    for directory in (graphics.WORK / 'logs', graphics.WORK / 'home', DOCS, graphics.DOWNLOADS):
        directory.mkdir(parents=True, exist_ok=True)
    graphics.PACKAGES = PACKAGES
    graphics.DOCS = DOCS
    graphics.CUSTOM_BUILDS['cargo'] = build_satellite
    if args.action == 'sources':
        graphics.sources(verify_gpg=False)
    else:
        for archive in (SYSROOT / 'usr/lib').glob('*.la'):
            archive.unlink()
        apps.drop_libtool_archives()
        for p in PACKAGES:
            if p['name'] == 'xwayland':
                p['meson_options'] = p['meson_options'] + xwayland_link_options()
        graphics.packages()
        private_glvnd()
        # Licencias de las bibliotecas de X.Org, en el sistema y en el paquete.
        target = SYSROOT / 'usr/share/licenses/x11'
        for p in PACKAGES:
            found = DOCS / 'licenses' / p['name']
            if found.is_dir():
                shutil.copytree(found, target / p['name'], dirs_exist_ok=True)
        manifest()


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
