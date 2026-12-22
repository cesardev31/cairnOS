#!/usr/bin/env python3
"""Terminal de CairnOS (foot con los parches propios) sin rehacer todas las apps.

`build_apps.py` la compila con Meson al construir el sistema entero. Esta receta
usa la misma fuente firmada, los mismos parches y las mismas opciones, pero solo
necesita el compilador cruzado, el sysroot y `wayland-scanner`, para poder
publicar un cambio de la Terminal desde un equipo instalado.

Deja el programa en `sysroot/usr/bin/foot` y en `sysroot/usr/lib/cairn/foot`, de
donde lo toma el paquete `cairn-desktop`.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from bootstrap import ROOT, SYSROOT, TARGET, digest  # noqa: E402

TOOLS = ROOT / 'build/toolchain/bin'
WORK = ROOT / 'build/terminal'
DOCS = ROOT / 'docs/terminal'
PACKAGE = next(p for p in json.loads((ROOT / 'config/apps-sources.json').read_text()) if p['name'] == 'foot')
CFLAGS = ['-std=c11', '-O3', '-DNDEBUG', '-Wall', '-Werror', '-pedantic', '-fstrict-aliasing', '-Wstrict-aliasing',
          '-fno-asynchronous-unwind-tables', '-D_FILE_OFFSET_BITS=64', '-D_GNU_SOURCE=200809L',
          '-DFOOT_DEFAULT_TERM="xterm-256color"', '-DMEMFD_CREATE', '-DEXECVPE', '-DSIGABBREV_NP',
          '-DFOOT_IME_ENABLED=1', '-DHAVE_PIXMAN_RGBA_16', '-DHAVE_XDG_TOPLEVEL_TAG=1',
          '-DHAVE_EXT_BACKGROUND_EFFECT=1']
LIBS = ['fcft', 'pixman-1', 'wayland-client', 'wayland-cursor', 'xkbcommon', 'fontconfig', 'm']


def scanner():
    """Generador de código de los protocolos: herramienta de quien compila, no entra en el sistema."""
    command = os.environ.get('WAYLAND_SCANNER', 'wayland-scanner').split()
    version = subprocess.run([*command, '--version'], capture_output=True, text=True)
    print(version.stderr.strip() or version.stdout.strip(), flush=True)
    return command


def unpack():
    archive = ROOT / 'downloads' / PACKAGE['archive']
    if digest(archive) != PACKAGE['sha256']:
        raise RuntimeError(f'SHA-256 no coincide: {archive.name}')
    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)
    with tarfile.open(archive) as tar:
        tar.extractall(WORK, filter='data')
    # `git apply` fuera de un repositorio, para no mirar el de CairnOS.
    env = {**os.environ, 'GIT_CEILING_DIRECTORIES': str(WORK.parent)}
    for patch in PACKAGE['patches']:
        subprocess.run(['git', 'apply', str(ROOT / 'patches' / patch)], cwd=WORK, env=env, check=True)
    return WORK / f'foot-{PACKAGE["version"]}'


def generate(source, out):
    """Lo que Meson genera antes de compilar; la lista de protocolos sale de su receta."""
    protocols = SYSROOT / 'usr/share/wayland-protocols'
    recipe = (source / 'meson.build').read_text()
    command, sources = scanner(), []
    for xml in re.findall(r"wayland_protocols_datadir / '([^']+)'", recipe):
        name = Path(xml).stem
        subprocess.run([*command, 'client-header', protocols / xml, out / f'{name}.h'], check=True)
        subprocess.run([*command, 'private-code', protocols / xml, out / f'{name}.c'], check=True)
        sources.append(out / f'{name}.c')
    python = [sys.executable, '-I']
    subprocess.run(['sh', source / 'generate-version.sh', PACKAGE['version'], source, out / 'version.h'], check=True)
    subprocess.run([*python, source / 'scripts/generate-builtin-terminfo.py', '@default_terminfo@',
                    source / 'foot.info', 'foot', out / 'foot-terminfo.h'], check=True)
    subprocess.run([*python, source / 'scripts/generate-emoji-variation-sequences.py',
                    source / 'unicode/emoji-variation-sequences.txt', out / 'emoji-variation-sequences.h'], check=True)
    subprocess.run([*python, source / 'scripts/srgb.py', out / 'srgb.c', out / 'srgb.h'], check=True)
    return [*sources, out / 'srgb.c']


def main():
    source = unpack()
    out = WORK / 'objects'
    out.mkdir()
    gcc = [str(TOOLS / f'{TARGET}-gcc'), f'--sysroot={SYSROOT}']
    # Todos los .c de la raíz menos el cliente del modo servidor, que es otro programa.
    sources = [*generate(source, out), *(p for p in sorted(source.glob('*.c')) if p.name != 'client.c')]
    include = [f'-I{out}', f'-I{source}', f'-I{SYSROOT}/usr/include/pixman-1',
               f'-ffile-prefix-map={source}=.', f'-ffile-prefix-map={out}=.']

    def compile_one(path):
        target = out / f'{path.stem}.o'
        done = subprocess.run([*gcc, *CFLAGS, *include, '-c', path, '-o', target], capture_output=True, text=True)
        if done.returncode:
            raise RuntimeError(f'{path.name}:\n{done.stderr}')
        return target

    with ThreadPoolExecutor(os.cpu_count()) as pool:
        objects = list(pool.map(compile_one, sources))
    program = out / 'foot'
    subprocess.run([*gcc, *objects, '-Wl,--as-needed', f'-Wl,-rpath-link,{SYSROOT}/usr/lib',
                    *(f'-l{lib}' for lib in LIBS), '-pthread', '-o', program], check=True)
    subprocess.run([TOOLS / f'{TARGET}-strip', program], check=True)
    for target in (SYSROOT / 'usr/bin/foot', SYSROOT / 'usr/lib/cairn/foot'):
        target.parent.mkdir(parents=True, exist_ok=True)
        target.unlink(missing_ok=True)
        shutil.copy2(program, target)
    DOCS.mkdir(parents=True, exist_ok=True)
    (DOCS / 'foot-build.json').write_text(json.dumps({
        'source': PACKAGE['archive'], 'source_sha256': PACKAGE['sha256'],
        'patches': {p: digest(ROOT / 'patches' / p) for p in PACKAGE['patches']},
        'program_sha256': digest(program),
    }, indent=2) + '\n')
    print('foot:', program)


if __name__ == '__main__':
    main()
