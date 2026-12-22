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
chainloader() { echo "abre $1 desde $root"; }
boot() { echo menú; $MENU; }
'''


def boot(menu='usable', state='stable', installed=True, live='', save='true', result='exit 0'):
    script = TEMPLATE.read_text().split("\nmenuentry ")[0]
    script = re.sub(r'\bset (\w+=)', r'\1', script).replace('($esp)', '$esp')
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / 'EFI/BOOT').mkdir(parents=True)
        (root / 'EFI/BOOT/grubenv').touch()
        (root / 'EFI/cairn').mkdir()
        if installed:
            (root / 'EFI/cairn/menu.efi').touch()
        (root / 'env').write_text(f"cairn_state={state}\ncairn_menu={menu}\ncairn_live={live}\n"
                                  "cairn_current=2\ncairn_previous=1\ncairn_good=2\n")
        done = subprocess.run(['sh', '-c', COMMANDS + script + '\necho "entrada $default"'], cwd=root, text=True,
                              capture_output=True, env={'PATH': '/usr/bin:/bin', 'esp': '.', 'SAVE': save, 'MENU': result})
    assert not done.stderr, done.stderr
    return done.stdout.splitlines()


class BootConfigTest(unittest.TestCase):
    NORMAL = ['guarda cairn_state=stable', 'entrada cairn-current']

    def test_menu_opens_only_after_recording_the_attempt(self):
        self.assertEqual(boot(), ['guarda cairn_menu=trying', 'abre ./EFI/cairn/menu.efi desde .', 'menú'])
        self.assertEqual(boot(save='false'), ['guarda cairn_menu=trying', *['guarda cairn_state=stable'], 'entrada cairn-current'])

    def test_a_menu_that_hung_or_was_turned_off_is_skipped(self):
        for value in ('trying', 'failed', 'off', ''):
            self.assertEqual(boot(menu=value), self.NORMAL, value)

    def test_choosing_cairn_goes_on_and_keeps_the_menu(self):
        self.assertEqual(boot(menu='chosen'), ['guarda cairn_menu=usable', *self.NORMAL])

    def test_a_menu_that_returns_does_not_stop_the_boot(self):
        self.assertEqual(boot(result='false')[-2:], self.NORMAL)

    def test_without_menu_or_in_live_media_nothing_changes(self):
        self.assertEqual(boot(installed=False), self.NORMAL)
        self.assertEqual(boot(live='1'), ['entrada cairn-current'])

    def test_the_menu_does_not_spend_kernel_attempts(self):
        self.assertNotIn('guarda cairn_state=second', boot(state='current'))
        self.assertEqual(boot(menu='chosen', state='current')[1:], ['guarda cairn_state=second', 'entrada cairn-current'])
        self.assertEqual(boot(menu='chosen', state='second')[1:], ['guarda cairn_state=previous', 'entrada cairn-current'])


if __name__ == '__main__':
    unittest.main()
