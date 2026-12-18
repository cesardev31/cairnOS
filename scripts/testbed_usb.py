#!/usr/bin/env python3
"""Arranca la ISO de CairnOS en la máquina de prueba de las cuatro formas en que
se usa en un PC, siempre por UEFI y sin `-kernel`, `-initrd` ni `-append`:

1. **como un PC**: la ISO grabada en una memoria USB, tal cual. Nada debe salir
   por el puerto serie (ni errores de GRUB) y la pantalla debe mostrar el asistente;
2. **grabada** (dd, balenaEtcher, Rufus en modo DD): además se recorre el
   asistente («Probar sin instalar», centro de control) y se comprueba que ni el
   disco interno ni la memoria cambian;
3. **Rufus en modo ISO**: los archivos de la ISO copiados a una memoria FAT32;
4. **Ventoy**: el firmware arranca la ISO como disco virtual (lo que hace Ventoy),
   Linux solo ve una memoria FAT32 con `cairnos.iso` dentro y la variable UEFI
   `VentoyOsParam` dice dónde está, con el formato que documenta Ventoy.

Desde la segunda, el banco pide la consola serie en el `grubenv` de su copia
(`cairn_console=ttyS0`) para leer las marcas del sistema, entre ellas
`CAIRN_LIVE_MEDIUM`, que dice cómo encontró el init la raíz.
"""
import hashlib
import json
import os
from pathlib import Path
import selectors
import shutil
import socket
import struct
import subprocess
import time
import uuid

from testbed import qemu_binary, qemu_host, serial_console
from testbed_graphics import qmp_call, read_ppm, to_png

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/usb-testbed'
DOCS = ROOT / 'docs/usb'
IMAGE = ROOT / 'images/cairnos.iso'
MIB = 1024 ** 2
# «Probar sin instalar» en el primer paso del asistente, a 1280x800.
TRY = (863, 541)
VENTOY_GUID = uuid.UUID('77772020-2e77-6576-6e74-6f792e6e6574')
# Almacenes de variables de edk2: autenticado (cabecera de 60 bytes) y normal (32).
AUTHENTICATED_STORE = uuid.UUID('aaf32c78-947b-439a-a180-2e144ec37792').bytes_le
PLAIN_STORE = uuid.UUID('ddcf3616-3275-4164-98b6-fe85707ffe7d').bytes_le


def digest(path):
    h = hashlib.sha256()
    with open(path, 'rb') as stream:
        for chunk in iter(lambda: stream.read(8 * MIB), b''):
            h.update(chunk)
    return h.hexdigest()


def add_uefi_variable(path, name, guid, data, attributes=7):
    """Añade una variable al almacén de una copia de OVMF_VARS (lo que haría el firmware)."""
    raw = bytearray(path.read_bytes())
    store = struct.unpack_from('<H', raw, 0x30)[0]  # Longitud de la cabecera del volumen.
    kind = bytes(raw[store:store + 16])
    if kind not in (AUTHENTICATED_STORE, PLAIN_STORE):
        raise RuntimeError('Almacén de variables UEFI desconocido')
    authenticated = kind == AUTHENTICATED_STORE
    header = 60 if authenticated else 32
    sizes = 36 if authenticated else 8
    end = store + struct.unpack_from('<I', raw, store + 16)[0]
    offset = store + 28
    while offset + header <= end and struct.unpack_from('<H', raw, offset)[0] == 0x55AA:
        name_size, data_size = struct.unpack_from('<II', raw, offset + sizes)
        offset = (offset + header + name_size + data_size + 3) & ~3
    encoded = (name + '\0').encode('utf-16-le')
    if authenticated:
        head = struct.pack('<HBBIQ16sIII16s', 0x55AA, 0x3F, 0, attributes, 0, b'\0' * 16, 0,
                           len(encoded), len(data), guid.bytes_le)
    else:
        head = struct.pack('<HBBIII16s', 0x55AA, 0x3F, 0, attributes, len(encoded), len(data), guid.bytes_le)
    record = head + encoded + data
    if offset + len(record) > end or any(b != 0xFF for b in raw[offset:offset + len(record)]):
        raise RuntimeError('No hay sitio libre en el almacén de variables')
    raw[offset:offset + len(record)] = record
    path.write_bytes(raw)


def ventoy_param(disk_guid, disk_size, partition, path, iso_size):
    """`ventoy_os_param` (512 bytes) como lo documenta Ventoy; FAT32 = 5."""
    param = bytearray(512)
    param[0:16] = b'  www.ventoy.net'
    param[17:33] = disk_guid
    struct.pack_into('<QHH', param, 33, disk_size, partition, 5)
    encoded = path.encode()
    param[45:45 + len(encoded)] = encoded
    struct.pack_into('<Q', param, 429, iso_size)
    param[16] = (-sum(param)) & 0xFF
    return bytes(param)


def fat_disk(output, files, size, label, disk_guid=None):
    """Memoria con MBR y una partición FAT32 desde 1 MiB con `files` en la raíz."""
    part = output.with_suffix('.part')
    with part.open('wb') as stream:
        stream.truncate(size - MIB)
    subprocess.run(['mkfs.vfat', '-F', '32', '-n', label, str(part)], check=True, capture_output=True)
    subprocess.run(['mcopy', '-i', str(part), '-s', *map(str, files), '::/'], check=True)
    sectors = size // 512
    mbr = bytearray(512)
    if disk_guid:
        mbr[384:400] = disk_guid  # Donde Ventoy escribe el GUID de su disco.
    mbr[440:444] = b'CRNS'
    mbr[446:462] = struct.pack('<B3sB3sII', 0x80, b'\x00\x21\x00', 0x0C, b'\xfe\xff\xff', 2048, sectors - 2048)
    mbr[510:512] = b'\x55\xaa'
    with output.open('wb') as stream:
        stream.truncate(size)
        stream.write(mbr)
        stream.seek(MIB)
        with part.open('rb') as source:
            shutil.copyfileobj(source, stream, 8 * MIB)
    part.unlink()


class Machine:
    """Una máquina de prueba que arranca por UEFI y se lee por el puerto serie."""

    def __init__(self, name, drives, serial=True, variables=None):
        accelerator, cpu, code, source = qemu_host()
        self.vars = WORK / f'{name}-OVMF_VARS.fd'
        shutil.copy2(variables or source, self.vars)
        self.qmp = WORK / f'{name}-qmp.sock'
        self.qmp.unlink(missing_ok=True)
        self.serial_log = WORK / f'{name}-serie.log'
        self.serial_log.unlink(missing_ok=True)
        args = [qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accelerator}', '-cpu', cpu,
                '-m', '4096', '-smp', '4', '-display', 'none', '-monitor', 'none', '-no-reboot',
                '-serial', 'stdio' if serial else f'file:{self.serial_log}',
                '-drive', f'if=pflash,format=raw,readonly=on,file={code}', '-drive', f'if=pflash,format=raw,file={self.vars}',
                '-device', 'qemu-xhci,id=xhci', *drives,
                '-netdev', 'user,id=net0', '-device', 'virtio-net-pci,netdev=net0', '-device', 'virtio-rng-pci',
                '-vga', 'none', '-device', 'virtio-vga,id=video0', '-device', 'usb-kbd,bus=xhci.0', '-device', 'usb-tablet,bus=xhci.0',
                '-qmp', f'unix:{self.qmp},server=on,wait=off']
        self.process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE if serial else None,
                                        stderr=subprocess.STDOUT if serial else None)
        self.data = bytearray()
        self.selector = selectors.DefaultSelector()
        if serial:
            self.selector.register(self.process.stdout, selectors.EVENT_READ)
        self.stream = None

    def pump(self, seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if not self.selector.get_map():
                time.sleep(0.2)
                continue
            for key, _ in self.selector.select(timeout=0.2):
                self.data.extend(os.read(key.fileobj.fileno(), 65536))

    def wait(self, marker, timeout):
        end = time.monotonic() + timeout
        while time.monotonic() < end and self.process.poll() is None and marker.encode() not in self.data:
            self.pump(0.3)
        return marker.encode() in self.data

    def connect(self):
        connection = socket.socket(socket.AF_UNIX)
        connection.settimeout(30)
        connection.connect(str(self.qmp))
        self.stream = connection.makefile('rwb')
        self.stream.readline()
        qmp_call(self.stream, 'qmp_capabilities')

    def shot(self, name):
        raw = WORK / (name + '.ppm')
        qmp_call(self.stream, 'screendump', {'filename': str(raw), 'device': 'video0', 'head': 0})
        time.sleep(.5)
        width, height, pixels = read_ppm(raw)
        (DOCS / (name + '.png')).write_bytes(to_png(width, height, pixels))
        return width, height, pixels

    def click(self, x, y):
        qmp_call(self.stream, 'input-send-event', {'events': [
            {'type': 'abs', 'data': {'axis': 'x', 'value': round(x * 32767 / 1280)}},
            {'type': 'abs', 'data': {'axis': 'y', 'value': round(y * 32767 / 800)}}]})
        time.sleep(.2)
        for down in (True, False):
            qmp_call(self.stream, 'input-send-event', {'events': [{'type': 'btn', 'data': {'button': 'left', 'down': down}}]})
            time.sleep(.1)

    def stop(self, log=None):
        self.process.kill()
        self.process.wait()
        if self.process.stdout:
            self.data.extend(self.process.stdout.read() or b'')
        text = self.data.decode(errors='replace')
        if self.serial_log.exists():
            text = self.serial_log.read_text(errors='replace')
        if log:
            (DOCS / log).write_text(text[-20000:])
        return text


def usb(drive, name, extra=''):
    return ['-drive', f'file={drive},format=raw,if=none,id={name}{extra}',
            '-device', f'usb-storage,bus=xhci.0,drive={name},bootindex=1']


def like_a_pc(iso):
    """Sin consola serie pedida: la pantalla muestra el sistema y el puerto serie calla."""
    vm = Machine('pc', usb(iso, 'usb', ',snapshot=on'), serial=False)
    checks = {}
    try:
        time.sleep(40)
        vm.connect()
        width, _, pixels = vm.shot('usb-como-pc')
        # El asistente a resolución completa (no la consola de texto ni una pantalla negra).
        colors = {bytes(pixels[i:i + 3]) for i in range(0, len(pixels), 3 * 97)}
        checks['pc_screen_shows_system'] = width >= 1024 and len(colors) > 200
    finally:
        text = vm.stop('usb-como-pc-serie.log')
    checks['pc_serial_silent'] = 'CAIRN_' not in text and 'error:' not in text
    checks['pc_no_build_paths'] = '/home/' not in text
    return checks


def written(iso):
    """Grabada en la memoria: el recorrido del asistente, sin tocar discos."""
    internal = WORK / 'internal.img'
    with internal.open('wb') as stream:
        stream.truncate(16 * 1024 ** 3)
        stream.write(b'DISCO-INTERNO-INTACTO' * 1000)
    before, iso_before = digest(internal), digest(iso)
    vm = Machine('grabada', usb(iso, 'usb') + [
        '-drive', f'file={internal},format=raw,if=none,id=internal', '-device', 'nvme,drive=internal,serial=INTERNO'])
    checks = {}
    started = time.monotonic()
    try:
        checks['written_grub'] = vm.wait('CairnOS', 60)
        checks['written_found_in_iso'] = vm.wait('CAIRN_LIVE_MEDIUM=iso', 120)
        checks['written_onboarding'] = vm.wait('CAIRN_ONBOARDING_READY', 180)
        checks['seconds_to_onboarding'] = round(time.monotonic() - started)
        vm.connect()
        vm.pump(4)
        vm.shot('usb-asistente')
        vm.click(*TRY)
        vm.pump(15)
        vm.shot('usb-escritorio')
        checks['written_still_running_after_try'] = vm.process.poll() is None and b'CAIRN_SESSION_CLOSED' not in vm.data
        vm.click(1215, 24)  # Centro de control (botón de la derecha de la isla).
        vm.pump(4)
        vm.shot('usb-centro-de-control')
    except Exception as e:  # noqa: BLE001 - se informa con lo ya comprobado
        checks['written_finished'] = False
        print('Error:', e)
    finally:
        vm.stop('testbed.log')
    checks['written_internal_disk_untouched'] = digest(internal) == before
    # La sesión vive en memoria: la memoria USB sigue idéntica.
    checks['written_usb_unchanged'] = digest(iso) == iso_before
    internal.unlink()
    return checks


def rufus(iso):
    """Rufus en modo ISO: los archivos de la ISO en una memoria FAT32."""
    files = WORK / 'rufus-files'
    if files.exists():
        shutil.rmtree(files)
    # xorriso vive en el contenedor de construcción, como al crear la ISO.
    subprocess.run([str(ROOT / 'scripts/in_builder.sh'), 'xorriso', '-osirrox', 'on', '-indev', str(iso),
                    '-extract', '/', str(files)], check=True, capture_output=True)
    files.chmod(0o755)  # xorriso deja las carpetas extraídas en solo lectura.
    for path in files.rglob('*'):
        path.chmod(0o755 if path.is_dir() else 0o644)
    disk = WORK / 'rufus.img'
    fat_disk(disk, sorted(files.iterdir()), 2 * 1024 ** 3, 'CAIRNOS')
    shutil.rmtree(files)
    vm = Machine('rufus', usb(disk, 'usb'))
    checks = {}
    try:
        checks['rufus_found_in_fat'] = vm.wait('CAIRN_LIVE_MEDIUM=fat', 150)
        checks['rufus_onboarding'] = vm.wait('CAIRN_ONBOARDING_READY', 180)
    finally:
        vm.stop('rufus.log')
    disk.unlink()
    return checks


def ventoy(iso):
    """Ventoy: la ISO es un archivo; el firmware la arranca como disco virtual."""
    disk = WORK / 'ventoy.img'
    size = 2 * 1024 ** 3
    guid = hashlib.sha256(b'cairn-ventoy-testbed').digest()[:16]
    named = WORK / 'ventoy-files/cairnos.iso'
    named.parent.mkdir()
    os.link(iso, named)
    fat_disk(disk, [named], size, 'Ventoy', disk_guid=guid)
    shutil.rmtree(named.parent)
    _, _, _, source = qemu_host()
    variables = WORK / 'ventoy-vars.fd'
    shutil.copy2(source, variables)
    add_uefi_variable(variables, 'VentoyOsParam', VENTOY_GUID,
                      ventoy_param(guid, size, 1, '/cairnos.iso', iso.stat().st_size))
    # El kernel de CairnOS no trae lector de CD: igual que con Ventoy, Linux no ve la
    # ISO como disco y tiene que encontrarla dentro de la memoria.
    drives = ['-drive', f'file={iso},format=raw,if=none,id=cd,media=cdrom,readonly=on',
              '-device', 'ide-cd,drive=cd,bus=ide.1,bootindex=1',
              '-drive', f'file={disk},format=raw,if=none,id=usb', '-device', 'usb-storage,bus=xhci.0,drive=usb']
    vm = Machine('ventoy', drives, variables=variables)
    checks = {}
    try:
        checks['ventoy_found_by_variable'] = vm.wait('CAIRN_LIVE_MEDIUM=ventoy', 150)
        checks['ventoy_onboarding'] = vm.wait('CAIRN_ONBOARDING_READY', 180)
    finally:
        vm.stop('ventoy.log')
    disk.unlink()
    variables.unlink()
    return checks


def main():
    if not IMAGE.exists():
        raise SystemExit('Construye primero la ISO: build_usb.py')
    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)
    DOCS.mkdir(parents=True, exist_ok=True)
    iso = WORK / 'cairnos.iso'
    shutil.copy2(IMAGE, iso)
    checks = like_a_pc(iso)
    # Desde aquí el banco lee las marcas por el puerto serie.
    if serial_console(iso) is None:
        raise SystemExit('La ISO no tiene grubenv')
    checks.update(written(iso))
    checks.update(rufus(iso))
    checks.update(ventoy(iso))
    shutil.rmtree(WORK)
    passed = all(v for k, v in checks.items() if k != 'seconds_to_onboarding')
    record = {'passed': passed, 'image': IMAGE.name, 'image_sha256': digest(IMAGE),
              'boot': 'UEFI, sin -kernel; grabada, copiada (Rufus modo ISO) y dentro de Ventoy', 'checks': checks}
    (DOCS / 'testbed.json').write_text(json.dumps(record, indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit('Falló: ' + str([k for k, v in checks.items() if not v]))
    print('ISO: arranca grabada, copiada por Rufus y desde Ventoy; abre el asistente sin tocar los discos.')


if __name__ == '__main__':
    main()
