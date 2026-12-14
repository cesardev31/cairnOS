#!/usr/bin/env python3
"""Verifica enlaces, bibliotecas y ejecución real dentro del sysroot."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parent.parent
SYSROOT = ROOT / 'sysroot'
TOOLS = ROOT / 'build/toolchain'
WORK = ROOT / 'build/bootstrap/validation'
DOCS = ROOT / 'docs/bootstrap'
TARGET = json.loads((ROOT / 'config/bootstrap-sources.json').read_text())['target']
WORK.mkdir(parents=True, exist_ok=True)
env = {'PATH': f'{TOOLS}/bin:/usr/bin:/bin', 'LC_ALL': 'C', 'HOME': str(WORK)}


def run(args, **kwargs):
    return subprocess.run(list(map(str, args)), env=env, text=True, capture_output=True,
                          check=True, **kwargs).stdout


def main():
    cc = TOOLS / 'bin' / (TARGET + '-gcc')
    cc_args = [cc, f'--sysroot={SYSROOT}']
    assert Path(run([*cc_args, '-print-sysroot']).strip()) == SYSROOT
    source = WORK / 'hello.c'
    source.write_text('#include <stdio.h>\n#include <gnu/libc-version.h>\n'
                      'int main(void) { printf("CairnOS libc=%s\\n", gnu_get_libc_version()); return 0; }\n')
    binary = SYSROOT / 'usr/bin/cairn-bootstrap-check'
    linked = run([*cc_args, '-O2', '-g0', '-Wl,-t', source, '-o', binary])
    (WORK / 'linker-trace.txt').write_text(linked)
    # Bibliotecas y objetos de inicio deben proceder de los árboles propios.
    for line in linked.splitlines():
        candidate = line.split('(')[0].strip()
        if candidate.startswith('/') and ('.so' in candidate or candidate.endswith('.a') or
                                           Path(candidate).name in ('Scrt1.o', 'crt1.o', 'crti.o', 'crtn.o')):
            assert Path(candidate).is_relative_to(SYSROOT) or Path(candidate).is_relative_to(TOOLS), candidate
    headers = subprocess.run([*map(str, cc_args), '-E', '-v', '-x', 'c', '-'], input='#include <stdio.h>\n',
                              text=True, capture_output=True, env=env, check=True).stderr
    (WORK / 'header-search.txt').write_text(headers)
    search = headers.split('#include <...> search starts here:')[1].split('End of search list.')[0]
    for line in search.splitlines():
        if not line.strip():
            continue
        p = Path(line.strip())
        assert p.is_relative_to(SYSROOT) or p.is_relative_to(TOOLS), str(p)
    binaries = []
    for p in (SYSROOT / 'usr').rglob('*'):
        if p.is_symlink() or not p.is_file():
            continue
        with p.open('rb') as stream:
            elf = stream.read(4) == b'\x7fELF'
        if not elf:
            continue
        dynamic = run(['readelf', '-d', p])
        runpaths = re.findall(r'\((?:RPATH|RUNPATH)\).*?\[(.*?)\]', dynamic)
        for search_path in runpaths:
            # Los módulos gconv usan $ORIGIN para cargar sus tablas hermanas.
            assert all(item in ('$ORIGIN', '${ORIGIN}') for item in search_path.split(':')), (p, search_path)
        needed = re.findall(r'\(NEEDED\).*?\[(.*?)\]', dynamic)
        for lib in needed:
            assert (SYSROOT / 'usr/lib' / lib).exists() or (runpaths and (p.parent / lib).exists()), f'{p.name}: falta {lib}'
        program = run(['readelf', '-l', p])
        interpreters = re.findall(r'Requesting program interpreter: (.*?)\]', program)
        if interpreters:
            assert len(interpreters) == 1 and interpreters[0] in (
                '/lib64/ld-linux-x86-64.so.2', '/usr/lib/ld-linux-x86-64.so.2'), (p, interpreters)
            loader = (SYSROOT / interpreters[0].lstrip('/')).resolve()
            assert loader.is_relative_to(SYSROOT) and loader.exists(), str(loader)
        binaries.append({'file': str(p.relative_to(SYSROOT)), 'needed': needed,
                         'interpreters': interpreters, 'runpaths': runpaths})
    commands = '''set -eu
/usr/bin/cairn-bootstrap-check
test "$(/bin/sh -c 'printf sh-ok')" = sh-ok
mkdir -p /tmp/cairn-check
printf 'cairn\n' > /tmp/cairn-check/a
cp /tmp/cairn-check/a /tmp/cairn-check/b
test "$(cat /tmp/cairn-check/b)" = cairn
test "$(seq 1 3 | wc -l)" -eq 3
mv /tmp/cairn-check/b /tmp/cairn-check/c
rm -r /tmp/cairn-check
printf 'SYSROOT_SMOKE_OK\n'
'''
    isolated = run(['/usr/sbin/chroot', SYSROOT,
                    '/usr/bin/env', '-i', 'PATH=/usr/bin:/bin', 'LC_ALL=C', '/bin/sh', '-c', commands])
    assert 'CairnOS libc=2.42' in isolated and 'SYSROOT_SMOKE_OK' in isolated
    report = {'passed': True, 'target': TARGET, 'sysroot': str(SYSROOT),
              'isolation': 'chroot dentro del builder, sin montar bibliotecas del host',
              'runtime_output': isolated, 'elf_files': binaries,
              'compiler': run([cc, '--version']).splitlines()[0],
              'sources_lock_sha256': hashlib.sha256((DOCS / 'sources.lock.json').read_bytes()).hexdigest(),
              'limits': ['Pruebas de humo y auditoría ELF; no ejecuta las suites upstream completas.',
                         'El cross-compilador es una herramienta del host; no es un compilador nativo del invitado.',
                         'No acredita reconstrucción bit a bit ni arranque de kernel.']}
    (DOCS / 'validation.json').write_text(json.dumps(report, indent=2) + '\n')
    print(isolated, end='')
    print('Auditoría ELF correcta:', len(binaries), 'archivos; informe:', DOCS / 'validation.json')


if __name__ == '__main__':
    main()
