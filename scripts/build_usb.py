#!/usr/bin/env python3
"""Medio de instalación de CairnOS: una ISO híbrida para UEFI.

Toma el medio live (`build_install_media.py` → `images/cairn-live.ext4`) y crea
`images/cairnos.iso`, que sirve igual:

- **con Ventoy**: se copia el archivo a la memoria. La ISO se marca
  «VENTOY COMPATIBLE» y el init la encuentra por la variable UEFI que deja Ventoy;
- **grabada** con `dd`, balenaEtcher, GNOME Discos o Rufus en modo DD: lleva una
  tabla GPT con la partición EFI;
- **copiada** con Rufus en modo ISO: los archivos de arranque también están en
  el sistema de archivos de la ISO, así que funcionan desde una FAT32.

Contenido: GRUB, kernel, initramfs, `cairn.cfg` y `grubenv` (escritos por
`cairn-boot sync --live`, igual que en un sistema instalado) y la raíz en
`/cairn/root.img`. El kernel recibe `cairn.live=1`, el UUID de la raíz y su suma
y tamaño; el init la monta en solo lectura con una capa en memoria y el
instalador la copia. Nada de lo que se haga en la sesión live toca el USB ni los
discos del equipo, salvo que se elija instalar. Ver `docs/usb/README.md`.
"""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

from build_boot import boot_root
from build_install_media import live_args

ROOT = Path(__file__).resolve().parent.parent
IMAGES = ROOT / 'images'
WORK = ROOT / 'build/usb'
DOCS = ROOT / 'docs/usb'
LIVE = IMAGES / 'cairn-live.ext4'
OUTPUT = IMAGES / 'cairnos.iso'
CONFIG = tomllib.loads((ROOT / 'config/resources.toml').read_text())
MIB = 1024 ** 2
ESP_MIB = 128
ESP_TYPE = 'C12A7328-F81F-11D2-BA4B-00A0C93EC93B'


def run(args, **kwargs):
    print('Ejecutando:', ' '.join(map(str, args)), flush=True)
    return subprocess.run(list(map(str, args)), check=True, **kwargs)


def sha256(path):
    digest = hashlib.sha256()
    with path.open('rb') as stream:
        for chunk in iter(lambda: stream.read(8 * MIB), b''):
            digest.update(chunk)
    return digest.hexdigest()


def main():
    if not LIVE.exists():
        raise SystemExit('Falta el medio live; ejecuta build_install_media.py')
    for name in ('cairn-boot', 'BOOTX64.EFI', f"vmlinuz-{CONFIG['boot']['kernel_release']}", 'initramfs.cpio.gz'):
        if not (IMAGES / name).exists():
            raise SystemExit(f'Falta images/{name}; ejecuta build_boot.py')
    if shutil.which('xorriso') is None:
        raise SystemExit('Falta xorriso: ejecuta con ./scripts/in_builder.sh')
    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)
    DOCS.mkdir(parents=True, exist_ok=True)

    # Arranque: la misma herramienta y plantilla que usa el sistema instalado.
    serial = hashlib.sha256(b'cairnos-usb-esp').hexdigest()[:8]
    fat = serial.upper()
    staging = boot_root('usb')
    (staging / 'etc/cairn/boot-args').write_text(live_args() + '\n')
    tree = WORK / 'iso'
    tree.mkdir()
    run([IMAGES / 'cairn-boot', 'sync', '--root', staging, '--esp', tree, '--esp-uuid', f'{fat[:4]}-{fat[4:]}',
         '--root-uuid', CONFIG['root']['uuid'], '--live'])
    boot_files = sorted(tree.iterdir())

    # Imagen EFI (El Torito y partición EFI de la GPT) con esos mismos archivos.
    esp = WORK / 'efiboot.img'
    with esp.open('wb') as stream:
        stream.truncate(ESP_MIB * MIB)
    run(['mkfs.vfat', '-F', '32', '-n', 'CAIRN_USB', '-i', serial, esp], capture_output=True)
    run(['mcopy', '-i', esp, '-s', *boot_files, '::/'])

    # La raíz va dentro de la ISO; un enlace duro evita copiar cientos de MB.
    (tree / 'cairn').mkdir(exist_ok=True)
    try:
        os.link(LIVE, tree / 'cairn/root.img')
    except OSError:
        shutil.copy2(LIVE, tree / 'cairn/root.img')

    temporary = OUTPUT.with_suffix('.new')
    temporary.unlink(missing_ok=True)
    run(['xorriso', '-as', 'mkisofs', '-iso-level', '3', '-full-iso9660-filenames',
         '-joliet', '-joliet-long', '-rational-rock',
         '-volid', 'CAIRNOS', '-publisher', 'CairnOS',
         # Ventoy: con esta marca no toca el arranque y deja la variable VentoyOsParam.
         '-appid', 'VENTOY COMPATIBLE',
         '-partition_offset', '16',
         '-append_partition', '2', ESP_TYPE, esp, '-appended_part_as_gpt',
         '-e', '--interval:appended_partition_2:all::', '-no-emul-boot',
         '-output', temporary, tree],
        env={**os.environ, 'SOURCE_DATE_EPOCH': '1767225600'}, capture_output=True)
    temporary.replace(OUTPUT)
    shutil.rmtree(WORK)

    record = {'image': OUTPUT.name, 'bytes': OUTPUT.stat().st_size, 'sha256': sha256(OUTPUT),
              'format': 'ISO 9660 híbrida (UEFI): El Torito + GPT con partición EFI',
              'ventoy_compatible': True, 'esp_mib': ESP_MIB, 'root_file': '/cairn/root.img',
              'root_bytes': LIVE.stat().st_size, 'root_uuid': CONFIG['root']['uuid'], 'esp_uuid': f'{fat[:4]}-{fat[4:]}',
              'kernel': CONFIG['boot']['kernel_release'], 'loader': CONFIG['boot']['loader_release']}
    (DOCS / 'image.json').write_text(json.dumps(record, indent=2) + '\n')
    (IMAGES / (OUTPUT.name + '.sha256')).write_text(f"{record['sha256']}  {OUTPUT.name}\n")
    for old in ('cairnos-usb.img', 'cairnos-usb.img.sha256', 'cairnos-usb.img.xz', 'cairnos-usb.img.xz.sha256'):
        (IMAGES / old).unlink(missing_ok=True)
    print(f'ISO lista: {OUTPUT} ({record["bytes"] / 1024**3:.2f} GiB)')


if __name__ == '__main__':
    os.umask(0o022)
    main()
