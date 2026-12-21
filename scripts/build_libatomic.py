#!/usr/bin/env python3
"""libatomic de GCC para el sistema.

Programas compilados fuera de CairnOS (Node.js oficial, por ejemplo) la piden
junto a libstdc++ y libgcc_s. Se compila sola desde la misma fuente firmada de
GCC con el compilador cruzado ya construido: no hace falta rehacer GCC entero.
"""
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from bootstrap import ROOT, SYSROOT, TARGET, digest, extract, run  # noqa: E402

TOOLS = ROOT / 'build/toolchain'
WORK = ROOT / 'build/libatomic'
DOCS = ROOT / 'docs/toolchain'


def main():
    source = extract('gcc')
    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)
    log = WORK / 'build.log'
    env = {**os.environ,
           'CC': f'{TOOLS}/bin/{TARGET}-gcc --sysroot={SYSROOT}',
           'AR': f'{TOOLS}/bin/{TARGET}-ar', 'RANLIB': f'{TOOLS}/bin/{TARGET}-ranlib',
           'CFLAGS': '-O2 -g0', 'SOURCE_DATE_EPOCH': '1767225600'}
    run([source / 'libatomic/configure', '--prefix=/usr', f'--host={TARGET}', f'--target={TARGET}',
         '--build=x86_64-pc-linux-gnu', '--enable-shared', '--disable-static', '--disable-multilib'],
        WORK, log, env)
    run(['make', '-j4'], WORK, log, env)
    built = WORK / '.libs'
    real = next(p for p in built.glob('libatomic.so.1.*') if not p.is_symlink())
    lib = SYSROOT / 'usr/lib'
    for name in ('libatomic.so', 'libatomic.so.1', real.name):
        (lib / name).unlink(missing_ok=True)
    shutil.copy2(real, lib / real.name)
    subprocess.run([f'{TOOLS}/bin/{TARGET}-strip', '--strip-unneeded', lib / real.name], check=True)
    (lib / 'libatomic.so.1').symlink_to(real.name)
    (lib / 'libatomic.so').symlink_to('libatomic.so.1')
    soname = subprocess.check_output(['readelf', '-d', lib / real.name], text=True)
    assert '[libatomic.so.1]' in soname, soname
    DOCS.mkdir(parents=True, exist_ok=True)
    (DOCS / 'libatomic.json').write_text(json.dumps({
        'source': 'gcc-15.2.0 (firma GNU verificada, sources.lock.json)',
        'library': real.name, 'sha256': digest(lib / real.name), 'soname': 'libatomic.so.1',
    }, indent=2) + '\n')
    print('libatomic:', lib / real.name)


if __name__ == '__main__':
    main()
