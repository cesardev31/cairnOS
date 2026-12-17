#!/usr/bin/env python3
"""Imagen para grabar en un USB y arrancar CairnOS por UEFI sin instalar nada.

Toma el medio live (`build_install_media.py` → `images/cairn-live.ext4`) y crea
`images/cairnos-usb.img`, un disco GPT con:

1. partición EFI FAT32 (`CAIRN_USB`) con GRUB, kernel, initramfs y `cairn.cfg`,
   escritos por `cairn-boot sync` igual que en un sistema instalado;
2. el sistema (`images/cairn-live.ext4`) tal cual: la sesión live lo monta en
   solo lectura con una capa en memoria y el instalador copia esta partición.

El kernel busca la raíz por UUID (`cairn.rootuuid=`), no por la posición del
USB, y recibe `cairn.live=1` con la suma y el tamaño del sistema. Lo que se haga
en la sesión live vive en memoria: ni el USB ni los discos del equipo cambian,
salvo que se elija instalar desde el asistente.

Además de la imagen deja `images/cairnos-usb.img.xz`, la versión comprimida que
se publica. Se graba con `dd`, balenaEtcher o Rufus (modo DD); ver
`docs/usb/README.md`.
"""
import binascii
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tomllib
import uuid

from build_boot import boot_root
from build_install_media import live_args

ROOT = Path(__file__).resolve().parent.parent
IMAGES = ROOT / 'images'
WORK = ROOT / 'build/usb'
DOCS = ROOT / 'docs/usb'
LIVE = IMAGES / 'cairn-live.ext4'
OUTPUT = IMAGES / 'cairnos-usb.img'
CONFIG = tomllib.loads((ROOT / 'config/resources.toml').read_text())
MIB = 1024 ** 2
SECTOR = 512
ESP_MIB = 128
COMPRESSED = IMAGES / 'cairnos-usb.img.xz'
ESP_TYPE = uuid.UUID('C12A7328-F81F-11D2-BA4B-00A0C93EC93B')
LINUX_TYPE = uuid.UUID('0FC63DAF-8483-4772-8E79-3D69D8477DE4')


def run(args, **kwargs):
    print('Ejecutando:', ' '.join(map(str, args)), flush=True)
    return subprocess.run(list(map(str, args)), check=True, **kwargs)


def gpt(size, partitions):
    """MBR protector, GPT principal y copia al final. `partitions`: (tipo, uuid, nombre, inicio, fin) en sectores."""
    sectors = size // SECTOR
    entries = bytearray(128 * 128)
    for index, (kind, unique, name, first, last) in enumerate(partitions):
        entries[index * 128:(index + 1) * 128] = (kind.bytes_le + unique.bytes_le + struct.pack('<QQQ', first, last, 0)
                                                 + name.encode('utf-16-le').ljust(72, b'\0'))
    entries_crc = binascii.crc32(entries)
    disk = uuid.UUID(bytes=hashlib.sha256(b'cairnos-usb-disk').digest()[:16])

    def header(current, backup, table):
        fields = [b'EFI PART', 0x00010000, 92, 0, 0, current, backup, 34, sectors - 34, disk.bytes_le, table, 128, 128, entries_crc]
        raw = struct.pack('<8sIIIIQQQQ16sQIII', *fields)
        fields[3] = binascii.crc32(raw)
        return struct.pack('<8sIIIIQQQQ16sQIII', *fields).ljust(SECTOR, b'\0')

    mbr = bytearray(SECTOR)
    mbr[446:462] = struct.pack('<B3sB3sII', 0, b'\x00\x02\x00', 0xEE, b'\xff\xff\xff', 1, min(sectors - 1, 0xFFFFFFFF))
    mbr[510:512] = b'\x55\xaa'
    return bytes(mbr) + header(1, sectors - 1, 2) + entries, entries + header(sectors - 1, 1, sectors - 33)


def main():
    if not LIVE.exists():
        raise SystemExit('Falta el medio live; ejecuta build_install_media.py')
    for name in ('cairn-boot', 'BOOTX64.EFI', f"vmlinuz-{CONFIG['boot']['kernel_release']}", 'initramfs.cpio.gz'):
        if not (IMAGES / name).exists():
            raise SystemExit(f'Falta images/{name}; ejecuta build_boot.py')
    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)
    DOCS.mkdir(parents=True, exist_ok=True)

    # Raíz: el medio live tal cual; la partición se redondea a MiB.
    root = LIVE
    root_mib = (root.stat().st_size + MIB - 1) // MIB

    # ESP: la misma herramienta y plantilla que usa el sistema instalado.
    esp = WORK / 'esp.img'
    with esp.open('wb') as stream:
        stream.truncate(ESP_MIB * MIB)
    serial = hashlib.sha256(b'cairnos-usb-esp').hexdigest()[:8]
    run(['mkfs.vfat', '-F', '32', '-n', 'CAIRN_USB', '-i', serial, esp], capture_output=True)
    fat = serial.upper()
    staging = boot_root('usb')
    (staging / 'etc/cairn/boot-args').write_text(live_args() + '\n')
    files = WORK / 'esp'
    files.mkdir()
    run([IMAGES / 'cairn-boot', 'sync', '--root', staging, '--esp', files, '--esp-uuid', f'{fat[:4]}-{fat[4:]}',
         '--root-uuid', CONFIG['root']['uuid']])
    run(['mcopy', '-i', esp, '-s', *sorted(files.iterdir()), '::/'])

    # Disco GPT: 1 MiB de cabecera, EFI, raíz y 1 MiB para la copia de la tabla.
    first_esp = MIB // SECTOR
    last_esp = first_esp + ESP_MIB * MIB // SECTOR - 1
    first_root = last_esp + 1
    last_root = first_root + root_mib * MIB // SECTOR - 1
    size = (last_root + 1) * SECTOR + MIB
    partitions = [
        (ESP_TYPE, uuid.UUID(bytes=hashlib.sha256(b'cairnos-usb-esp-part').digest()[:16]), 'CairnOS EFI', first_esp, last_esp),
        (LINUX_TYPE, uuid.UUID(bytes=hashlib.sha256(b'cairnos-usb-root-part').digest()[:16]), 'CairnOS live', first_root, last_root),
    ]
    head, tail = gpt(size, partitions)
    temporary = OUTPUT.with_suffix('.new')
    temporary.unlink(missing_ok=True)
    with temporary.open('wb') as stream:
        stream.truncate(size)
        stream.write(head)
        stream.seek(size - len(tail))
        stream.write(tail)
    for image, first in ((esp, first_esp), (root, first_root)):
        run(['dd', f'if={image}', f'of={temporary}', 'bs=4M', f'seek={first * SECTOR}', 'oflag=seek_bytes',
             'conv=notrunc,sparse', 'status=none'])
    temporary.replace(OUTPUT)
    shutil.rmtree(WORK)
    # Comprimida para publicar: balenaEtcher la graba directamente.
    packed = COMPRESSED.with_suffix('.new')
    with packed.open('wb') as stream:
        run(['xz', '-T0', '-6', '--check=crc64', '-c', OUTPUT], stdout=stream)
    packed.replace(COMPRESSED)

    def sha256(path):
        digest = hashlib.sha256()
        with path.open('rb') as stream:
            for chunk in iter(lambda: stream.read(8 * MIB), b''):
                digest.update(chunk)
        return digest.hexdigest()

    record = {'image': OUTPUT.name, 'bytes': size, 'sha256': sha256(OUTPUT), 'compressed': COMPRESSED.name,
              'compressed_bytes': COMPRESSED.stat().st_size, 'compressed_sha256': sha256(COMPRESSED), 'esp_mib': ESP_MIB,
              'root_mib': root_mib, 'root_uuid': CONFIG['root']['uuid'], 'esp_uuid': f'{fat[:4]}-{fat[4:]}',
              'kernel': CONFIG['boot']['kernel_release'], 'loader': CONFIG['boot']['loader_release']}
    (DOCS / 'image.json').write_text(json.dumps(record, indent=2) + '\n')
    (IMAGES / (OUTPUT.name + '.sha256')).write_text(f"{record['sha256']}  {OUTPUT.name}\n")
    (IMAGES / (COMPRESSED.name + '.sha256')).write_text(f"{record['compressed_sha256']}  {COMPRESSED.name}\n")
    print(f'Imagen USB lista: {OUTPUT} ({size / 1024**3:.2f} GiB); comprimida: {COMPRESSED} '
          f'({COMPRESSED.stat().st_size / 1024**3:.2f} GiB)')


if __name__ == '__main__':
    os.umask(0o022)
    main()
