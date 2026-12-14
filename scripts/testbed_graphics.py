#!/usr/bin/env python3
"""Validación DRM/KMS en disco de prueba: KVM/HVF obligatorio, nunca TCG."""
import json
import os
from pathlib import Path
import platform
import secrets
import selectors
import socket
import struct
import zlib
import subprocess
import time

from accounts import hash_password
from root_image import install_shadow
from platform_tools import run_linux
from testbed_base import command

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/graphics/testbed'
DOCS = ROOT / 'docs/graphics'


def qmp_call(stream, name, arguments=None):
    stream.write((json.dumps({'execute': name, 'arguments': arguments or {}}) + '\n').encode())
    stream.flush()
    while True:
        line = stream.readline()
        if not line:
            raise RuntimeError('QMP cerró la conexión')
        reply = json.loads(line)
        if 'error' in reply:
            raise RuntimeError(str(reply['error']))
        if 'return' in reply:
            return reply['return']


# virgl acelera el renderizado, pero QEMU no puede capturar un scanout GL
# con egl-headless. Por eso la visibilidad de píxeles se comprueba en una
# segunda pasada con scanout 2D, donde Mesa recurre al renderizado por software.
PASS_CHECKS = {
    'accelerated': None,  # todas salvo window_pixels_visible
    'scanout': ('font_shaping', 'renderer_identified', 'window_pixels_visible', 'clean_shutdown',
                'transcript_complete'),
}


def boot_pass(mode):
    accelerated = mode == 'accelerated' and platform.system() == 'Linux'
    WORK.mkdir(parents=True, exist_ok=True)
    DOCS.mkdir(parents=True, exist_ok=True)
    source = ROOT / 'images/cairn-graphics.ext4'
    if not source.exists():
        raise RuntimeError('Construye primero graphics-system')
    image = WORK / 'root.ext4'
    if image.exists():
        image.unlink()
    run_linux(['cp', '--reflink=auto', '--sparse=always', source, image], check=True)
    image.chmod(0o600)
    password = secrets.token_urlsafe(24)
    install_shadow(image, hash_password(password))
    args = command(image)
    # Toda elección de GPU virtual y QMP queda en el banco de pruebas.
    if mode == 'scanout':
        display = 'none'
    else:
        display = 'egl-headless' if accelerated else 'cocoa'
    args[args.index('-display') + 1] = display
    args += ['-vga', 'none', '-device', ('virtio-vga-gl' if accelerated else 'virtio-vga') + ',id=video0',
             '-device', 'virtio-keyboard-pci', '-device', 'virtio-tablet-pci']
    qmp = WORK / 'qmp.sock'
    qmp.unlink(missing_ok=True)
    (WORK / 'screen.ppm').unlink(missing_ok=True)
    args += ['-qmp', f'unix:{qmp},server=on,wait=off']
    boot = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    selector = selectors.DefaultSelector()
    selector.register(boot.stdout, selectors.EVENT_READ)
    data = bytearray()
    stage, position = 0, 0
    started = time.monotonic()
    injected = False
    screendump_error = None
    errors = []
    try:
        while boot.poll() is None and time.monotonic() - started < 180:
            for key, _ in selector.select(.2):
                chunk = os.read(key.fileobj.fileno(), 65536)
                if chunk:
                    data.extend(chunk)
            tail = bytes(data[position:])
            outgoing = None
            if stage == 0 and b'login:' in tail:
                outgoing = 'cairn\n'; stage = 1
            elif stage == 1 and b'Password:' in tail:
                outgoing = password + '\n'; stage = 2
            elif stage == 2 and b'cairn$ ' in tail:
                # La espera del socket y la duración están acotadas; fallo != éxito.
                outgoing = ("export XDG_RUNTIME_DIR=/run/user/1000; cairn-wayland-check --fonts; font_rc=$?; "
                            "cairn-session --socket cairn-check --frames 1200 >/tmp/drm.log 2>&1 & compositor=$!; "
                            "n=0; while ! test -S /run/user/1000/cairn-check; do "
                            "sleep 0.1; n=$((n+1)); test $n -lt 100 || break; done; "
                            "WAYLAND_DISPLAY=cairn-check cairn-wayland-check 600 >/tmp/client.log 2>&1 & checker=$!; "
                            "sleep 2; echo CAIRN_GRAPHICS_INPUT_READY; wait $checker; client_rc=$?; "
                            "wait $compositor; compositor_rc=$?; "
                            "cat /tmp/drm.log /tmp/client.log; "
                            "echo CAIRN_GRAPHICS_CLIENT_RC=$client_rc; echo CAIRN_GRAPHICS_COMPOSITOR_RC=$compositor_rc; "
                            "echo CAIRN_GRAPHICS_FONT_RC=$font_rc; "
                            "cat $HOME/.local/state/cairn/frames.jsonl; echo CAIRN_GRAPHICS_DONE; "
                            # La consola serie se vacía antes de cerrar la sesión.
                            "sleep 2; exit\n")
                stage = 3
            if outgoing:
                boot.stdin.write(outgoing.encode()); boot.stdin.flush(); position = len(data)
            # El cliente ya debe estar mapeado antes de enviar entrada al seat.
            if stage == 3 and not injected and b'CAIRN_GRAPHICS_INPUT_READY\r\n' in data and qmp.exists():
                with socket.socket(socket.AF_UNIX) as connection:
                    connection.settimeout(5)
                    connection.connect(str(qmp))
                    with connection.makefile('rwb') as stream:
                        json.loads(stream.readline())
                        qmp_call(stream, 'qmp_capabilities')
                        qmp_call(stream, 'input-send-event', {'events': [
                            {'type': 'abs', 'data': {'axis': 'x', 'value': 5000}},
                            {'type': 'abs', 'data': {'axis': 'y', 'value': 7000}},
                        ]})
                        qmp_call(stream, 'input-send-event', {'events': [
                            {'type': 'btn', 'data': {'down': True, 'button': 'left'}},
                            {'type': 'btn', 'data': {'down': False, 'button': 'left'}},
                            {'type': 'key', 'data': {'down': True, 'key': {'type': 'qcode', 'data': 'a'}}},
                            {'type': 'key', 'data': {'down': False, 'key': {'type': 'qcode', 'data': 'a'}}},
                        ]})
                        # La salida puede tardar unos cuadros en tener scanout; un fallo
                        # de captura se refleja en window_pixels_visible sin abortar la prueba.
                        for _ in range(20):
                            try:
                                qmp_call(stream, 'screendump', {'filename': str(WORK / 'screen.ppm'), 'device': 'video0', 'head': 0})
                                break
                            except RuntimeError as error:
                                screendump_error = str(error)
                                time.sleep(.25)
                        qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': key} for key in ('ctrl', 'alt', 'f2')], 'hold-time': 100})
                        time.sleep(1)
                        qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': key} for key in ('ctrl', 'alt', 'f1')], 'hold-time': 100})
                injected = True
        if boot.poll() is None:
            errors.append('timeout')
    except Exception as error:
        errors.append(str(error))
    finally:
        selector.close()
        if boot.poll() is None:
            boot.terminate()
        try:
            boot.wait(timeout=5)
        except subprocess.TimeoutExpired:
            boot.kill(); boot.wait()
        data.extend(boot.stdout.read())
    transcript = data.decode(errors='replace')
    # La contraseña es efímera y nunca forma parte del registro.
    transcript = transcript.replace(password, '[redacted]')
    (DOCS / f'drm-testbed-{mode}.log').write_text(transcript)
    records = []
    for line in transcript.splitlines():
        try:
            records.append(json.loads(line))
        except (ValueError, TypeError):
            pass
    screenshot = WORK / 'screen.ppm'
    blue_pixels = 0
    if screenshot.exists():
        magic, size, maximum, pixels = screenshot.read_bytes().split(b'\n', 3)
        width, height = map(int, size.split())
        if magic != b'P6' or maximum != b'255' or len(pixels) != width*height*3:
            raise RuntimeError('Captura PPM inválida')
        blue_pixels = sum(pixels[i:i+3] == bytes((66, 117, 245)) for i in range(0, len(pixels), 3))
        def chunk(kind, content):
            return struct.pack('>I', len(content)) + kind + content + struct.pack('>I', zlib.crc32(kind + content))
        rows = b''.join(b'\0' + pixels[y*width*3:(y+1)*width*3] for y in range(height))
        png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0))
        png += chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b'')
        if mode == 'scanout':
            (DOCS / 'drm-screen.png').write_bytes(png)
    checks = {
        'font_shaping': transcript.count('CAIRN_FONT_SHAPING_OK family=') == 2 and 'CAIRN_GRAPHICS_FONT_RC=0' in transcript,
        'compositor_exit_success': 'CAIRN_GRAPHICS_COMPOSITOR_RC=0' in transcript,
        'client_exit_success': 'CAIRN_GRAPHICS_CLIENT_RC=0' in transcript,
        'client_600_frames': any(r.get('event') == 'complete' and r.get('frames') == 600 for r in records),
        'drm_flip_metrics': any(r.get('backend') == 'drm-interval' and r.get('total_frames', 0) >= 600 for r in records),
        'keyboard': any(r.get('event') == 'key' and r.get('code') == 30 for r in records),
        'pointer': any(r.get('event') == 'button' for r in records),
        'session_paused': any(r.get('session') == 'paused' for r in records),
        'session_reactivated': any(r.get('session') == 'active' for r in records),
        'clean_shutdown': 'CAIRN_ROOT_READONLY' in transcript,
        'transcript_complete': 'CAIRN_GRAPHICS_DONE\r\n' in transcript,
    }
    renderer = next((r for r in records if 'renderer' in r), None)
    checks['renderer_identified'] = renderer is not None
    checks['window_pixels_visible'] = blue_pixels > 1000
    if mode == 'accelerated':
        checks.pop('window_pixels_visible')
        if platform.system() == 'Linux':
            checks['accelerated_renderer'] = renderer is not None and renderer['software'] is False
    else:
        checks = {name: checks[name] for name in PASS_CHECKS['scanout']}
    return {'passed': all(checks.values()) and not errors, 'checks': checks,
            'renderer': renderer, 'window_blue_pixels': blue_pixels,
            'screendump_error': screendump_error if blue_pixels == 0 else None, 'errors': errors,
            'command': args, 'returncode': boot.returncode, 'seconds': round(time.monotonic()-started, 2)}


def main():
    passes = {mode: boot_pass(mode) for mode in PASS_CHECKS}
    report = {'passed': all(p['passed'] for p in passes.values()), 'passes': passes,
              'scope': 'virtual-hardware-drm', 'unverified': ['physical-intel-drm', 'physical-amd-drm']}
    (DOCS / 'drm-testbed.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report, indent=2))
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
