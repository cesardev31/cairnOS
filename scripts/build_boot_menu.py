#!/usr/bin/env python3
"""Compila el menú de arranque: Tarn y un puente en C, como programa UEFI.

Usa las herramientas de `build/host` y deja `build/boot-menu/menu.efi`. El menú
no se instala desde aquí: cairn-boot es quien escribe en la partición EFI.
"""
import argparse
import shutil
import struct
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / 'tools/boot-menu'
WORK = ROOT / 'build/boot-menu'
SYSROOT = ROOT / 'sysroot'
PREFIX = ROOT / 'build/toolchain/bin/x86_64-cairn-linux-gnu-'
FONTS = SYSROOT / 'usr/share/fonts/cairn'
PAGE = 4096


def run(*args):
    subprocess.run(list(map(str, args)), check=True, cwd=WORK)


def aligned(value, size):
    return (value + size - 1) // size * size


def portable_executable(elf):
    """PE32+ de UEFI a partir de una biblioteca ELF enlazada en 0x1000 o más arriba.

    Cada segmento pasa a ser una sección en su misma dirección, y las
    reubicaciones relativas, la tabla `.reloc` que aplica el firmware al cargarlo.
    """
    entry, segments_at, sections_at = struct.unpack_from('<QQQ', elf, 24)
    count = struct.unpack_from('<H', elf, 56)[0]
    segments = [struct.unpack_from('<IIQQQQQQ', elf, segments_at + 56 * i) for i in range(count)]
    memory = bytearray(max(s[3] + s[6] for s in segments if s[0] == 1))
    sections = []
    for kind, flags, offset, address, _, stored, size, _ in segments:
        if kind != 1:
            continue
        memory[address:address + stored] = elf[offset:offset + stored]
        # La sección empieza en la página del segmento, que no comparte con el anterior.
        extra = address % PAGE
        address, stored, size = address - extra, stored + extra, size + extra
        if address < PAGE or sections and address < sections[-1][1] + sections[-1][3]:
            raise RuntimeError('Dos segmentos en la misma página')
        # Código: ejecutable; lo demás, datos; escribible solo si el segmento lo es.
        kind_flags = 0x60000020 if flags & 1 else 0xC0000040 if flags & 2 else 0x40000040
        sections.append([b'.text' if flags & 1 else b'.data' if flags & 2 else b'.rdata', address, stored, size, kind_flags])
    dynamic = next(s for s in segments if s[0] == 2)
    tags = dict(struct.unpack_from('<qQ', memory, dynamic[3] + i) for i in range(0, dynamic[6], 16))
    if tags.get(2):
        raise RuntimeError('Quedan funciones sin enlazar')
    pages = {}
    for at in range(tags.get(7, 0), tags.get(7, 0) + tags.get(8, 0), 24):
        address, info, addend = struct.unpack_from('<QQq', memory, at)
        if info != 8:
            raise RuntimeError(f'Reubicación no admitida: {info:#x}')
        struct.pack_into('<q', memory, address, addend)
        pages.setdefault(address // PAGE * PAGE, []).append(address % PAGE)
    relocations = b''
    for page, offsets in sorted(pages.items()):
        entries = [10 << 12 | o for o in sorted(offsets)]
        entries += [0] * (len(entries) % 2)
        relocations += struct.pack(f'<II{len(entries)}H', page, 8 + 2 * len(entries), *entries)
    relocations = relocations or struct.pack('<II', 0, 8)
    last = aligned(len(memory), PAGE)
    sections.append([b'.reloc', last, len(relocations), len(relocations), 0x42000040])
    end = aligned(last + len(relocations), PAGE)
    memory = memory.ljust(last, b'\0') + relocations
    headers = aligned(0x40 + 24 + 240 + 40 * len(sections), 512)
    table, body, code = b'', b'', next(s for s in sections if s[0] == b'.text')
    for name, address, stored, size, flags in sections:
        data = bytes(memory[address:address + stored])
        data = data.ljust(aligned(stored, 512), b'\0')
        table += struct.pack('<8sIIIIIIHHI', name, size, address, len(data), headers + len(body), 0, 0, 0, 0, flags)
        body += data
    dos = b'MZ'.ljust(0x3c, b'\0') + struct.pack('<I', 0x40)
    coff = b'PE\0\0' + struct.pack('<HHIIIHH', 0x8664, len(sections), 0, 0, 0, 240, 0x222)
    optional = struct.pack('<HBBIIIII', 0x20b, 2, 45, aligned(code[2], 512), len(body), 0, entry, code[1])
    optional += struct.pack('<QIIHHHHHHIIIIHHQQQQII', 0, PAGE, 512, 0, 0, 0, 0, 0, 0, 0, end, headers, 0, 10, 0x100,
                            0, 0, 0, 0, 0, 16)
    directories = [(0, 0)] * 16
    directories[5] = (last, len(relocations))
    optional += b''.join(struct.pack('<II', *d) for d in directories)
    return (dos + coff + optional + table).ljust(headers, b'\0') + body


def build():
    WORK.mkdir(parents=True, exist_ok=True)
    gcc = (str(PREFIX) + 'gcc', f'--sysroot={SYSROOT}', '-O2', '-Wall', '-Wextra', '-Werror')
    run(*gcc, f'-I{SYSROOT}/usr/include/freetype2', SOURCE / 'font.c', '-lfreetype', f'-Wl,-rpath-link,{SYSROOT}/usr/lib',
        '-o', 'font')
    run('./font', 'font.bin', FONTS / 'BricolageGrotesque-variable.ttf', FONTS / 'Onest-variable.ttf')
    (WORK / 'font.s').write_text('.section .rodata\n.balign 8\n.globl menu_font\n.hidden menu_font\nmenu_font:\n'
                                 '.incbin "font.bin"\n.section .note.GNU-stack,"",@progbits\n')
    # Sin zona roja: las interrupciones del firmware usan la misma pila.
    run(*gcc, '-ffreestanding', '-fpic', '-fvisibility=hidden', '-mno-red-zone', '-fno-stack-protector',
        '-fno-asynchronous-unwind-tables', '-fno-tree-loop-distribute-patterns', '-c', SOURCE / 'firmware.c', '-o', 'firmware.o')
    run(*gcc, '-c', 'font.s', '-o', 'font.o')
    tarn = shutil.which('tarn') or Path.home() / '.local/bin/tarn'
    run(tarn, 'build', SOURCE / 'main.tarn', '--target', 'x86_64-none', '-o', 'menu.o')
    run(str(PREFIX) + 'ld', '-shared', '-Bsymbolic', '-z', 'notext', '-z', 'separate-code', '-z', 'norelro', '--no-undefined', '--gc-sections',
        '-Ttext-segment=0x10000', '-e', 'efi_main', 'firmware.o', 'menu.o', 'font.o', '-o', 'menu.so')
    (WORK / 'menu.efi').write_bytes(portable_executable((WORK / 'menu.so').read_bytes()))
    print('Menú de arranque:', WORK / 'menu.efi', (WORK / 'menu.efi').stat().st_size // 1024, 'KiB')


def usb():
    """Carpeta para copiar a una memoria FAT32 y probar el menú sin tocar los discos.

    La entrada CairnOS usa el cargador de este equipo, que busca su configuración
    en los discos: arranca el sistema instalado, no la memoria.
    """
    target = WORK / 'usb/EFI'
    shutil.rmtree(target.parent, ignore_errors=True)
    for source, name in ((WORK / 'menu.efi', 'BOOT/BOOTX64.EFI'),
                         (Path('/usr/lib/cairn/boot/BOOTX64.EFI'), 'cairn/grubx64.efi')):
        (target / name).parent.mkdir(parents=True)
        shutil.copyfile(source, target / name)
    print('Copia esta carpeta a la memoria:', target)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('action', nargs='?', choices=['build', 'usb'], default='build')
    try:
        {'build': build, 'usb': usb}[parser.parse_args().action]()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
