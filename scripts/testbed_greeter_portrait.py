#!/usr/bin/env python3
"""Comprueba en pantalla la miniatura privada de la cuenta de prueba."""
import json
import subprocess
import time
from pathlib import Path

from platform_tools import run_linux
from testbed_graphics import qmp_call, read_ppm, to_png
from testbed_session import Session, WORK

ROOT = Path(__file__).resolve().parent.parent
COLOR = bytes((250, 90, 18))


def add_portrait(image):
    source = WORK / 'portrait.png'
    source.write_bytes(to_png(256, 256, COLOR * (256 * 256)))
    target = '/home/cairn/.config/cairn/avatar.png'
    commands = WORK / 'portrait.debugfs'
    lines = ['mkdir /home/cairn/.config', 'mkdir /home/cairn/.config/cairn',
             f'rm {target}', f'write {source} {target}', f'set_inode_field {target} uid 1000',
             f'set_inode_field {target} gid 1000', f'set_inode_field {target} mode 0100600']
    commands.write_text('\n'.join(lines) + '\n')
    run_linux(['debugfs', '-w', '-f', str(commands), str(image)], check=True,
              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def main():
    WORK.mkdir(parents=True, exist_ok=True)
    marker = WORK / 'portrait-installed'
    marker.write_text('')
    files = {f'/usr/bin/{name}': ROOT / 'sysroot/usr/bin' / name
             for name in ('cairn-login', 'cairn-greeter')}
    files['/usr/bin/cairn-session'] = ROOT / 'sysroot/usr/lib/cairn/cairn-session'
    files['/etc/cairn/installed'] = marker
    with Session('greeter-portrait', files, screen_console=True, prepare_image=add_portrait) as session:
        end = time.monotonic() + 20
        while 'CAIRN_GREETER_READY' not in session.transcript:
            if time.monotonic() > end:
                raise RuntimeError(session.transcript[-1200:])
            session.run('sleep 1')
        time.sleep(4)
        raw = WORK / 'portrait.ppm'
        qmp_call(session.stream, 'screendump', {'filename': str(raw), 'device': 'video0', 'head': 0})
        w, h, pixels = read_ppm(raw)
        offset = (int(h * .56) * w + w // 2) * 3
        center = pixels[offset:offset + 3]
        passed = all(abs(a - b) <= 2 for a, b in zip(center, COLOR))
        print(json.dumps({'expected': list(COLOR), 'center': list(center), 'passed': passed}))
        return passed


if __name__ == '__main__':
    raise SystemExit(0 if main() else 1)
