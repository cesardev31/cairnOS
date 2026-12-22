#!/usr/bin/env python3
"""Ejecuta el menú de arranque real sobre un firmware UEFI simulado.

`tests/boot-menu/firmware.c` carga `build/boot-menu/menu.efi` y lo corre en la
CPU, sin emularla. Comprueba qué cargador arranca en cada caso; no sustituye la
prueba en un equipo, donde el firmware es otro.
"""
import subprocess
import unittest
from concurrent.futures import ThreadPoolExecutor

from build_boot_menu import PREFIX, ROOT, SYSROOT, WORK

CAIRN = r'18:\EFI\BOOT\cairn.cfg|\EFI\BOOT\BOOTX64.EFI|\EFI\BOOT\grubenv|\EFI\cairn\menu.efi'
CACHY = r'23:\EFI\cachyos\grubx64.efi'
RIGHT, DOWN, ENTER = 0x30000, 0x20000, 0xd
GRUB = r'\EFI\BOOT\BOOTX64.EFI'
# nombre: (ancho, alto, teclas, discos, segundos, arranques esperados)
CASES = {
    'la cuenta atrás arranca CairnOS': (1366, 768, '-', (CAIRN, CACHY), 12, [f'0 {GRUB}']),
    'flecha y Enter arrancan el otro disco': (1366, 768, f'2:{RIGHT},2.6:{ENTER}', (CAIRN, CACHY), 8, [r'1 \EFI\cachyos\grubx64.efi']),
    'las flechas dan la vuelta': (1024, 768, f'2:{RIGHT},2.3:{DOWN},2.6:{ENTER}', (CAIRN, CACHY), 8, [f'0 {GRUB}']),
    'el número elige directamente': (800, 600, f'2:{ord("2")},2.4:{ENTER}', (CAIRN, CACHY), 8, [r'1 \EFI\cachyos\grubx64.efi']),
    'una tecla detiene la cuenta atrás': (1366, 768, f'2:{RIGHT}', (CAIRN, CACHY), 9, []),
    'con un solo sistema no pregunta': (1366, 768, '-', (CAIRN,), 3, [f'0 {GRUB}']),
    'sin pantalla arranca CairnOS': (0, 0, '-', (CAIRN, CACHY), 3, [f'0 {GRUB}']),
    'si un cargador falla vuelve a preguntar': (1366, 768, f'!2:{RIGHT},2.4:{ENTER}', (CAIRN, CACHY), 14,
                                               [r'1 \EFI\cachyos\grubx64.efi', f'0 {GRUB}']),
    'Windows y una distribución desconocida': (1920, 1080, f'2.5:{ord("2")},3:{ENTER}',
                                               (CAIRN, r'5:\EFI\Boot\bootx64.efi|\EFI\Microsoft\Boot\bootmgfw.efi',
                                                r'23:\EFI\debian\shimx64.efi|\EFI\debian\grubx64.efi'), 9,
                                               [r'2 \EFI\debian\shimx64.efi']),
    'un disco solo con el cargador genérico': (1366, 768, f'2:{RIGHT},2.4:{ENTER}', (CAIRN, r'5:\EFI\BOOT\BOOTX64.EFI'), 8,
                                              [r'1 \EFI\BOOT\BOOTX64.EFI']),
    'otro CairnOS sin menú no se ofrece': (1366, 768, '-', (CAIRN, r'5:\EFI\BOOT\BOOTX64.EFI|\EFI\BOOT\cairn.cfg'), 3, [f'0 {GRUB}']),
    # GRUB lo abre así si `root` no es la ESP; el firmware enumera antes el otro disco.
    'sin saber de qué disco salió arranca CairnOS': (1366, 768, '?-', (CAIRN, CACHY + r'|\EFI\BOOT\BOOTX64.EFI'), 12, [f'0 {GRUB}']),
    'sin saber de qué disco salió arranca el otro': (1366, 768, f'?2:{RIGHT},2.6:{ENTER}', (CAIRN, CACHY + r'|\EFI\BOOT\BOOTX64.EFI'), 8,
                                                   [r'1 \EFI\cachyos\grubx64.efi']),
    'sin encontrar CairnOS vuelve a GRUB': (1366, 768, '?-', (CACHY,), 3, []),
    'una pantalla 4K': (3840, 2160, f'4:{RIGHT},5:{ENTER}', (CAIRN, CACHY), 14, [r'1 \EFI\cachyos\grubx64.efi']),
}

# Casos en los que CairnOS arranca sin llegar a enseñar el menú.
NO_MENU = ('con un solo sistema no pregunta', 'sin pantalla arranca CairnOS', 'otro CairnOS sin menú no se ofrece',
           'sin encontrar CairnOS vuelve a GRUB')


def boot(case):
    width, height, keys, disks, seconds, _ = case
    command = [WORK / 'firmware', WORK / 'menu.efi', width, height, keys, ','.join(disks)]
    try:
        done = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=seconds)
        output, code = done.stdout, done.returncode
    except subprocess.TimeoutExpired as expired:
        output, code = (expired.stdout or b'').decode(), 0
    values = lambda name: [line.removeprefix(name) for line in output.splitlines() if line.startswith(name)]
    return values('arranca '), values('estado '), code, output


class BootMenuTest(unittest.TestCase):
    def test_every_case_boots_the_expected_system(self):
        subprocess.run([str(PREFIX) + 'gcc', f'--sysroot={SYSROOT}', '-std=gnu17', '-O2', '-Wall', '-Wextra',
                        '-Wno-incompatible-pointer-types', ROOT / 'tests/boot-menu/firmware.c', '-o', WORK / 'firmware'], check=True)
        with ThreadPoolExecutor(3) as pool:
            for name, (started, states, code, output) in zip(CASES, pool.map(boot, CASES.values())):
                with self.subTest(name):
                    self.assertEqual(code, 0, output)
                    self.assertEqual(started, CASES[name][-1], output)
                    # Lo que GRUB leerá: `usable` en cuanto se ve, `chosen` solo al volver a CairnOS.
                    shown = name not in NO_MENU
                    back = bool(started) and started[-1] == f'0 {GRUB}'
                    self.assertEqual(sorted(set(states)), ['chosen'] * back + ['usable'] * shown, output)
                    if back:
                        self.assertEqual(states[-1], 'chosen')


if __name__ == '__main__':
    unittest.main()
