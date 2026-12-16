#!/usr/bin/env python3
"""Sesión gráfica en la máquina de prueba, manejada como la usaría una persona.

`Session` arranca una copia de la imagen, entra por la consola serie, abre el
escritorio y ofrece órdenes, ratón, teclado y capturas. Con `--portals` prueba
los portales: abrir, guardar, enlaces, avisos y ajustes."""
import argparse
import json
import os
from pathlib import Path
import re
import secrets
import selectors
import socket
import subprocess
import time

from accounts import hash_password, prepare
from platform_tools import run_linux
from root_image import install_shadow
from testbed_base import command
from testbed_graphics import OUTPUT, qmp_call, read_ppm, to_png

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/graphics/testbed'
IMAGE = ROOT / 'images/cairn-graphics.ext4'
TARGET_BIN = ROOT / 'build/cargo/x86_64-unknown-linux-gnu/release'
KEYS = {' ': 'spc', '.': 'dot', '-': 'slash', '\n': 'ret'}


class Session:
    """Una VM con el escritorio abierto. `files`: {ruta en el sistema: archivo local} ejecutables."""

    def __init__(self, name, files=None, extra_args=(), ram=None, cpus=None):
        if not IMAGE.exists():
            raise RuntimeError('Construye primero graphics-system')
        WORK.mkdir(parents=True, exist_ok=True)
        prepare()
        self.image = WORK / f'{name}.ext4'
        self.image.unlink(missing_ok=True)
        run_linux(['cp', '--reflink=auto', '--sparse=always', str(IMAGE), str(self.image)], check=True)
        self.image.chmod(0o600)
        self.password = secrets.token_urlsafe(24)
        install_shadow(self.image, hash_password(self.password))
        lines = ['mkdir /usr/libexec/cairn-tests']
        for target, local in (files or {}).items():
            lines += [f'write {local} {target}', f'set_inode_field {target} uid 0',
                      f'set_inode_field {target} gid 0', f'set_inode_field {target} mode 0100755']
        commands = WORK / f'{name}.debugfs'
        commands.write_text('\n'.join(lines) + '\n')
        run_linux(['debugfs', '-w', '-f', str(commands), str(self.image)], check=True,
                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        args = command(self.image)
        args[args.index('-display') + 1] = 'none'
        if ram:
            args[args.index('-m') + 1] = ram
        if cpus:
            args[args.index('-smp') + 1] = cpus
        self.qmp_path = WORK / f'{name}.qmp'
        self.qmp_path.unlink(missing_ok=True)
        # Salida 2D: QEMU solo captura la pantalla sin aceleración.
        args += ['-vga', 'none', '-device', 'virtio-vga,id=video0', '-device', 'virtio-keyboard-pci',
                 '-device', 'virtio-tablet-pci', '-qmp', f'unix:{self.qmp_path},server=on,wait=off', *extra_args]
        self.process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.selector = selectors.DefaultSelector()
        self.selector.register(self.process.stdout, selectors.EVENT_READ)
        self.data = bytearray()
        self.pos = 0
        self.count = 0
        self.expect(r'login:', 120)
        self.send('cairn')
        self.expect(r'Password:')
        self.send(self.password)
        self.expect(r'cairn\$ ')
        self.connection = socket.socket(socket.AF_UNIX)
        self.connection.settimeout(60)
        self.connection.connect(str(self.qmp_path))
        self.stream = self.connection.makefile('rwb')
        json.loads(self.stream.readline())
        qmp_call(self.stream, 'qmp_capabilities')

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.process.kill()
        self.process.communicate()
        self.image.unlink(missing_ok=True)

    @property
    def transcript(self):
        return self.data.decode(errors='replace').replace(self.password, '[REDACTED]')

    def send(self, line):
        self.process.stdin.write(line.encode() + b'\n')
        self.process.stdin.flush()

    def expect(self, pattern, timeout=60):
        """Espera `pattern` en lo que aún no se ha leído y devuelve la coincidencia."""
        end = time.monotonic() + timeout
        while True:
            match = re.search(pattern.encode(), bytes(self.data[self.pos:]))
            if match:
                self.pos += match.end()
                return match
            if time.monotonic() > end or self.process.poll() is not None:
                raise RuntimeError(f'No llegó «{pattern}»:\n' + self.transcript[-3000:])
            for key, _ in self.selector.select(timeout=0.2):
                self.data.extend(os.read(key.fileobj.fileno(), 65536))

    def run(self, script, timeout=60):
        """Ejecuta una orden en la consola y devuelve (código, salida)."""
        self.count += 1
        tag = f'CAIRN_STEP_{self.count}'
        # Las comillas evitan que el eco de la orden cuente como resultado.
        self.send(f'echo {tag}_"IN"; {script}; echo {tag}_"OUT"=$?')
        self.expect(tag + '_IN\r?\n', timeout)
        start = self.pos
        match = self.expect(tag + r'_OUT=(\d+)', timeout)
        output = self.data[start:self.pos - len(match.group(0))].decode(errors='replace')
        return int(match.group(1)), output.replace('\r\n', '\n').replace(self.password, '[REDACTED]')

    def wait(self, test, timeout=30, what=None):
        """Repite una orden hasta que salga bien."""
        end = time.monotonic() + timeout
        while self.run(test)[0] != 0:
            if time.monotonic() > end:
                raise RuntimeError('No se cumplió: ' + (what or test))
            time.sleep(.5)

    def desktop(self):
        """Abre la sesión gráfica en segundo plano."""
        self.run('export XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=cairn-0 '
                 'DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus; setopt no_monitor 2>/dev/null; true')
        self.run('env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS cairn-session >/tmp/session.log 2>&1 &')
        self.wait('grep -q mapped ~/.local/state/cairn/shell.log', 60, 'escritorio visible')
        time.sleep(2)

    def move(self, x, y):
        qmp_call(self.stream, 'input-send-event', {'events': [
            {'type': 'abs', 'data': {'axis': 'x', 'value': round(x * 32767 / OUTPUT[0])}},
            {'type': 'abs', 'data': {'axis': 'y', 'value': round(y * 32767 / OUTPUT[1])}}]})
        time.sleep(.3)

    def click(self, x, y, times=1, pause=1.5):
        self.move(x, y)
        for _ in range(times):
            for down in (True, False):
                qmp_call(self.stream, 'input-send-event', {'events': [
                    {'type': 'btn', 'data': {'down': down, 'button': 'left'}}]})
                time.sleep(.05)
        time.sleep(pause)

    def key(self, *names, pause=.6):
        qmp_call(self.stream, 'send-key', {'keys': [{'type': 'qcode', 'data': n} for n in names], 'hold-time': 60})
        time.sleep(pause)

    def type(self, text):
        for c in text:
            self.key(KEYS.get(c, c), pause=.15)

    def shot(self, path):
        """Captura la pantalla en PNG."""
        raw = WORK / 'session-shot.ppm'
        qmp_call(self.stream, 'screendump', {'filename': str(raw), 'device': 'video0', 'head': 0})
        time.sleep(.3)
        Path(path).parent.mkdir(parents=True, exist_ok=True)
        Path(path).write_bytes(to_png(*read_ppm(raw)))


def portals(docs):
    """Cada petición la hace `cairn-portal-check` al portal real; las respuestas, el ratón y el teclado."""
    client = '/usr/libexec/cairn-tests/cairn-portal-check'
    checks = {}
    with Session('portals', {client: TARGET_BIN / 'cairn-portal-check'}) as s:
        def ask(arguments, act, log='/tmp/portal.out'):
            s.run(f'rm -f {log}; {client} {arguments} >{log} 2>&1 &')
            act()
            s.wait(f'grep -q PORTAL_ {log}', 20, 'respuesta del portal')
            time.sleep(.3)
            return s.run(f'cat {log}')[1]

        def dialog():
            s.wait('cat /proc/[0-9]*/comm | grep -qx cairn-dialog', 30, 'ventana del diálogo')
            time.sleep(4)

        try:
            s.desktop()
            s.run('cd ~/Imágenes && printf x > "foto 1.png" && printf x > nota.txt && cd')
            checks['settings'] = 'PORTAL_color-scheme=' in ask('settings', lambda: None)

            def pick():
                dialog()
                s.shot(docs / 'portal-abrir.png')
                # Todo por teclado: buscar la carpeta, entrar y elegir.
                s.type('im'); s.key('down'); s.key('ret', pause=2)
                s.key('down'); s.shot(docs / 'portal-elegido.png'); s.key('ret')
            out = ask('open', pick)
            checks['open'] = 'PORTAL_CODE=0' in out and 'foto%201.png' in out
            checks['filter'] = 'nota.txt' not in out

            def cancel():
                dialog(); s.key('esc')
            checks['cancel'] = 'PORTAL_CODE=1' in ask('open', cancel)

            def save():
                dialog(); s.shot(docs / 'portal-guardar.png'); s.key('ret')
            out = ask('save informe.pdf', save)
            checks['save'] = 'PORTAL_CODE=0' in out and '/Descargas/informe.pdf' in out

            checks['notify'] = 'PORTAL_CODE=0' in ask('notify', lambda: None)
            time.sleep(2)
            s.shot(docs / 'portal-aviso.png')
            checks['documents'] = s.run('mountpoint -q /run/user/1000/doc || test -d /run/user/1000/doc/by-app')[0] == 0
            checks['dock'] = s.run('grep -q org.cairnos.Dialog ~/.local/state/cairn/shell.log')[0] != 0
        finally:
            log = s.run('cat /tmp/session.log ~/.local/state/cairn/*.log | tail -60')[1] if s.process.poll() is None else ''
            docs.mkdir(parents=True, exist_ok=True)
            (docs / 'portals.log').write_text(s.transcript)
    expected = ('settings', 'open', 'filter', 'cancel', 'save', 'notify', 'documents', 'dock')
    passed = all(checks.get(name) for name in expected)
    (docs / 'portals.json').write_text(json.dumps({'passed': passed, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise RuntimeError('Falló la prueba de portales:\n' + log)
    print('Portales: abrir, guardar, avisos y ajustes: correcto.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--portals', action='store_true')
    args = parser.parse_args()
    try:
        if args.portals:
            portals(ROOT / 'docs/desktop/portals')
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
