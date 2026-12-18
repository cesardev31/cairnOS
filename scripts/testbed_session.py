#!/usr/bin/env python3
"""Sesión gráfica en la máquina de prueba, manejada como la usaría una persona.

`Session` arranca una copia de la imagen, entra por la consola serie, abre el
escritorio y ofrece órdenes, ratón, teclado y capturas. Con `--portals` prueba
los portales: abrir, guardar, enlaces, avisos y ajustes. Con `--media` prueba el
sonido y compartir la pantalla o una ventana, y con `--browser` lo mismo desde
el navegador real. `--fluidity` mide la CPU de la isla y los escritorios y prueba
la transparencia de la terminal."""
import argparse
import array
import atexit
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
# Selector de escritorios, en la isla izquierda.
SPACES_BUTTON = (75, 24)
KEYS = {' ': 'spc', '.': 'dot', '-': 'slash', '\n': 'ret'}


class Session:
    """Una VM con el escritorio abierto. `files`: {ruta en el sistema: archivo local} ejecutables."""

    def __init__(self, name, files=None, extra_args=(), ram=None, cpus=None, file_modes=None, forward_port=None, file_gids=None,
                 screen_console=False, display=True, kernel=None, append='', prepare_image=None, accelerated=False, outputs=1):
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
            lines += [f'rm {target}', f'write {local} {target}', f'set_inode_field {target} uid 0',
                      f'set_inode_field {target} gid {(file_gids or {}).get(target, 0)}', f'set_inode_field {target} mode 0{oct((file_modes or {}).get(target, 0o100755))[2:]}']
        commands = WORK / f'{name}.debugfs'
        commands.write_text('\n'.join(lines) + '\n')
        run_linux(['debugfs', '-w', '-f', str(commands), str(self.image)], check=True,
                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if prepare_image is not None:
            prepare_image(self.image)
        args = command(self.image)
        # `accelerated`: GPU virtual con virgl y sin ventana, como en un equipo con
        # aceleración (dmabuf con dispositivo); QEMU no captura su pantalla.
        args[args.index('-display') + 1] = 'egl-headless' if accelerated else 'none'
        if ram:
            args[args.index('-m') + 1] = ram
        if cpus:
            args[args.index('-smp') + 1] = cpus
        if kernel:
            # Kernel alternativo del banco de pruebas (por ejemplo, con radios simuladas).
            args[args.index('-kernel') + 1] = str(kernel)
        if append:
            args[args.index('-append') + 1] += ' ' + append
        if screen_console:
            # También hay sesión en la pantalla, como en un equipo instalado.
            at = args.index('-append') + 1
            args[at] = 'console=tty0 ' + args[at]
        self.qmp_path = WORK / f'{name}.qmp'
        self.qmp_path.unlink(missing_ok=True)
        # Salida 2D: QEMU solo captura la pantalla sin aceleración.
        gpu = 'virtio-vga-gl' if accelerated else 'virtio-vga'
        self.bus = None
        self.desktop_rect = (0, 0, *OUTPUT)
        if outputs > 1:
            # Varias pantallas en la misma GPU, como un portátil con un monitor externo.
            # QEMU solo conecta las salidas que su interfaz pide; la interfaz D-Bus,
            # en un bus privado, lo hace sin abrir ventanas (ver `plug`).
            gpu += f',max_outputs={outputs}'
            socket_path = WORK / f'{name}.bus'
            socket_path.unlink(missing_ok=True)
            self.bus = subprocess.Popen(['dbus-daemon', '--session', '--nofork', '--nopidfile', f'--address=unix:path={socket_path}',
                                         '--print-address'], stdout=subprocess.PIPE, text=True)
            self.bus.stdout.readline()
            atexit.register(self.bus.kill)
            # Sin `guid`: QEMU separa sus opciones por comas.
            self.bus_address = f'unix:path={socket_path}'
            args[args.index('-display') + 1] = f'dbus,addr={self.bus_address}'
        args += ['-vga', *(['none', '-device', f'{gpu},id=video0'] if display else ['std']), '-device', 'virtio-keyboard-pci',
                 '-device', 'virtio-tablet-pci', '-qmp', f'unix:{self.qmp_path},server=on,wait=off', *extra_args]
        if forward_port:
            net = args.index('-netdev') + 1
            args[net] += f',hostfwd=tcp:127.0.0.1:{forward_port}-:7823'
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
        if self.bus:
            self.bus.kill()
            self.bus.communicate()
        self.image.unlink(missing_ok=True)

    def plug(self, head, size, millimetres=(600, 340)):
        """Conecta la salida `head` con el tamaño dado, como si se enchufara un monitor;
        `size` (0, 0) la desconecta."""
        result = subprocess.run(['gdbus', 'call', '--address', self.bus_address, '--dest', 'org.qemu',
                                 '--object-path', f'/org/qemu/Display1/Console_{head}',
                                 '--method', 'org.qemu.Display1.Console.SetUIInfo',
                                 str(millimetres[0]), str(millimetres[1]), '0', '0', str(size[0]), str(size[1])],
                                capture_output=True, text=True, timeout=20)
        if result.returncode != 0:
            raise RuntimeError(f'No se pudo conectar la pantalla {head}: {result.stderr.strip()}')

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
        self.run('export XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=cairn-0 XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=Cairn '
                 'DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus; setopt no_monitor 2>/dev/null; true')
        self.run('env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS cairn-session >/tmp/session.log 2>&1 &')
        self.wait('grep -q mapped ~/.local/state/cairn/shell.log', 60, 'escritorio visible')
        time.sleep(2)

    def fetch(self, remote, local):
        """Trae un archivo del disco de la VM. La primera vez la apaga."""
        if self.process.poll() is None:
            self.run('sync')
            self.process.kill()
            self.process.wait()
            run_linux(['e2fsck', '-fy', str(self.image)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        Path(local).unlink(missing_ok=True)
        run_linux(['debugfs', '-R', f'dump {remote} {local}', str(self.image)],
                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return Path(local).exists() and Path(local).stat().st_size > 0

    def move(self, x, y):
        # La tableta recorre todo el escritorio: con varias pantallas, `desktop`
        # es su rectángulo (x, y, ancho, alto) en coordenadas del escritorio.
        left, top, width, height = self.desktop_rect
        qmp_call(self.stream, 'input-send-event', {'events': [
            {'type': 'abs', 'data': {'axis': 'x', 'value': round((x - left) * 32767 / width)}},
            {'type': 'abs', 'data': {'axis': 'y', 'value': round((y - top) * 32767 / height)}}]})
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

    def shot(self, path, head=0):
        """Captura la pantalla `head` en PNG."""
        raw = self.qmp_path.with_suffix('.ppm')
        qmp_call(self.stream, 'screendump', {'filename': str(raw), 'device': 'video0', 'head': head})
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
                # Con ratón: sin GPU cada cuadro tarda y el teclado repetiría teclas.
                s.click(278, 287, pause=3); s.click(468, 215, pause=3)
                s.shot(docs / 'portal-elegido.png'); s.click(1028, 653)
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

            def allow():
                dialog(); s.shot(docs / 'portal-captura.png'); s.click(740, 463)
            out = ask('screenshot', allow)
            checks['screenshot'] = ('PORTAL_CODE=0' in out and 'Captura.png' in out
                                    and s.run('test -s ~/Imágenes/Captura.png')[0] == 0)

            checks['notify'] = 'PORTAL_CODE=0' in ask('notify', lambda: None)
            time.sleep(2)
            s.shot(docs / 'portal-aviso.png')
            checks['documents'] = s.run('mountpoint -q /run/user/1000/doc || test -d /run/user/1000/doc/by-app')[0] == 0
            checks['dock'] = s.run('grep -q org.cairnos.Dialog ~/.local/state/cairn/shell.log')[0] != 0
        finally:
            log = s.run('cat /tmp/session.log ~/.local/state/cairn/*.log | tail -60')[1] if s.process.poll() is None else ''
            docs.mkdir(parents=True, exist_ok=True)
            (docs / 'portals.log').write_text(s.transcript)
    expected = ('settings', 'open', 'filter', 'cancel', 'save', 'screenshot', 'notify', 'documents', 'dock')
    passed = all(checks.get(name) for name in expected)
    (docs / 'portals.json').write_text(json.dumps({'passed': passed, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise RuntimeError('Falló la prueba de portales:\n' + log)
    print('Portales: abrir, guardar, avisos y ajustes: correcto.')


def tone_level(path):
    """Duración con sonido (s) y frecuencia dominante de un WAV de 16 bits estéreo."""
    # QEMU no cierra la cabecera si se le corta: se leen los datos a mano.
    raw = Path(path).read_bytes()
    rate = int.from_bytes(raw[24:28], 'little')
    samples = array.array('h', raw[44:44 + (len(raw) - 44) // 4 * 4])[::2]
    loud = [i for i, v in enumerate(samples) if abs(v) > 500]
    if not loud:
        return 0, 0
    part = samples[loud[0]:loud[-1]]
    crossings = sum(1 for a, b in zip(part, part[1:]) if a < 0 <= b)
    return len(part) / rate, crossings * rate / max(len(part), 1)


def media(docs):
    """Sonido por la tarjeta virtual (grabado en un WAV) y pantalla compartida por el portal."""
    tests = '/usr/libexec/cairn-tests'
    client, receiver = f'{tests}/cairn-portal-check', f'{tests}/cairn-media-check'
    wav = WORK / 'media.wav'
    wav.unlink(missing_ok=True)
    checks, details = {}, {}
    docs.mkdir(parents=True, exist_ok=True)
    with Session('media', {client: TARGET_BIN / 'cairn-portal-check', receiver: TARGET_BIN / 'cairn-media-check'},
                 ['-audiodev', f'wav,id=sound,path={wav}', '-device', 'intel-hda',
                  '-device', 'hda-output,audiodev=sound']) as s:
        def dialog():
            s.wait('cat /proc/[0-9]*/comm | grep -qx cairn-dialog', 30, 'ventana del diálogo')
            time.sleep(3)

        def cast(name, select, kind=''):
            s.run(f'rm -f /tmp/cast.out; {client} cast {receiver} ~/{name}.ppm {kind} >/tmp/cast.out 2>&1 &')
            dialog()
            s.shot(docs / f'{name}-elegir.png')
            select()
            time.sleep(2)
            # Cambios en pantalla mientras se comparte.
            for x in range(200, 900, 100):
                s.move(x, 500)
            s.shot(docs / f'{name}-aviso.png')
            s.wait('grep -q "PORTAL_CODE\\|PORTAL_ERROR" /tmp/cast.out', 40, 'fin de la prueba')
            out = s.run('cat /tmp/cast.out')[1]
            details[name] = out
            checks[name] = 'PORTAL_RECEIVED=true' in out and 'PORTAL_CLOSED=true' in out
            time.sleep(1)
            checks[name + '_stopped'] = s.run('cat /proc/[0-9]*/comm | grep -qx cairn-screencas')[0] != 0

        try:
            s.desktop()
            s.wait('wpctl status | grep -q "\\[vol"', 20, 'salida de sonido')
            details['sound'] = s.run('wpctl status')[1]
            checks['services'] = all(s.run(f'cat /proc/[0-9]*/comm | grep -qx {n}')[0] == 0
                                     for n in ('pipewire', 'wireplumber', 'pipewire-pulse'))
            checks['card'] = 'Built-in' in details['sound'] or 'alsa' in details['sound'].lower()
            # Hilo de sonido con prioridad de tiempo real (política FIFO o RR).
            checks['realtime'] = s.run("cat /proc/$(grep -lx pipewire /proc/[0-9]*/comm | head -1 | cut -d/ -f3)"
                                       "/task/*/stat | cut -d' ' -f41 | grep -qx '[12]'")[0] == 0
            s.run('wpctl set-volume @DEFAULT_AUDIO_SINK@ 1.0')
            checks['played'] = s.run(f'{receiver} tone 3')[0] == 0
            time.sleep(1)
            cast('pantalla', lambda: (s.key('down'), s.key('ret')))
            s.run('cairn-settings >/dev/null 2>&1 &')
            time.sleep(4)
            cast('ventana', lambda: (s.key('down'), s.key('ret')), 'window')
        finally:
            log = ''
            if s.process.poll() is None:
                log = s.run('tail -n 30 /tmp/session.log ~/.local/state/cairn/{shell,dbus,pipewire,wireplumber,pipewire-pulse}.log')[1]
            (docs / 'media.log').write_text(s.transcript)
        for name in ('pantalla', 'ventana'):
            if s.fetch(f'/home/cairn/{name}.ppm', WORK / f'{name}.ppm'):
                (docs / f'{name}-recibido.png').write_bytes(to_png(*read_ppm(WORK / f'{name}.ppm')))
    duration, frequency = tone_level(wav)
    details['tone'] = {'seconds': round(duration, 2), 'hertz': round(frequency, 1)}
    checks['tone'] = duration > 2 and abs(frequency - 440) < 5
    wav.unlink()
    expected = ('services', 'card', 'realtime', 'played', 'tone', 'pantalla', 'pantalla_stopped', 'ventana', 'ventana_stopped')
    passed = all(checks.get(name) for name in expected)
    (docs / 'media.json').write_text(json.dumps({'passed': passed, 'checks': checks, 'details': details},
                                                indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise RuntimeError('Falló la prueba de sonido y pantalla compartida:\n' + log)
    print('Sonido y pantalla compartida: correcto.')


BROWSER_PAGE = """<!doctype html><meta charset=utf-8><title>Prueba</title>
<style>body{margin:0;font:28px sans-serif;background:#123}button,label{display:inline-block;width:32%;height:200px;font:inherit;
background:#cde;border:0;text-align:center;line-height:200px}input{display:none}video{height:340px;display:block;margin:10px auto}</style>
<button id=share>Compartir</button> <label>Archivo<input type=file id=file></label> <button id=tone>Sonido</button>
<video id=v autoplay muted></video><script>
const log = t => console.log('CHECK ' + t);
share.onclick = async () => {
  try {
    const stream = await navigator.mediaDevices.getDisplayMedia({video: true});
    stream.getVideoTracks()[0].onended = () => log('ended');
    v.srcObject = stream;
    let frames = 0;
    const count = (now, m) => { if (++frames == 3) log(`frames ${m.width}x${m.height}`); v.requestVideoFrameCallback(count); };
    v.requestVideoFrameCallback(count);
  } catch (e) { log('error ' + e); }
};
file.onchange = () => log('file ' + file.files[0].name + ' ' + file.files[0].size);
tone.onclick = () => { const a = new AudioContext(), o = a.createOscillator(); o.frequency.value = 440;
  o.connect(a.destination); o.start(); o.stop(3); o.onended = () => log('tone ' + a.state); };
</script>"""


def browser(docs):
    """Brave usa los portales y el sonido sin opciones especiales."""
    page = WORK / 'browser-page.html'
    page.write_text(BROWSER_PAGE)
    wav = WORK / 'browser.wav'
    wav.unlink(missing_ok=True)
    checks, log = {}, ''
    docs.mkdir(parents=True, exist_ok=True)
    with Session('browser', {'/usr/libexec/cairn-tests/page.html': page},
                 ['-audiodev', f'wav,id=sound,path={wav}', '-device', 'intel-hda',
                  '-device', 'hda-output,audiodev=sound'], ram='4G', cpus='4') as s:
        def logged(text, timeout=40):
            try:
                s.wait(f'grep -q "CHECK {text}" /tmp/brave.log', timeout)
                return True
            except RuntimeError:
                return False

        def dialog():
            s.wait('cat /proc/[0-9]*/comm | grep -qx cairn-dialog', 40, 'ventana del diálogo')
            time.sleep(3)

        try:
            s.desktop()
            s.run('printf hola > ~/Documentos/nota.txt')
            s.wait('wpctl status | grep -q "\\[vol"', 20, 'salida de sonido')
            s.run('wpctl set-volume @DEFAULT_AUDIO_SINK@ 1.0')
            s.run('LANG=es_CO.UTF-8 brave --no-first-run --no-default-browser-check --start-maximized --enable-logging=stderr '
                  'file:///usr/libexec/cairn-tests/page.html >/tmp/brave.log 2>&1 &')
            s.wait('grep -q brave-browser /tmp/session.log', 90, 'ventana del navegador')
            time.sleep(12)
            s.shot(docs / 'navegador.png')
            s.click(1080, 250, pause=6)
            checks['tone'] = logged('tone running')
            s.click(640, 250)
            dialog()
            s.shot(docs / 'navegador-archivo.png')
            # Con ratón: sin GPU cada cuadro tarda y el teclado repetiría teclas.
            s.click(278, 223, pause=3); s.click(468, 215, pause=3); s.click(1028, 653, pause=3)
            checks['file'] = logged('file nota.txt 4')
            s.click(200, 250)
            time.sleep(6)
            # Brave pregunta primero qué clase de fuente; «Pantalla completa» abre el portal.
            s.click(800, 207)
            dialog()
            s.shot(docs / 'navegador-compartir.png')
            s.click(640, 354, pause=3); s.click(750, 515, pause=4)
            s.shot(docs / 'navegador-aviso.png')
            s.click(857, 570, pause=4)
            checks['cast'] = logged('frames')
            s.shot(docs / 'navegador-compartido.png')
            # El aviso ya se recogió: se para desde la lista de la isla.
            checks['running'] = s.run('cat /proc/[0-9]*/comm | grep -qx cairn-screencas')[0] == 0
            checks['asked_once'] = s.run('cat /proc/[0-9]*/comm | grep -qx cairn-dialog')[0] != 0
            s.click(640, 24, pause=2); s.click(680, 31, pause=2)
            s.shot(docs / 'navegador-isla.png')
            s.click(560, 100)
            checks['stopped'] = logged('ended', 20)
        finally:
            if s.process.poll() is None:
                log = s.run('grep -v "^$" /tmp/brave.log | tail -n 40; tail -n 15 ~/.local/state/cairn/dbus.log')[1]
            (docs / 'browser.log').write_text(s.transcript)
    duration, frequency = tone_level(wav)
    checks['sound'] = duration > 2 and abs(frequency - 440) < 5
    wav.unlink()
    passed = all(checks.get(name) for name in ('tone', 'sound', 'file', 'cast', 'running', 'asked_once', 'stopped'))
    (docs / 'browser.json').write_text(json.dumps({'passed': passed, 'checks': checks, 'tone': [round(duration, 2), round(frequency, 1)]}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise RuntimeError('Falló la prueba del navegador:\n' + log)
    print('Navegador con sonido, archivos y pantalla compartida: correcto.')



def fluidity(docs):
    """CPU que gasta el escritorio con la isla izquierda y transparencia de la terminal."""
    docs.mkdir(parents=True, exist_ok=True)
    details = {}
    checks = {}
    with Session('fluidity') as s:
        # El registro del protocolo permite contar los cuadros.
        s.run('export WAYLAND_DEBUG=1')
        s.desktop()
        s.run('unset WAYLAND_DEBUG')
        pid = s.run("grep -lx cairn-shell /proc/[0-9]*/comm | head -1 | cut -d/ -f3")[1].strip()

        def measure(action):
            """Cuadros dibujados y milisegundos de CPU del escritorio durante `action`."""
            def sample():
                values = s.run(f"cut -d' ' -f14,15 /proc/{pid}/stat; "
                               "grep -c 'wl_surface.*commit' ~/.local/state/cairn/shell.log")[1].split()
                return int(values[-1]), (int(values[-3]) + int(values[-2])) * 10
            before = sample()
            start = time.monotonic()
            action()
            seconds = time.monotonic() - start
            frames, cpu = (b - a for a, b in zip(before, sample()))
            return {'frames': frames, 'cpu_ms': cpu, 'seconds': round(seconds, 1)}

        def wander():
            for step in range(240):
                qmp_call(s.stream, 'input-send-event', {'events': [
                    {'type': 'abs', 'data': {'axis': 'x', 'value': round((30 + step % 60) * 32767 / OUTPUT[0])}},
                    {'type': 'abs', 'data': {'axis': 'y', 'value': round((20 + step % 8) * 32767 / OUTPUT[1])}}]})
                time.sleep(1 / 60)

        def toggle():
            for _ in range(6):
                s.key('esc', pause=.1)
                s.click(*SPACES_BUTTON, pause=1)

        def shot(name):
            path = WORK / f'{name}.ppm'
            qmp_call(s.stream, 'screendump', {'filename': str(path), 'device': 'video0', 'head': 0})
            return read_ppm(path)

        details['idle'] = measure(lambda: time.sleep(4))
        s.move(400, 600)
        details['pointer_over_island'] = measure(wander)
        s.move(400, 600)
        details['spaces_panel'] = measure(toggle)
        picture = shot('fluidity-panel')
        (docs / 'escritorios.png').write_bytes(to_png(*picture))
        # Un clic fuera cierra el panel.
        s.click(700, 600)
        checks['panel_opened'] = s.run("grep -c 'spaces-panel.*true' ~/.local/state/cairn/shell.log")[1].strip() not in ('', '0')

        if s.run('command -v cairn-terminal')[0] == 0:
            def transparency(value):
                s.run(f'mkdir -p ~/.config/cairn; touch ~/.config/cairn/desktop.conf; '
                      f'(grep -v ^transparency= ~/.config/cairn/desktop.conf; echo transparency={value}) > /tmp/d; '
                      'cp /tmp/d ~/.config/cairn/desktop.conf')
                time.sleep(3)

            def level(name):
                """Brillo medio del centro de la pantalla, ocupado por la terminal."""
                w, h, pixels = shot(name)
                (docs / f'{name}.png').write_bytes(to_png(w, h, pixels))
                rows = range(h // 2, h // 2 + 80, 4)
                values = [pixels[(y * w + x) * 3 + c] for y in rows for x in range(w // 2, w // 2 + 160, 4) for c in range(3)]
                return round(sum(values) / len(values), 1)

            transparency(0)
            s.run('cairn-terminal >/tmp/terminal.log 2>&1 &')
            time.sleep(4)
            opaque = level('terminal-0')
            checks['starts_with_preference'] = s.run('grep -qx alpha=0.94 $XDG_RUNTIME_DIR/cairn-terminal.ini')[0] == 0
            transparency(100)
            clear = level('terminal-100')
            details['terminal_brightness'] = {'0': opaque, '100': clear}
            checks['open_terminal_follows'] = abs(clear - opaque) > 8
            # La ventana nueva que abre foot hereda la configuración.
            s.key('ctrl', 'shift', 'n', pause=5)
            commands = s.run("for p in $(grep -lx foot /proc/[0-9]*/comm | cut -d/ -f3); do tr '\\0' ' ' < /proc/$p/cmdline; echo; done; "
                             "cat $XDG_RUNTIME_DIR/cairn-terminal.ini")[1]
            details['terminals'] = commands.strip().split('\n')
            checks['new_window_follows'] = commands.count('--config /run/user/1000/cairn-terminal.ini') == 2 and 'alpha=0.50' in commands
            level('terminal-nueva')
        (docs / 'fluidity.log').write_text(s.transcript)
    expected = ('panel_opened', 'open_terminal_follows', 'starts_with_preference', 'new_window_follows')
    passed = all(checks.get(name) for name in expected)
    (docs / 'fluidity.json').write_text(json.dumps({'passed': passed, 'checks': checks, 'details': details},
                                                   indent=2, ensure_ascii=False) + '\n')
    print(json.dumps({'checks': checks, 'details': details}, indent=2))
    if not passed:
        raise RuntimeError('Falló la prueba de fluidez y transparencia')
    print('Fluidez y transparencia: correcto.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--portals', action='store_true')
    parser.add_argument('--media', action='store_true')
    parser.add_argument('--browser', action='store_true')
    parser.add_argument('--fluidity', action='store_true')
    args = parser.parse_args()
    try:
        if args.portals:
            portals(ROOT / 'docs/desktop/portals')
        if args.media:
            media(ROOT / 'docs/desktop/media')
        if args.browser:
            browser(ROOT / 'docs/desktop/media')
        if args.fluidity:
            fluidity(ROOT / 'docs/desktop/fluidity')
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
