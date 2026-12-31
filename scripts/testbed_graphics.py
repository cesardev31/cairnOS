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
# Modo de la salida en ambas pasadas (virtio-vga por defecto).
OUTPUT = (1280, 800)
# Centros de los iconos del dock a 1280x800 (prueba `centros_a_1280x800` del
# shell): las seis apps instaladas (Archivos, Navegador, Tienda, Terminal, Monitor y Ajustes),
# separador y el botón Aplicaciones. Las del sistema sin entrada instalada no se fijan.
# Una app abierta sin fijar (la ventana de prueba, si sigue abierta) desplaza
# 32,5 px las fijadas a la izquierda y el botón a la derecha: se pulsa 16 px
# hacia ese lado para acertar el mismo icono en ambos casos.
DOCK = {'archivos': 468 - 16, 'navegador': 524 - 16, 'tienda': 580 - 16, 'terminal': 636 - 16, 'monitor': 692 - 16,
        'ajustes': 748 - 16, 'lanzador': 813 + 16}
DOCK_Y = OUTPUT[1] - 44

PASS_CHECKS = {
    'accelerated': None,  # todas salvo window_pixels_visible
    'scanout': ('font_shaping', 'renderer_identified', 'window_pixels_visible', 'clean_shutdown',
                'transcript_complete', 'shell_menu_pixels_visible'),
}


def read_ppm(path):
    magic, size, maximum, pixels = path.read_bytes().split(b'\n', 3)
    width, height = map(int, size.split())
    if magic != b'P6' or maximum != b'255' or len(pixels) != width * height * 3:
        raise RuntimeError(f'Captura PPM inválida: {path}')
    return width, height, pixels


def count_color(pixels, rgb):
    target = bytes(rgb)
    return sum(pixels[i:i + 3] == target for i in range(0, len(pixels), 3))


def to_png(width, height, pixels):
    def chunk(kind, content):
        return struct.pack('>I', len(content)) + kind + content + struct.pack('>I', zlib.crc32(kind + content))
    rows = b''.join(b'\0' + pixels[y * width * 3:(y + 1) * width * 3] for y in range(height))
    png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0))
    return png + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b'')


def crop_ppm(width, height, pixels, box):
    x, y, w, h = box
    rows = [pixels[((y + row) * width + x) * 3:((y + row) * width + x + w) * 3]
            for row in range(h)]
    return w, h, b''.join(rows)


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
                # Scanout solo valida píxeles con softpipe; la pasada acelerada
                # conserva 600 callbacks y las capturas completas del escritorio.
                client_frames = 600 if mode == 'accelerated' else 300
                compositor_frames = 5200 if mode == 'accelerated' else 900
                outgoing = ("export XDG_RUNTIME_DIR=/run/user/1000; cairn-wayland-check --fonts; font_rc=$?; "
                            f"cairn-session --socket cairn-check --frames {compositor_frames} "
                            "--screenshot $HOME/.local/state/cairn/desktop.ppm@250 "
                            "--screenshot $HOME/.local/state/cairn/spaces.ppm@4900 "
                            "--screenshot $HOME/.local/state/cairn/apps.ppm@2200 >/tmp/drm.log 2>&1 & compositor=$!; "
                            # El escritorio se mapea antes que la ventana, como en una sesión real.
                            "n=0; while ! grep -q mapped $HOME/.local/state/cairn/shell.log 2>/dev/null; do "
                            "sleep 0.1; n=$((n+1)); test $n -lt 150 || break; done; "
                            f"WAYLAND_DISPLAY=cairn-check cairn-wayland-check {client_frames} >/tmp/client.log 2>&1 & checker=$!; "
                            "sleep 2; echo CAIRN_GRAPHICS_INPUT_READY; wait $checker; client_rc=$?; "
                            "wait $compositor; compositor_rc=$?; "
                            "cat /tmp/drm.log /tmp/client.log $HOME/.local/state/cairn/shell.log; "
                            "echo CAIRN_GRAPHICS_CLIENT_RC=$client_rc; echo CAIRN_GRAPHICS_COMPOSITOR_RC=$compositor_rc; "
                            "echo CAIRN_GRAPHICS_FONT_RC=$font_rc; "
                            "cat $HOME/.local/state/cairn/frames.jsonl; "
                            # El orden del dock persiste; se borra para que la otra
                            # pasada (misma imagen) empiece con el dock por defecto.
                            "echo CAIRN_DOCK_CONF; cat $HOME/.config/cairn/dock.conf 2>/dev/null; "
                            "rm -f $HOME/.config/cairn/dock.conf; echo CAIRN_GRAPHICS_DONE; "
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
                        # Marco de ventana: arrastrar la cabecera 100 px en cada eje y
                        # pulsar el botón verde. La ventana (contenido en 72,146 con
                        # la cabecera de 34 px encima) se mueve a 172,246 y se maximiza.
                        def pointer(x, y):
                            qmp_call(stream, 'input-send-event', {'events': [
                                {'type': 'abs', 'data': {'axis': 'x', 'value': round(x * 32767 / OUTPUT[0])}},
                                {'type': 'abs', 'data': {'axis': 'y', 'value': round(y * 32767 / OUTPUT[1])}},
                            ]})
                            time.sleep(.05)

                        def button(down, which='left'):
                            qmp_call(stream, 'input-send-event', {'events': [
                                {'type': 'btn', 'data': {'down': down, 'button': which}}]})
                            time.sleep(.05)

                        time.sleep(.5)
                        # Redimensionar desde el borde derecho (contenido 72..712):
                        # +60 px y vuelta al ancho original.
                        for start, end in ((716, 776), (776, 716)):
                            pointer(start, 356)
                            button(True)
                            for step in range(1, 7):
                                pointer(start + (end - start) * step // 6, 356)
                            button(False)
                            time.sleep(.3)
                        pointer(400, 134)
                        button(True)
                        for step in range(1, 11):
                            pointer(400 + 10 * step, 134 + 10 * step)
                        button(False)
                        time.sleep(.6)  # evita que el siguiente clic cuente como doble
                        pointer(230, 229)  # botón verde: 12 + 2×20 + 6 px, mitad de la cabecera (246 - 17)
                        button(True)
                        button(False)
                        # Maximizada ocupa toda la salida y oculta dock e islas: el
                        # verde (ahora en 58,17) la restaura para seguir con el escritorio.
                        # Con renderizado por software cada cuadro tarda ~0,5 s.
                        time.sleep(.6 if mode == 'accelerated' else 3)
                        pointer(58, 17)
                        button(True)
                        button(False)
                        time.sleep(.4)
                        # Captura con la ventana de prueba restaurada y aún encima: al
                        # final queda tapada por las apps que se abren después.
                        if mode == 'scanout':
                            time.sleep(3)
                            try:
                                qmp_call(stream, 'screendump', {'filename': str(WORK / 'window.ppm'),
                                                              'device': 'video0', 'head': 0})
                            except RuntimeError as error:
                                screendump_error = str(error)
                        # Menú del escritorio: abre en el fondo y descarta con clic fuera.
                        pointer(20, OUTPUT[1] - 20)
                        button(True, 'right')
                        button(False, 'right')
                        time.sleep(.4)
                        if mode == 'scanout':
                            # El renderer por software puede ir detrás de los eventos
                            # QMP. Esperar píxeles del menú, no solo la entrega del clic.
                            for _ in range(20):
                                capture = WORK / 'context-menu.ppm'
                                qmp_call(stream, 'screendump', {'filename': str(capture),
                                                              'device': 'video0', 'head': 0})
                                width, height, pixels = read_ppm(capture)
                                at = lambda x, y: pixels[(y * width + x) * 3:(y * width + x) * 3 + 3]
                                if abs(sum(at(10, height - 100)) - sum(at(30, height - 100))) > 20:
                                    break
                                time.sleep(.5)
                        pointer(OUTPUT[0] - 20, OUTPUT[1] - 20)
                        button(True)
                        button(False)
                        # Escape descarta otro menú y devuelve el teclado a la ventana.
                        pointer(20, OUTPUT[1] - 20)
                        button(True, 'right')
                        button(False, 'right')
                        time.sleep(.3)
                        qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': 'esc'}], 'hold-time': 100})
                        time.sleep(.3)
                        if mode == 'accelerated':
                            # Isla dinámica: se abre con el puntero encima (120 ms), se
                            # elige la pestaña Temporizador, se inicia «1 min» y al
                            # salir se cierra (240 ms) dejando la cuenta atrás compacta.
                            pointer(OUTPUT[0] // 2, 24)
                            time.sleep(.8)
                            pointer(OUTPUT[0] // 2, 31)
                            button(True)
                            button(False)
                            time.sleep(.4)
                            pointer(OUTPUT[0] // 2 - 51, 113)
                            button(True)
                            button(False)
                            time.sleep(.3)
                            pointer(OUTPUT[0] // 2, OUTPUT[1] // 2)
                            time.sleep(.6)
                        # Terminal desde el menú contextual de su icono en el dock.
                        time.sleep(.3)
                        pointer(DOCK['terminal'], DOCK_Y)
                        button(True, 'right')
                        button(False, 'right')
                        # Con renderizado por software el menú tarda en tener su
                        # región de entrada: antes, el clic caería en el dock.
                        time.sleep(.4 if mode == 'accelerated' else 1.5)
                        # Menú de tres entradas pegado al borde inferior: la primera
                        # («Abrir aplicación») ocupa y = H-108..H-74.
                        pointer(DOCK['terminal'] + 30, OUTPUT[1] - 91)
                        button(True)
                        button(False)
                        if mode == 'accelerated':
                            # Terminal en el segundo lugar de la cascada: botón amarillo.
                            time.sleep(.8)
                            pointer(149, 166)
                            button(True)
                            button(False)
                            time.sleep(.4)
                            # Restaurar desde el dock y volver a pulsar: no crea otra instancia.
                            pointer(DOCK['terminal'], DOCK_Y)
                            button(True)
                            button(False)
                            time.sleep(.4)
                            button(True)
                            button(False)
                            time.sleep(.3)
                            # Cerrar con el semáforo; el indicador debe apagarse.
                            pointer(128, 166)
                            button(True)
                            button(False)
                            time.sleep(.4)
                            pointer(DOCK['terminal'], DOCK_Y)
                            button(True)
                            button(False)
                            time.sleep(.5)
                        # Archivos: primer icono.
                        time.sleep(.3)
                        pointer(DOCK['archivos'], DOCK_Y)
                        time.sleep(.6)  # la magnificación del dock se asienta bajo el puntero
                        button(True)
                        button(False)
                        # Clic derecho en Archivos: menú contextual GTK (xdg_popup con
                        # grab); un clic fuera lo cierra sin llegar a otra app.
                        time.sleep(2.5)
                        pointer(OUTPUT[0] // 2, OUTPUT[1] // 2 + 60)
                        button(True, 'right')
                        button(False, 'right')
                        time.sleep(1)
                        pointer(OUTPUT[0] - 60, 120)
                        button(True)
                        button(False)
                        # Navegador: segundo icono.
                        time.sleep(.3)
                        pointer(DOCK['navegador'], DOCK_Y)
                        time.sleep(.6)  # la magnificación del dock se asienta bajo el puntero
                        button(True)
                        button(False)
                        pointer(OUTPUT[0] // 2, OUTPUT[1] // 2)
                        # Cursor de mano del tema Cairn sobre un icono del dock (Ajustes),
                        # visible en la captura de la salida.
                        time.sleep(.3)
                        pointer(DOCK['ajustes'], DOCK_Y)
                        time.sleep(1)
                        if mode == 'accelerated':
                            # Lanzador: se abre desde su botón, la búsqueda filtra al
                            # escribir, Escape borra la búsqueda y un segundo Escape
                            # lo cierra.
                            pointer(DOCK['lanzador'], DOCK_Y)
                            time.sleep(.4)
                            button(True)
                            button(False)
                            time.sleep(.6)
                            for key in ('a', 'r'):
                                qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': key}], 'hold-time': 50})
                                time.sleep(.15)
                            time.sleep(.3)
                            for _ in range(2):
                                qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': 'esc'}], 'hold-time': 50})
                                time.sleep(.3)
                            # Vistas previas: el puntero sobre el icono de la Terminal
                            # (abierta) muestra su ventana capturada; pulsar la miniatura
                            # (en 592,546 según la prueba del shell) la activa.
                            pointer(DOCK['terminal'], DOCK_Y)
                            time.sleep(1.5)
                            pointer(DOCK['terminal'], 546)
                            time.sleep(.4)
                            button(True)
                            button(False)
                            time.sleep(.5)
                            # Arrastrar Navegador sobre Archivos lo pone primero; arrastrar
                            # Ajustes hacia arriba, fuera del dock, lo quita.
                            for start, end in (((DOCK['navegador'], DOCK_Y), (DOCK['archivos'] - 20, DOCK_Y)),
                                               ((DOCK['ajustes'], DOCK_Y), (DOCK['ajustes'], DOCK_Y - 110))):
                                pointer(*start)
                                time.sleep(.4)
                                button(True)
                                for step in range(1, 9):
                                    pointer(start[0] + (end[0] - start[0]) * step // 8,
                                            start[1] + (end[1] - start[1]) * step // 8)
                                time.sleep(.2)
                                button(False)
                                time.sleep(.5)
                            # Escritorios: el selector va fijo tras la marca de la isla
                            # izquierda (x=48..118); el panel nace debajo y su botón
                            # «Nuevo» queda en x=362..454, y=71..101 a 1280x800.
                            pointer(70, 24)
                            button(True); button(False)
                            time.sleep(.6)
                            pointer(408, 86)
                            button(True); button(False)
                            time.sleep(.5)
                            qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': 'esc'}], 'hold-time': 80})
                            time.sleep(.3)
                            # La capa del panel recibe teclado mientras está abierta;
                            # activar Terminal explícitamente devuelve el foco al toplevel.
                            # Sin Ajustes el dock se recentra: los iconos se mueven 28 px.
                            pointer(DOCK['terminal'] + 28, DOCK_Y)
                            button(True); button(False)
                            time.sleep(.4)
                            qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': key} for key in ('ctrl', 'alt', 'shift', 'right')], 'hold-time': 100})
                            time.sleep(.5)
                            qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': key} for key in ('ctrl', 'alt', 'right')], 'hold-time': 100})
                            time.sleep(.5)
                            qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': key} for key in ('ctrl', 'alt', 'left')], 'hold-time': 100})
                            time.sleep(.4)
                            qmp_call(stream, 'send-key', {'keys': [{'type': 'qcode', 'data': key} for key in ('ctrl', 'alt', 'right')], 'hold-time': 100})
                            time.sleep(.7)
                            # Dejar el panel abierto para la captura real spaces.ppm@4900.
                            pointer(70, 24); button(True); button(False)
                            time.sleep(.5)
                            pointer(OUTPUT[0] // 2, OUTPUT[1] // 2)
                        # Clic derecho dentro del Navegador: su menú contextual es un
                        # xdg_popup con grab y sale en la captura de la salida.
                        time.sleep(2)
                        pointer(OUTPUT[0] // 2 + 60, OUTPUT[1] // 2 + 40)
                        button(True, 'right')
                        button(False, 'right')
                        time.sleep(1.5 if mode == 'accelerated' else 4)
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
        width, height, pixels = read_ppm(screenshot)
        blue_pixels = count_color(pixels, (66, 117, 245))
        if mode == 'scanout':
            (DOCS / 'drm-screen.png').write_bytes(to_png(width, height, pixels))
    window_shot = WORK / 'window.ppm'
    if window_shot.exists():
        blue_pixels = max(blue_pixels, count_color(read_ppm(window_shot)[2], (66, 117, 245)))
        window_shot.unlink()
    # Captura del propio compositor (GPU), guardada en el disco del invitado.
    desktop = WORK / 'desktop.ppm'
    desktop.unlink(missing_ok=True)
    run_linux(['debugfs', '-R', f'dump /home/cairn/.local/state/cairn/desktop.ppm {desktop}', image],
              capture_output=True)
    desktop_checks = {}
    if mode == 'accelerated':
        desktop_checks = {'desktop_capture': False, 'desktop_window_visible': False,
                          'desktop_island_visible': False, 'desktop_wallpaper_visible': False,
                          'topbar_capture': False, 'topbar_three_islands': False}
        if desktop.exists() and desktop.stat().st_size > 0:
            width, height, pixels = read_ppm(desktop)
            at = lambda x, y: pixels[(y * width + x) * 3:(y * width + x) * 3 + 3]
            # Borde interior izquierdo de la isla cerrada (190 px): fuera del texto del reloj.
            island, sky = at((width - 190) // 2 + 8, 24), at(width - 5, 24)
            desktop_checks = {
                'desktop_capture': True,
                'desktop_window_visible': count_color(pixels, (66, 117, 245)) > 1000,
                # Píldora oscura de la isla centrada arriba sobre un cielo índigo.
                'desktop_island_visible': sum(island) < 90 and sky[2] > sky[0] and sky[2] > 60,
                'desktop_wallpaper_visible': sky[2] > 60 and at(width // 2, height // 2) != island,
            }
            # Vidrio oscuro en las tres islas y cielo entre ellas.
            samples = [at(16, 24), island, at(width - 16, 24)]
            gap = at(width // 2 - 190, 24)
            desktop_checks['topbar_capture'] = True
            desktop_checks['topbar_three_islands'] = (all(sum(px) < 150 for px in samples)
                                                      and sum(gap) > sum(samples[0]) + 60)
            top_w, top_h, top_pixels = crop_ppm(width, height, pixels, (0, 0, width, min(72, height)))
            (ROOT / 'docs/desktop/topbar.png').write_bytes(to_png(top_w, top_h, top_pixels))
            (DOCS / 'desktop-drm.png').write_bytes(to_png(width, height, pixels))
    spaces = WORK / 'spaces.ppm'
    spaces.unlink(missing_ok=True)
    run_linux(['debugfs', '-R', f'dump /home/cairn/.local/state/cairn/spaces.ppm {spaces}', image], capture_output=True)
    spaces_capture = False
    if mode == 'accelerated' and spaces.exists() and spaces.stat().st_size > 0:
        sw, sh, sp = read_ppm(spaces)
        (ROOT / 'docs/desktop/spaces.png').write_bytes(to_png(sw, sh, sp))
        spaces_capture = True
    # Segunda captura con las aplicaciones abiertas (Terminal y Archivos).
    apps = WORK / 'apps.ppm'
    apps.unlink(missing_ok=True)
    run_linux(['debugfs', '-R', f'dump /home/cairn/.local/state/cairn/apps.ppm {apps}', image],
              capture_output=True)
    if mode == 'accelerated' and apps.exists() and apps.stat().st_size > 0:
        width, height, pixels = read_ppm(apps)
        (ROOT / 'docs/apps/apps-drm.png').write_bytes(to_png(width, height, pixels))
    menu_capture = WORK / 'context-menu.ppm'
    menu_visible = False
    if mode == 'scanout' and menu_capture.exists():
        width, height, pixels = read_ppm(menu_capture)
        (ROOT / 'docs/desktop/context-menu.png').write_bytes(to_png(width, height, pixels))
        at = lambda x, y: pixels[(y * width + x) * 3:(y * width + x) * 3 + 3]
        menu_visible = abs(sum(at(10, height - 100)) - sum(at(30, height - 100))) > 20
    checks = {
        'shell_menu_pixels_visible': menu_visible,
        'font_shaping': transcript.count('CAIRN_FONT_SHAPING_OK family=') == 2 and 'CAIRN_GRAPHICS_FONT_RC=0' in transcript,
        'compositor_exit_success': 'CAIRN_GRAPHICS_COMPOSITOR_RC=0' in transcript,
        'client_exit_success': 'CAIRN_GRAPHICS_CLIENT_RC=0' in transcript,
        'client_600_frames': any(r.get('event') == 'complete' and r.get('frames', 0) >= 600 for r in records),
        'idle_frames_skipped': any(r.get('backend') == 'drm-idle' and r.get('idle_frames', 0) > 0 for r in records),
        'drm_flip_metrics': any(r.get('backend') == 'drm-interval' and r.get('total_frames', 0) >= 600 for r in records),
        'keyboard': any(r.get('event') == 'key' and r.get('code') == 30 for r in records),
        'pointer': any(r.get('event') == 'button' for r in records),
        'session_paused': any(r.get('session') == 'paused' for r in records),
        'session_reactivated': any(r.get('session') == 'active' for r in records),
        'clean_shutdown': 'CAIRN_ROOT_READONLY' in transcript,
        'transcript_complete': 'CAIRN_GRAPHICS_DONE\r\n' in transcript,
        'window_moved': any(r.get('window') == 'move' and (r.get('x'), r.get('y')) == (172, 246)
                            for r in records),
        'window_maximized': any(r.get('window') == 'maximize' and r.get('x') == 0 and r.get('y') == 34
                                and r.get('w') == OUTPUT[0] for r in records),
        'window_restored': any(r.get('window') == 'restore' and (r.get('x'), r.get('y')) == (172, 246)
                              for r in records),
        'terminal_launched': any(r.get('shell') == 'launch' and r.get('app') == 'terminal' and 'pid' in r
                                 for r in records),
        'files_launched': any(r.get('shell') == 'launch' and r.get('app') == 'archivos' and 'pid' in r
                              for r in records),
        'files_mapped': any(r.get('window') == 'map' and r.get('app_id') == 'org.cairnos.Files' for r in records),
        'browser_launched': any(r.get('shell') == 'launch' and r.get('app') == 'navegador' and 'pid' in r
                                for r in records),
        'browser_mapped': any(r.get('window') == 'map' and r.get('app_id') == 'brave-browser' for r in records),
        'cursor_pointer_on_dock': any(r.get('cursor') == 'pointer' for r in records),
        'context_menu_popup': any(r.get('popup') == 'new' for r in records),
        'context_menu_grab': any(r.get('popup') == 'grab' for r in records),
        'context_menu_closed': any(r.get('popup') == 'closed' for r in records),
        'window_resized': any(r.get('window') == 'resize' and r.get('w') == 700 for r in records)
                          and any(r.get('event') == 'resized' and r.get('w') == 700 for r in records),
        'desktop_context_menu': any(r.get('shell') == 'context-menu' and r.get('source') == 'Wallpaper' for r in records),
        'shell_menu_escape': any(r.get('shell') == 'context-menu-closed' and r.get('reason') == 'escape' for r in records),
        'dock_context_menu': any(r.get('shell') == 'context-menu' and r.get('source') == 'Dock' for r in records),
        'shell_context_menu_closed': sum(r.get('shell') == 'context-menu-closed' for r in records) >= 2,
        'resize_cursor': any(r.get('cursor') == 'ew-resize' for r in records),
        'window_minimized': any(r.get('window') == 'minimize' for r in records),
        'window_unminimized': any(r.get('window') == 'unminimize' for r in records),
        'dock_tracks_minimized': any(r.get('shell') == 'dock-state' and r.get('app') == 'terminal'
                                      and r.get('running') is True and r.get('minimized') is True for r in records),
        'dock_tracks_closed': any(r.get('shell') == 'dock-state' and r.get('app') == 'terminal'
                                   and r.get('running') is False for r in records),
        'dock_activates_existing': sum(r.get('shell') == 'activate' and r.get('app') == 'terminal' for r in records) >= 2,
        'terminal_instances': sum(r.get('window') == 'map' and r.get('app_id') == 'org.cairnos.Terminal' for r in records) == 2,
        'terminal_mapped': any(r.get('window') == 'map' and r.get('app_id') == 'org.cairnos.Terminal'
                               for r in records),
        'island_hover_opens': any(r.get('shell') == 'island' and r.get('open') is True for r in records),
        'island_timer_tab': any(r.get('shell') == 'island-action' and r.get('action') == 'Tab(Timer)'
                                for r in records),
        'island_timer_started': any(r.get('shell') == 'island-action' and r.get('action') == 'TimerPreset(60)'
                                    for r in records),
        'island_closes_on_leave': any(r.get('shell') == 'island' and r.get('open') is False for r in records),
        'shell_mapped': any(r.get('shell') == 'mapped' for r in records),
        'window_animates_minimize': any(r.get('window') == 'animate' and r.get('kind') == 'Minimize' for r in records),
        'window_animates_restore': any(r.get('window') == 'animate' and r.get('kind') == 'Restore' for r in records),
        'window_animates_maximize': any(r.get('window') == 'animate' and r.get('kind') == 'Resize' for r in records),
        'dock_previews_open': any(r.get('shell') == 'previews' and r.get('app') == 'terminal'
                                  and r.get('windows', 0) >= 1 for r in records),
        'window_capture': any(r.get('capture') == 'window' and r.get('w', 0) > 0 for r in records),
        'dock_preview_captured': any(r.get('shell') == 'preview-captured' for r in records),
        'dock_preview_activates': any(r.get('shell') == 'preview-activate' for r in records),
        'dock_order_persisted': 'pinned=navegador,archivos,terminal' in transcript,
        'browser_own_icon': any(r.get('shell') == 'app-icons' and 'navegador' in r.get('own', [])
                                for r in records),
        'launcher_opened': any(r.get('shell') == 'launcher' and r.get('open') is True
                               and r.get('apps', 0) >= 2 for r in records),
        'launcher_search': any(r.get('shell') == 'launcher-query' and r.get('query') == 'ar'
                               and r.get('results', 0) >= 1 for r in records),
        'launcher_closed': any(r.get('shell') == 'launcher' and r.get('open') is False for r in records),
        'dock_drag_reorders': any(r.get('shell') == 'dock-drop' and r.get('outcome') == 'Moved' for r in records)
                              and any(r.get('shell') == 'dock-saved' and (r.get('pinned') or [''])[0] == 'navegador'
                                      for r in records),
        'dock_drag_removes': any(r.get('shell') == 'dock-drop' and r.get('outcome') == 'Removed("ajustes")'
                                 for r in records)
                             and any(r.get('shell') == 'dock-saved' and 'ajustes' not in r.get('pinned', ['ajustes'])
                                     for r in records),
        'shell_glass': any(r.get('shell') == 'glass' and r.get('available') is True for r in records),
        'workspace_created': any(r.get('workspace') == 'create' and r.get('id') == 'workspace-2' for r in records),
        'workspace_terminal_moved': any(r.get('workspace') == 'move-window' and r.get('app_id') == 'org.cairnos.Terminal'
                                        and r.get('to') == 'workspace-2' for r in records),
        'workspace_keyboard_switch': sum(r.get('workspace') == 'switch' and r.get('to') in ('workspace-1', 'workspace-2') for r in records) >= 3,
        'workspace_terminal_hidden_and_restored': any(r.get('workspace') == 'window-visibility'
            and r.get('app_id') == 'org.cairnos.Terminal' and r.get('visible') is False for r in records)
            and any(r.get('workspace') == 'window-visibility' and r.get('app_id') == 'org.cairnos.Terminal'
                    and r.get('visible') is True for r in records),
        'spaces_panel_opened': any(r.get('shell') == 'spaces-panel' and r.get('open') is True for r in records),
        'spaces_panel_capture': spaces_capture,
        **desktop_checks,
    }
    renderer = next((r for r in records if 'renderer' in r), None)
    checks['renderer_identified'] = renderer is not None
    checks['window_pixels_visible'] = blue_pixels > 1000
    if mode == 'accelerated':
        checks.pop('window_pixels_visible')
        checks.pop('shell_menu_pixels_visible')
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
    workspace_pass = passes.get('accelerated', {})
    desktop_evidence = {
        'scope': 'virtual-hardware-drm',
        'image': 'images/cairn-graphics.ext4',
        'checks': {name: workspace_pass.get('checks', {}).get(name, False) for name in (
            'topbar_capture', 'topbar_three_islands', 'spaces_panel_opened', 'workspace_created',
            'workspace_terminal_moved', 'workspace_keyboard_switch',
            'workspace_terminal_hidden_and_restored', 'spaces_panel_capture')},
        'seconds': workspace_pass.get('seconds'),
        'unverified': ['physical-intel-drm', 'physical-amd-drm'],
    }
    (ROOT / 'docs/desktop/workspaces-test.json').write_text(json.dumps(desktop_evidence, indent=2) + '\n')
    print(json.dumps(report, indent=2))
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
