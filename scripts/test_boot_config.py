#!/usr/bin/env python3
"""Decisiones de `config/boot/cairn.cfg.in`, ejecutadas con sh.

El lenguaje de GRUB se parece al de sh: se traducen sus diferencias y las órdenes
de GRUB se sustituyen por funciones que anotan lo que harían.
"""
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

TEMPLATE = Path(__file__).resolve().parent.parent / 'config/boot/cairn.cfg.in'
COMMANDS = '''
insmod() { :; }
search() { :; }
load_env() { . ./env; }
save_env() { shift 2; for name; do eval "echo guarda $name=\\$$name"; done; $SAVE; }
chainloader() { echo "abre $1 desde $root"; loaded=menu; }
linux() { echo "carga ${1##*/}"; $LINUX && loaded=linux; }
initrd() { [ $loaded = linux ]; }
boot() { [ $loaded = linux ] && exit 0; $MENU; }
'''


def boot(menu='usable', state='stable', installed=True, live='', save='true', result='true', linux='true'):
    script = TEMPLATE.read_text().split("\nmenuentry ")[0]
    for name, value in (('CURRENT', '2'), ('PREVIOUS', '1')):
        script = script.replace(f'@{name}@', value)
    script = re.sub(r'\bset (\w+=)', r'\1', script).replace('($esp)', '$esp')
    script = re.sub(r'function (\w+) \{', r'\1() {', script)
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / 'EFI/BOOT').mkdir(parents=True)
        (root / 'EFI/BOOT/grubenv').touch()
        (root / 'EFI/cairn').mkdir()
        if installed:
            (root / 'EFI/cairn/menu.efi').touch()
        (root / 'env').write_text(f"cairn_state={state}\ncairn_menu={menu}\ncairn_live={live}\n"
                                  "cairn_current=2\ncairn_previous=1\ncairn_good=2\n")
        done = subprocess.run(['sh', '-c', COMMANDS + script + '\necho "entradas $default"'], cwd=root, text=True,
                              capture_output=True, env={'PATH': '/usr/bin:/bin', 'esp': '.', 'SAVE': save, 'MENU': result, 'LINUX': linux})
    assert not done.stderr, done.stderr
    return done.stdout.splitlines()


class BootConfigTest(unittest.TestCase):
    NORMAL = ['guarda cairn_state=stable', 'carga kernel-2']
    MENU = ['guarda cairn_menu=trying', 'abre ./EFI/cairn/menu.efi desde .']

    def test_menu_opens_only_after_recording_the_attempt(self):
        self.assertEqual(boot(), [*self.MENU, 'guarda cairn_menu=usable', *self.NORMAL])
        self.assertEqual(boot(save='false'), ['guarda cairn_menu=trying', *self.NORMAL])

    def test_a_menu_that_hung_or_was_turned_off_is_skipped(self):
        for value in ('trying', 'failed', 'chosen', 'off', ''):
            self.assertEqual(boot(menu=value), self.NORMAL, value)

    def test_a_menu_that_fails_does_not_stop_the_boot(self):
        self.assertEqual(boot(result='false'), [*self.MENU, 'guarda cairn_menu=failed', *self.NORMAL])

    def test_without_menu_or_in_live_media_nothing_changes(self):
        self.assertEqual(boot(installed=False), self.NORMAL)
        self.assertEqual(boot(live='1'), ['carga kernel-2'])

    def test_the_state_decides_the_kernel(self):
        self.assertEqual(boot(state='current')[-2:], ['guarda cairn_state=second', 'carga kernel-2'])
        self.assertEqual(boot(state='previous')[-2:], ['guarda cairn_state=previous2', 'carga kernel-1'])
        self.assertEqual(boot(state='rescue')[-1], 'entradas cairn-rescue')

    def test_a_kernel_that_does_not_load_leaves_the_entries(self):
        self.assertEqual(boot(linux='false')[-2:], ['carga kernel-2', 'entradas cairn-current'])


if __name__ == '__main__':
    unittest.main()
