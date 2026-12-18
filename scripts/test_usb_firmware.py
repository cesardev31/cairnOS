#!/usr/bin/env python3
"""Verifica las copias AMDGPU de la EFI de la ISO y de su raíz live contra el manifiesto."""
import gzip
import hashlib
import json
import lzma
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    manifest = json.loads((ROOT / 'docs/base/firmware.json').read_text())
    names = {r['name']: r['sha256'] for r in manifest['installed'] if r['name'].startswith('amdgpu/')}
    if not names:
        raise SystemExit('Falta AMDGPU en el manifiesto.')
    record = json.loads((ROOT / 'docs/usb/image.json').read_text())
    disk = ROOT / 'images' / record['image']
    live = ROOT / 'images/cairn-live.ext4'
    with disk.open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != record['sha256']:
            raise SystemExit('ISO distinta a la del manifiesto.')
        # La partición EFI es la segunda de la GPT de la ISO híbrida.
        stream.seek(2 * 512 + 128 + 32)
        start = int.from_bytes(stream.read(8), 'little') * 512
        # /cairn/root.img va entero dentro de la ISO: se localiza por su superbloque.
        with live.open('rb') as system:
            system.seek(1024)
            needle = system.read(4096)
        stream.seek(0)
        found, offset = -1, 0
        while found < 0 and (chunk := stream.read(64 * 1024 * 1024 + len(needle))):
            at = chunk.find(needle)
            if at >= 0:
                found = offset + at - 1024
            offset += 64 * 1024 * 1024
            stream.seek(offset)
        if found < 0:
            raise SystemExit('La ISO no lleva la raíz live.')
        stream.seek(found)
        with live.open('rb') as system:
            while chunk := system.read(4 * 1024 * 1024):
                if stream.read(len(chunk)) != chunk:
                    raise SystemExit('La raíz live difiere de /cairn/root.img.')
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        init = work / 'init.gz'
        subprocess.run(['mcopy', '-i', f'{disk}@@{start}', '::/cairn/initramfs-' + record['kernel'], init], check=True)
        subprocess.run(['cpio', '-id', '--no-absolute-filenames', 'usr/lib/firmware/amdgpu/*'],
                       cwd=work, input=gzip.decompress(init.read_bytes()), check=True)
        subprocess.run(['fakeroot', 'debugfs', '-R', f'rdump /usr/lib/firmware/amdgpu {work}', live], check=True)
        subprocess.run(['debugfs', '-R', f'dump /usr/lib/cairn/boot/initramfs.cpio.gz {work}/installed.gz', live], check=True)
        if init.read_bytes() != (work / 'installed.gz').read_bytes():
            raise SystemExit('El instalador no lleva el mismo initramfs que la EFI.')
        for name, expected in names.items():
            early = (work / 'usr/lib/firmware' / (name + '.xz')).read_bytes()
            raw = lzma.decompress(early)
            if early != (work / (name + '.xz')).read_bytes() or hashlib.sha256(raw).hexdigest() != expected:
                raise SystemExit('Firmware distinto en ' + name)
    print(json.dumps({'image_sha256': record['sha256'], 'verified_amdgpu': len(names), 'passed': True}))


if __name__ == '__main__':
    main()
