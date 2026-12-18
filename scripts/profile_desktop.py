#!/usr/bin/env python3
"""Muestrea IP de usuario con perf_event_open, sin leer memoria de las aplicaciones."""
import argparse
from bisect import bisect_right
from collections import Counter
import ctypes
import fcntl
import json
import mmap
import os
from pathlib import Path
import platform
import struct
import subprocess
import time


def profile(pid, seconds, executable):
    if platform.machine() != 'x86_64':
        raise RuntimeError('Esta herramienta usa el ABI perf_event_open de x86_64')
    elf = executable.read_bytes()
    phoff = struct.unpack_from('Q', elf, 32)[0]
    stride, count = struct.unpack_from('HH', elf, 54)
    executable_segments = []
    for i in range(count):
        kind, flags, offset, address, _, size, _, _ = struct.unpack_from('IIQQQQQQ', elf, phoff + i * stride)
        if kind == 1 and flags & 1:
            executable_segments.append((offset, address, size))
    regions = []
    for line in Path(f'/proc/{pid}/maps').read_text().splitlines():
        fields = line.split(maxsplit=5)
        if len(fields) < 6 or 'x' not in fields[1]:
            continue
        low, high = (int(v, 16) for v in fields[0].split('-'))
        regions.append((low, high, int(fields[2], 16), fields[5]))
    attr = bytearray(128)
    # PERF_TYPE_SOFTWARE, CPU_CLOCK, 1 ms; IP + PID/TID. Nunca se muestrea kernel.
    struct.pack_into('IIQQQQQ', attr, 0, 1, 128, 0, 1_000_000, 3, 0, 1 | (1 << 5) | (1 << 6))
    struct.pack_into('I', attr, 48, 1)
    libc = ctypes.CDLL(None, use_errno=True)
    memory = ctypes.create_string_buffer(bytes(attr))
    fd = libc.syscall(298, ctypes.byref(memory), pid, -1, -1, 8)
    if fd < 0:
        raise OSError(ctypes.get_errno(), os.strerror(ctypes.get_errno()))
    counts = Counter()
    lost = 0
    try:
        with mmap.mmap(fd, (1 + 128) * mmap.PAGESIZE, flags=mmap.MAP_SHARED,
                       prot=mmap.PROT_READ | mmap.PROT_WRITE) as ring:
            fcntl.ioctl(fd, 0x2403, 0)
            fcntl.ioctl(fd, 0x2400, 0)
            time.sleep(seconds)
            fcntl.ioctl(fd, 0x2401, 0)
            head, tail, offset, size = struct.unpack_from('QQQQ', ring, 1024)
            if not size:
                offset, size = mmap.PAGESIZE, 128 * mmap.PAGESIZE
            while tail < head:
                at = tail % size
                raw = ring[offset + at: offset + min(at + 8, size)]
                if len(raw) < 8:
                    raw += ring[offset:offset + 8 - len(raw)]
                kind, _, length = struct.unpack('IHH', raw)
                if length < 8 or length > size:
                    raise RuntimeError('Registro perf inválido')
                raw = ring[offset + at:offset + min(at + length, size)]
                if len(raw) < length:
                    raw += ring[offset:offset + length - len(raw)]
                if kind == 9:
                    ip, _, _ = struct.unpack_from('QII', raw, 8)
                    counts[ip] += 1
                elif kind == 2:
                    lost += struct.unpack_from('Q', raw, 16)[0]
                tail += length
            struct.pack_into('Q', ring, 1032, tail)
    finally:
        os.close(fd)
    symbols = []
    nm = subprocess.run(['nm', '-n', '-C', '--defined-only', str(executable)], capture_output=True, text=True, check=True)
    for line in nm.stdout.splitlines():
        fields = line.split(maxsplit=2)
        if len(fields) == 3 and fields[1] in ('t', 'T'):
            symbols.append((int(fields[0], 16), fields[2]))
    addresses = [a for a, _ in symbols]
    functions = Counter()
    libraries = Counter()
    for ip, count in counts.items():
        region = next((r for r in regions if r[0] <= ip < r[1]), None)
        if region is None:
            libraries['unknown'] += count
            continue
        low, _, offset, path = region
        libraries[path] += count
        if Path(path).name == executable.name:
            segment = next((segment for segment in executable_segments
                            if segment[0] // mmap.PAGESIZE == offset // mmap.PAGESIZE), None)
            if segment is None:
                continue
            file_offset, virtual_address, _ = segment
            address = ip - low + offset + virtual_address - file_offset
            index = bisect_right(addresses, address) - 1
            name = symbols[index][1] if index >= 0 else hex(address)
            functions[name] += count
    return {'pid': pid, 'seconds': seconds, 'samples': sum(counts.values()), 'lost': lost,
            'scope': 'Hilo principal, IP de usuario, reloj CPU; no equivale a porcentaje de CPU global',
            'libraries': libraries.most_common(), 'functions': functions.most_common(40)}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('pid', type=int)
    parser.add_argument('executable', type=Path, help='Mismo ELF sin strip que el proceso instalado')
    parser.add_argument('--seconds', type=float, default=5)
    args = parser.parse_args()
    if not 0 < args.seconds <= 30:
        parser.error('--seconds debe estar entre 0 y 30')
    print(json.dumps(profile(args.pid, args.seconds, args.executable), indent=2, ensure_ascii=False))
