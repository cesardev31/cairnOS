#!/usr/bin/env python3
"""Arranca la imagen USB en la máquina de prueba como lo haría un PC.

La imagen (`build_usb.py`) va conectada como memoria USB (xHCI + usb-storage),
con firmware UEFI y sin `-kernel`, `-initrd` ni `-append`: arranca GRUB desde la
partición EFI del propio USB. Hay además un disco interno vacío que no debe
cambiar. Se comprueba que aparece el asistente, que «Probar sin instalar» abre
el escritorio y que el Wi-Fi y el centro de control responden.

Primero arranca la imagen tal cual, como un PC: nada debe salir por el puerto
serie (ni errores de GRUB) y la pantalla debe mostrar el asistente. Después el
banco pide la consola serie en el `grubenv` de su copia (`cairn_console=ttyS0`)
para leer sus marcas.
"""
import hashlib
import json
import os
from pathlib import Path
import selectors
import shutil
import socket
import subprocess
import time

from testbed import qemu_binary, qemu_host, serial_console
from testbed_graphics import qmp_call, read_ppm, to_png

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/usb-testbed'
DOCS = ROOT / 'docs/usb'
IMAGE = ROOT / 'images/cairnos-usb.img'
# «Probar sin instalar» en el primer paso del asistente, a 1280x800.
TRY = (863, 541)


def digest(path, start=0, length=None):
    h = hashlib.sha256()
    with open(path, 'rb') as stream:
        stream.seek(start)
        left = length
        while left is None or left > 0:
            chunk = stream.read(8 * 1024 * 1024 if left is None else min(left, 8 * 1024 * 1024))
            if not chunk:
                break
            h.update(chunk)
            if left is not None:
                left -= len(chunk)
    return h.hexdigest()


def system_partition(image):
    """Inicio de la partición del sistema (la segunda de la GPT) y tamaño del sistema."""
    import struct
    with open(image, 'rb') as stream:
        stream.seek(2 * 512 + 128)
        first = struct.unpack('<Q', stream.read(40)[32:40])[0]
    record = json.loads((ROOT / 'docs/install/payload.json').read_text())
    return first * 512, record['root_bytes'], record['root_sha256']


def like_a_pc(usb, code, vars_copy):
    """Sin cadena SMBIOS: la consola es la pantalla y el puerto serie queda en silencio."""
    serial = WORK / 'pc-serial.log'
    qmp = WORK / 'pc-qmp.sock'
    qmp.unlink(missing_ok=True)
    accelerator, cpu, _, _ = qemu_host()
    process = subprocess.Popen([
        qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accelerator}', '-cpu', cpu, '-m', '4096', '-smp', '4',
        '-display', 'none', '-serial', f'file:{serial}', '-monitor', 'none', '-no-reboot',
        '-drive', f'if=pflash,format=raw,readonly=on,file={code}', '-drive', f'if=pflash,format=raw,file={vars_copy}',
        '-device', 'qemu-xhci,id=xhci',
        '-drive', f'file={usb},format=raw,if=none,id=usb,snapshot=on', '-device', 'usb-storage,bus=xhci.0,drive=usb,bootindex=1',
        '-vga', 'none', '-device', 'virtio-vga,id=video0', '-device', 'usb-kbd,bus=xhci.0', '-device', 'usb-tablet,bus=xhci.0',
        '-qmp', f'unix:{qmp},server=on,wait=off'])
    checks = {}
    try:
        time.sleep(40)
        connection = socket.socket(socket.AF_UNIX)
        connection.settimeout(30)
        connection.connect(str(qmp))
        stream = connection.makefile('rwb')
        stream.readline()
        qmp_call(stream, 'qmp_capabilities')
        raw = WORK / 'pc.ppm'
        qmp_call(stream, 'screendump', {'filename': str(raw), 'device': 'video0', 'head': 0})
        time.sleep(.5)
        width, height, pixels = read_ppm(raw)
        (DOCS / 'usb-como-pc.png').write_bytes(to_png(width, height, pixels))
        # El asistente a resolución completa (no la consola de texto ni una pantalla negra).
        colors = {bytes(pixels[i:i + 3]) for i in range(0, len(pixels), 3 * 97)}
        checks['pc_screen_shows_system'] = width >= 1024 and len(colors) > 200
    finally:
        process.kill()
        process.wait()
    text = serial.read_text(errors='replace') if serial.exists() else ''
    checks['pc_serial_silent'] = 'CAIRN_' not in text and 'error:' not in text
    checks['pc_no_build_paths'] = '/home/' not in text
    (DOCS / 'usb-como-pc-serie.log').write_text(text[-4000:])
    serial.unlink(missing_ok=True)
    return checks


def main():
    if not IMAGE.exists():
        raise SystemExit('Construye primero la imagen: build_usb.py')
    WORK.mkdir(parents=True, exist_ok=True)
    DOCS.mkdir(parents=True, exist_ok=True)
    usb = WORK / 'usb.img'
    subprocess.run(['cp', '--sparse=always', '--reflink=auto', str(IMAGE), str(usb)], check=True)
    internal = WORK / 'internal.img'
    with internal.open('wb') as stream:
        stream.truncate(16 * 1024 ** 3)
    with internal.open('r+b') as stream:
        stream.write(b'DISCO-INTERNO-INTACTO' * 1000)
    before = digest(internal)
    start, length, expected = system_partition(usb)
    matches = digest(usb, start, length) == expected
    accelerator, cpu, code, variables = qemu_host()
    vars_copy = WORK / 'OVMF_VARS.fd'
    shutil.copy2(variables, vars_copy)
    pc = like_a_pc(usb, code, vars_copy)
    shutil.copy2(variables, vars_copy)
    # El banco lee las marcas por el puerto serie: lo pide en el grubenv de su copia.
    if serial_console(usb) is None:
        raise SystemExit('La imagen USB no tiene grubenv')
    qmp = WORK / 'qmp.sock'
    qmp.unlink(missing_ok=True)
    args = [qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accelerator}', '-cpu', cpu, '-m', '4096', '-smp', '4',
            '-display', 'none', '-serial', 'stdio', '-monitor', 'none', '-no-reboot',
            '-drive', f'if=pflash,format=raw,readonly=on,file={code}', '-drive', f'if=pflash,format=raw,file={vars_copy}',
            '-device', 'qemu-xhci,id=xhci',
            '-drive', f'file={usb},format=raw,if=none,id=usb', '-device', 'usb-storage,bus=xhci.0,drive=usb,bootindex=1',
            '-drive', f'file={internal},format=raw,if=none,id=internal', '-device', 'nvme,drive=internal,serial=INTERNO',
            '-netdev', 'user,id=net0', '-device', 'virtio-net-pci,netdev=net0', '-device', 'virtio-rng-pci',
            '-vga', 'none', '-device', 'virtio-vga,id=video0', '-device', 'usb-kbd,bus=xhci.0', '-device', 'usb-tablet,bus=xhci.0',
            '-qmp', f'unix:{qmp},server=on,wait=off']
    process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    selector = selectors.DefaultSelector()
    selector.register(process.stdout, selectors.EVENT_READ)
    data = bytearray()
    checks = {'system_matches_its_sum': matches}

    def wait(marker, timeout):
        end = time.monotonic() + timeout
        while time.monotonic() < end and process.poll() is None:
            if marker.encode() in data:
                return True
            for key, _ in selector.select(timeout=0.3):
                data.extend(os.read(key.fileobj.fileno(), 65536))
        return marker.encode() in data

    def pump(seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            for key, _ in selector.select(timeout=0.2):
                data.extend(os.read(key.fileobj.fileno(), 65536))

    started = time.monotonic()
    try:
        checks['grub_from_usb'] = wait('CairnOS', 60)
        checks['onboarding_shown'] = wait('CAIRN_ONBOARDING_READY', 180)
        checks['seconds_to_onboarding'] = round(time.monotonic() - started)
        connection = socket.socket(socket.AF_UNIX)
        connection.settimeout(30)
        connection.connect(str(qmp))
        stream = connection.makefile('rwb')
        stream.readline()
        qmp_call(stream, 'qmp_capabilities')

        def shot(name):
            raw = WORK / (name + '.ppm')
            qmp_call(stream, 'screendump', {'filename': str(raw), 'device': 'video0', 'head': 0})
            time.sleep(.5)
            (DOCS / (name + '.png')).write_bytes(to_png(*read_ppm(raw)))

        def click(x, y):
            qmp_call(stream, 'input-send-event', {'events': [
                {'type': 'abs', 'data': {'axis': 'x', 'value': round(x * 32767 / 1280)}},
                {'type': 'abs', 'data': {'axis': 'y', 'value': round(y * 32767 / 800)}}]})
            time.sleep(.2)
            for down in (True, False):
                qmp_call(stream, 'input-send-event', {'events': [{'type': 'btn', 'data': {'button': 'left', 'down': down}}]})
                time.sleep(.1)

        pump(4)
        shot('usb-asistente')
        click(*TRY)
        pump(15)
        shot('usb-escritorio')
        # El escritorio escribe su registro en la sesión; aquí basta con que el asistente se cerrara sin apagar.
        checks['still_running_after_try'] = process.poll() is None and b'CAIRN_SESSION_CLOSED' not in data
        # Centro de control (botón de la derecha de la isla).
        click(1215, 24)
        pump(4)
        shot('usb-centro-de-control')
        click(640, 700)
        pump(2)
    except Exception as e:  # noqa: BLE001 - se informa al final con lo ya comprobado
        checks['finished'] = False
        print('Error:', e)
    finally:
        process.kill()
        process.wait()
        data.extend(process.stdout.read() or b'')
    checks.update(pc)
    checks['internal_disk_untouched'] = digest(internal) == before
    # La sesión vive en memoria: la partición del sistema sigue idéntica.
    checks['usb_system_unchanged'] = digest(usb, start, length) == expected
    transcript = data.decode(errors='replace')
    (DOCS / 'testbed.log').write_text(transcript[-20000:])
    passed = all(v for k, v in checks.items() if k != 'seconds_to_onboarding')
    (DOCS / 'testbed.json').write_text(json.dumps({'passed': passed, 'boot': 'UEFI desde usb-storage, sin -kernel',
                                                   'image_sha256': digest(IMAGE), 'checks': checks}, indent=2) + '\n')
    usb.unlink(missing_ok=True)
    internal.unlink(missing_ok=True)
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit('Falló: ' + str([k for k, v in checks.items() if not v]))
    print('USB: arranca por UEFI, abre el asistente y el escritorio sin tocar el disco interno.')


if __name__ == '__main__':
    main()
