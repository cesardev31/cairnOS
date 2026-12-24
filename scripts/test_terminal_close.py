#!/usr/bin/env python3
"""Cerrar la ventana de la Terminal, con foot reales en un compositor anidado."""
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/tabs'
# Con `set -m` el programa ocupa la terminal, como al escribirlo en el shell.
BUSY = 'set -m; sleep 60; true'
IDLE = 'read line'


def main():
    checks = {}
    children = []
    probe = os.environ.get('CAIRN_TEST_PROBE', str(ROOT / 'build/cargo/debug/examples/window_state_probe'))
    compositor_path = os.environ.get('CAIRN_TEST_COMPOSITOR', str(ROOT / 'build/cargo/debug/cairn-compositor'))
    foot = os.environ.get('CAIRN_TEST_FOOT', 'foot')
    with tempfile.TemporaryDirectory(prefix='cairn-close-') as temporary, (DOCS / 'nested-close.log').open('w') as log:
        base = Path(temporary)
        # Responde en lugar de la persona y guarda lo que se le preguntó.
        (base / 'cairn-dialog').write_text(f'#!/bin/sh\nprintf "%s\\n" "pantalla=$WAYLAND_DISPLAY" "$@" > {base}/part\nmv {base}/part {base}/asked\n'
                                           f'exit $(cat {base}/answer)\n')
        (base / 'cairn-dialog').chmod(0o755)
        host = Path(os.environ['XDG_RUNTIME_DIR']) / os.environ['WAYLAND_DISPLAY']
        library = os.environ.get('CAIRN_TEST_LIBRARY_PATH')
        env = {**os.environ, 'XDG_RUNTIME_DIR': temporary, 'XDG_STATE_HOME': f'{base}/state', 'XDG_CONFIG_HOME': f'{base}/config',
               'PATH': f'{base}:{os.environ["PATH"]}'}
        if library:
            env['LD_LIBRARY_PATH'] = library
        client = {**env, 'WAYLAND_DISPLAY': 'close'}
        compositor = subprocess.Popen([compositor_path, '--backend', 'winit', '--socket', 'close', '--frame-log', f'{base}/frames.jsonl'],
                                      env={**env, 'WAYLAND_DISPLAY': str(host)}, stdout=log, stderr=log)
        try:
            def wait(predicate):
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    if value := predicate():
                        return value
                    time.sleep(0.05)
                raise TimeoutError('no llegó el estado esperado; ver nested-close.log')

            def control(line):
                with socket.socket(socket.AF_UNIX) as stream:
                    stream.settimeout(3)
                    stream.connect(f'{base}/cairn-workspaces.sock')
                    stream.sendall((line + '\n').encode())
                    return b''.join(iter(lambda: stream.recv(8192), b'')).decode()

            def titles():
                return [row.split('\t')[3] for row in control('list').splitlines() if int(row.split('\t')[6]) > 1]

            def terminal(title, script, tab=False):
                if tab:
                    control('tab')
                children.append(subprocess.Popen([foot, '--app-id=org.cairnos.Terminal', f'--title={title}', '--override=locked-title=yes',
                                                  'sh', '-c', script], env=client, stdout=log, stderr=log))
                wait(lambda: title in titles())
                time.sleep(0.4)

            def close(title, answer=0):
                """Pulsa cerrar; devuelve la pregunta, si la hubo, y lo que queda abierto."""
                (base / 'asked').unlink(missing_ok=True)
                (base / 'answer').write_text(str(answer))
                subprocess.run([probe, '--close', title], env=client, check=True, stdout=subprocess.DEVNULL)
                time.sleep(1.2)
                asked = base / 'asked'
                return asked.read_text() if asked.exists() else '', titles()

            wait((base / 'cairn-workspaces.sock').exists)
            time.sleep(0.3)
            terminal('sola', IDLE)
            checks['sola_y_libre_cierra_sin_preguntar'] = close('sola') == ('', [])
            terminal('ocupada', BUSY)
            asked, left = close('ocupada', 1)
            checks['con_programa_pregunta_y_dice_cual'] = 'sleep' in asked and 'pantalla=close\n' in asked and left == ['ocupada']
            checks['al_aceptar_se_cierra'] = close('ocupada')[1] == []
            terminal('uno', IDLE)
            terminal('dos', IDLE, tab=True)
            terminal('tres', IDLE, tab=True)
            asked, left = close('tres', 1)
            checks['con_pestañas_pregunta'] = '3' in asked and 'sleep' not in asked
            checks['cancelar_no_cierra_nada'] = sorted(left) == ['dos', 'tres', 'uno']
            checks['aceptar_cierra_todas'] = close('tres')[1] == []
        finally:
            compositor.terminate()
            compositor.wait(10)
            for child in children:
                child.terminate()
    passed = len(checks) == 6 and all(checks.values())
    (DOCS / 'nested-close.json').write_text(json.dumps(
        {'command': 'python3 scripts/test_terminal_close.py', 'checks': checks, 'passed': passed}, ensure_ascii=False, indent=2) + '\n')
    print(json.dumps(checks, ensure_ascii=False))
    assert passed


if __name__ == '__main__':
    main()
