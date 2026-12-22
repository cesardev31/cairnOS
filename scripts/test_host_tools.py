#!/usr/bin/env python3
"""Pruebas de las herramientas de `build/host` en el equipo que compila."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HOST = ROOT / 'build/host'
BIN = HOST / 'bin'
TARGET = 'x86_64-cairn-linux-gnu'


def call(*args, **kwargs):
    return subprocess.run(list(map(str, args)), capture_output=True, text=True, **kwargs)


class HostToolsTest(unittest.TestCase):
    def test_fakeroot_is_root_and_keeps_the_exit_code(self):
        self.assertEqual(call(BIN / 'fakeroot', '--', 'id', '-u').stdout, '0\n')
        self.assertEqual(call(BIN / 'fakeroot', 'sh', '-c', 'exit 7').returncode, 7)
        self.assertEqual(call(BIN / 'fakeroot', '--', 'sh', '-c', 'kill -9 $$').returncode, 137)
        self.assertEqual(call(BIN / 'fakeroot', '-v').returncode, 0)
        # makepkg se niega a empaquetar sin esta marca.
        self.assertNotEqual(call(BIN / 'fakeroot', '--', 'printenv', 'FAKEROOTKEY').stdout, '')

    def test_fakeroot_packs_files_owned_by_root_with_setuid(self):
        with tempfile.TemporaryDirectory(dir=ROOT / 'build') as work:
            script = 'echo x > a; chmod 4755 a; bsdtar --numeric-owner -cf p.tar a; bsdtar --numeric-owner -tvf p.tar'
            fields = call(BIN / 'fakeroot', '--', 'sh', '-c', script, cwd=work).stdout.split()
        self.assertEqual(fields[0], '-rwsr-xr-x')
        self.assertEqual(fields[2:4], ['0', '0'])

    def test_messages_come_out_untranslated(self):
        self.assertEqual(call(BIN / 'gettext', 'Hola %s\\n').stdout, 'Hola %s\\n')
        self.assertEqual(call(BIN / 'ngettext', 'uno', 'varios', '1').stdout, 'uno')
        self.assertEqual(call(BIN / 'ngettext', 'uno', 'varios', '0').stdout, 'varios')

    def test_nothing_needs_libraries_outside_the_system(self):
        """Ni otra distribución ni bibliotecas copiadas: todo se resuelve en /usr/lib."""
        libexec = next((HOST / f'toolchain/libexec/gcc/{TARGET}').iterdir())
        programs = [p for p in BIN.iterdir() if p.is_file()]
        programs += [libexec / 'cc1', libexec / 'cc1plus', HOST / f'toolchain/bin/{TARGET}-gcc']
        env = {k: v for k, v in os.environ.items() if k != 'LD_LIBRARY_PATH'}
        for program in programs:
            listing = call(HOST / f'toolchain/bin/{TARGET}-readelf', '-d', program, env=env)
            self.assertEqual(listing.returncode, 0, program)
            for line in listing.stdout.splitlines():
                if '(NEEDED)' in line:
                    library = line.split('[')[1].rstrip(']')
                    self.assertTrue((Path('/usr/lib') / library).exists(), f'{program.name}: {library}')
                self.assertNotIn('(RUNPATH)', line, program)

    def test_scanner_reads_a_protocol(self):
        protocol = '<protocol name="p"><interface name="i" version="1"><request name="r"/></interface></protocol>'
        done = call(BIN / 'wayland-scanner', 'client-header', input=protocol)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn('i_r(', done.stdout)

    def test_recipes_use_this_compiler(self):
        self.assertEqual((ROOT / 'build/toolchain').resolve(), (HOST / 'toolchain').resolve())


if __name__ == '__main__':
    unittest.main()
