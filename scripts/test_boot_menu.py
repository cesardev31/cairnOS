#!/usr/bin/env python3
"""Ejecuta el menú de arranque real sobre un firmware UEFI simulado.

`tests/boot-menu/firmware.c` carga `build/boot-menu/menu.efi` y lo corre en la
CPU, sin emularla. Comprueba qué cargador arranca en cada caso; no sustituye la
prueba en un equipo, donde el firmware es otro.
"""
import gzip
import os
import subprocess
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from build_boot_menu import PREFIX, ROOT, SYSROOT, WORK

CAIRN = r'18:\EFI\BOOT\cairn.cfg|\EFI\BOOT\BOOTX64.EFI|\EFI\BOOT\grubenv|\EFI\cairn\menu.efi'
CACHY = r'23:\EFI\cachyos\grubx64.efi'
RIGHT, DOWN, ENTER = 0x30000, 0x20000, 0xd
# nombre: (ancho, alto, teclas, discos, segundos, arranques esperados). CairnOS no se
# arranca desde el menú: termina bien y GRUB sigue.
CASES = {
    'la cuenta atrás arranca CairnOS': (1366, 768, '-', (CAIRN, CACHY), 12, []),
    'flecha y Enter arrancan el otro disco': (1366, 768, f'2:{RIGHT},2.6:{ENTER}', (CAIRN, CACHY), 8, [r'1 \EFI\cachyos\grubx64.efi']),
    'las flechas dan la vuelta': (1024, 768, f'2:{RIGHT},2.3:{DOWN},2.6:{ENTER}', (CAIRN, CACHY), 8, []),
    'el número elige directamente': (800, 600, f'2:{ord("2")},2.4:{ENTER}', (CAIRN, CACHY), 8, [r'1 \EFI\cachyos\grubx64.efi']),
    'una tecla detiene la cuenta atrás': (1366, 768, f'2:{RIGHT}', (CAIRN, CACHY), 9, []),
    'con un solo sistema no pregunta': (1366, 768, '-', (CAIRN,), 3, []),
    'sin pantalla arranca CairnOS': (0, 0, '-', (CAIRN, CACHY), 3, []),
    'si un cargador falla vuelve a preguntar': (1366, 768, f'!2:{RIGHT},2.4:{ENTER}', (CAIRN, CACHY), 14,
                                               [r'1 \EFI\cachyos\grubx64.efi']),
    'Windows y una distribución desconocida': (1920, 1080, f'2.5:{ord("2")},3:{ENTER}',
                                               (CAIRN, r'5:\EFI\Boot\bootx64.efi|\EFI\Microsoft\Boot\bootmgfw.efi',
                                                r'23:\EFI\debian\shimx64.efi|\EFI\debian\grubx64.efi'), 9,
                                               [r'2 \EFI\debian\shimx64.efi']),
    'un disco solo con el cargador genérico': (1366, 768, f'2:{RIGHT},2.4:{ENTER}', (CAIRN, r'5:\EFI\BOOT\BOOTX64.EFI'), 8,
                                              [r'1 \EFI\BOOT\BOOTX64.EFI']),
    'otro CairnOS sin menú no se ofrece': (1366, 768, '-', (CAIRN, r'5:\EFI\BOOT\BOOTX64.EFI|\EFI\BOOT\cairn.cfg'), 3, []),
    # GRUB lo abre así si `root` no es la ESP; el firmware enumera antes el otro disco.
    'sin saber de qué disco salió arranca CairnOS': (1366, 768, '?-', (CAIRN, CACHY + r'|\EFI\BOOT\BOOTX64.EFI'), 12, []),
    'sin saber de qué disco salió arranca el otro': (1366, 768, f'?2:{RIGHT},2.6:{ENTER}', (CAIRN, CACHY + r'|\EFI\BOOT\BOOTX64.EFI'), 8,
                                                   [r'1 \EFI\cachyos\grubx64.efi']),
    'sin encontrar CairnOS vuelve a GRUB': (1366, 768, '?-', (CACHY,), 3, []),
    'una pantalla 4K': (3840, 2160, f'4:{RIGHT},5:{ENTER}', (CAIRN, CACHY), 14, [r'1 \EFI\cachyos\grubx64.efi']),
}

# Casos que no terminan volviendo a GRUB con éxito.
ELSEWHERE = {'una tecla detiene la cuenta atrás': None, 'sin encontrar CairnOS vuelve a GRUB': 'vuelve con 0x800000000000000e'}
# Casos en los que el menú no llega a tocar `grubenv`.
UNSEEN = ('sin pantalla arranca CairnOS', 'sin encontrar CairnOS vuelve a GRUB')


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


def screen(language='', disks=None):
    """Lo que se ve a los 4 s en 1366×768, con las particiones de prueba."""
    with tempfile.TemporaryDirectory(dir=WORK) as shots:
        # Discos propios de cada llamada: las pruebas corren a la vez.
        roots = []
        for name in ('cairn', 'nube'):
            image = Path(shots) / f'{name}.img'
            image.write_bytes(gzip.decompress((ROOT / f'tests/boot-menu/{name}.img.gz').read_bytes()))
            roots.append(f'|@{image}')
        if disks:
            roots = disks
        subprocess.run([str(WORK / 'firmware'), str(WORK / 'menu.efi'), '1366', '768', f'2:{RIGHT},4.3:{ENTER}',
                        CAIRN + roots[0] + ',' + r'23:\EFI\grub\grubx64.efi' + roots[1], shots, '4'],
                       check=True, timeout=20, stdout=subprocess.DEVNULL, env={**os.environ, 'IDIOMA': language})
        data = (Path(shots) / '04.00.ppm').read_bytes().split(b'\n', 3)[3]
    return lambda x, y: tuple(data[(y * 1366 + x) * 3:(y * 1366 + x + 1) * 3])


def title_width(pixel):
    # Letras del título: casi blancas, en la franja que va de la marca a las tarjetas.
    columns = [x for x in range(400, 966) if any(min(pixel(x, y)) > 225 for y in range(318, 340))]
    return columns[-1] - columns[0]


class BootMenuTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        subprocess.run([str(PREFIX) + 'gcc', f'--sysroot={SYSROOT}', '-std=gnu17', '-O2', '-Wall', '-Wextra',
                        '-Wno-incompatible-pointer-types', ROOT / 'tests/boot-menu/firmware.c', '-o', WORK / 'firmware'], check=True)

    def test_every_case_boots_the_expected_system(self):
        with ThreadPoolExecutor(3) as pool:
            for name, (started, states, code, output) in zip(CASES, pool.map(boot, CASES.values())):
                with self.subTest(name):
                    self.assertEqual(code, 0, output)
                    self.assertEqual(started, CASES[name][-1], output)
                    # En cuanto se ve, GRUB puede volver a abrirlo la próxima vez.
                    self.assertEqual(states, [] if name in UNSEEN else ['usable'], output)
                    end = ELSEWHERE.get(name, 'vuelve con 0')
                    left = bool(started) and 'falla' not in name
                    self.assertEqual(bool(end) and end in output.splitlines(), bool(end) and not left, output)

    def test_each_system_shows_its_own_logo_space_and_language(self):
        with ThreadPoolExecutor(3) as pool:
            own, german, spanish = pool.map(lambda a: screen(*a), [('es',), ('de-DE', ['', '']), ('es-ES', ['', ''])])
        # El logotipo de prueba: marco verde con un hueco redondo, y debajo de rojo a azul.
        left, top = 714, 398
        red, green, blue = own(left + 5, top + 5)
        self.assertTrue(green > 240 and red < 30 and blue < 30, (red, green, blue))
        self.assertLess(own(left + 27, top + 13)[1], 120)
        self.assertGreater(own(left + 27, top + 30)[0], 200)
        self.assertGreater(own(left + 27, top + 51)[2], 200)
        # Las barras: casi llena en CairnOS (color cálido), a la mitad en el otro.
        bars = [[x for x in range(x0, x0 + 180) if own(x, y)[channel] > 200] for x0, y, channel in ((473, 465, 0), (783, 460, 2))]
        self.assertAlmostEqual(len(bars[0]) / 180, 0.95, delta=0.03)
        self.assertAlmostEqual(len(bars[1]) / 180, 0.50, delta=0.03)
        # Manda el idioma del escritorio (alemán) sobre el de la BIOS; sin escritorio, el de la BIOS.
        self.assertEqual(title_width(own), title_width(german))
        self.assertLess(title_width(spanish), title_width(german) - 40)


if __name__ == '__main__':
    unittest.main()
