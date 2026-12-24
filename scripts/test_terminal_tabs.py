#!/usr/bin/env python3
"""Pestañas de Terminal con clientes foot reales en un compositor anidado."""
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/tabs'


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    checks = {}
    snapshots = {}
    children = []
    with tempfile.TemporaryDirectory(prefix='cairn-terminal-tabs-') as temporary:
        runtime = Path(temporary)
        host = Path(os.environ['XDG_RUNTIME_DIR']) / os.environ['WAYLAND_DISPLAY']
        env = {**os.environ, 'XDG_RUNTIME_DIR': temporary, 'WAYLAND_DISPLAY': str(host),
               'XDG_STATE_HOME': str(runtime / 'state')}
        # Solo el binario de diagnóstico usa el cargador de la toolchain.
        if os.environ.get('CAIRN_TEST_LIBRARY_PATH'):
            env['LD_LIBRARY_PATH'] = os.environ['CAIRN_TEST_LIBRARY_PATH']
        command = [os.environ.get('CAIRN_TEST_COMPOSITOR', str(ROOT / 'build/cargo/debug/cairn-compositor')), '--backend', 'winit',
                   '--socket', 'terminal-tabs', '--frame-log', str(runtime / 'frames.jsonl')]
        with (DOCS / 'nested-terminal.log').open('w') as log:
            compositor = subprocess.Popen(command, env=env, stdout=log, stderr=log)
            try:
                def wait_for(predicate):
                    deadline = time.monotonic() + 15
                    while time.monotonic() < deadline:
                        if compositor.poll() is not None:
                            raise RuntimeError('el compositor terminó; ver nested-terminal.log')
                        value = predicate()
                        if value:
                            return value
                        time.sleep(0.05)
                    raise TimeoutError('no llegó el estado esperado')

                wait_for(lambda: (runtime / 'terminal-tabs').exists())

                def control(line):
                    with socket.socket(socket.AF_UNIX) as stream:
                        stream.settimeout(3)
                        stream.connect(str(runtime / 'cairn-workspaces.sock'))
                        stream.sendall((line + '\n').encode())
                        data = bytearray()
                        while chunk := stream.recv(8192):
                            data.extend(chunk)
                        return data.decode()

                def windows():
                    return [line.split('\t') for line in control('list').splitlines()]

                probe = ROOT / 'build/cargo/debug/examples/window_state_probe'
                probe_env = {**os.environ, 'XDG_RUNTIME_DIR': temporary, 'WAYLAND_DISPLAY': 'terminal-tabs'}
                if os.environ.get('CAIRN_TEST_LIBRARY_PATH'):
                    probe_env['LD_LIBRARY_PATH'] = os.environ['CAIRN_TEST_LIBRARY_PATH']

                def states(*args):
                    return json.loads(subprocess.check_output([str(probe), *args], env=probe_env, text=True))

                def maximized(title):
                    return any(w['title'] == title and w['maximized'] and w['active'] for w in states())

                def opened(count):
                    rows = windows()
                    return rows if len(rows) == count and all(int(r[6]) > 1 for r in rows) else None

                def terminal(number):
                    child_env = {**os.environ, 'XDG_RUNTIME_DIR': temporary, 'WAYLAND_DISPLAY': 'terminal-tabs'}
                    child_env.pop('LD_LIBRARY_PATH', None)
                    child = subprocess.Popen(['foot', '--app-id=org.cairnos.Terminal', f'--title=tab-{number}',
                                              '--override=initial-window-size-pixels=600x300',
                                              '--override=resize-by-cells=no', '--override=pad=0x0',
                                              'sleep', '60'], env=child_env, stdout=log, stderr=log)
                    children.append(child)
                    return child

                first = terminal(1)
                single = wait_for(lambda: opened(1))[0]
                snapshots['single'] = single
                assert control('tab').strip() == 'ok'
                second = terminal(2)
                two = wait_for(lambda: opened(2))
                active = wait_for(lambda: next((r for r in windows() if r[3] == 'tab-2' and r[8]), None))
                wait_for(lambda: int(next(r for r in windows() if r[3] == 'tab-2')[7]) == int(single[7]) - 30)
                two = windows()
                active = next(r for r in two if r[8])
                snapshots['two'] = two
                checks['second_tab_reserves_row'] = int(active[5]) == int(single[5]) + 30 and int(active[7]) == int(single[7]) - 30
                checks['one_visible_tab'] = sum(bool(r[8]) for r in two) == 1
                assert control('tab').strip() == 'ok'
                third = terminal(3)
                wait_for(lambda: opened(3))
                wait_for(lambda: next((r for r in windows() if r[3] == 'tab-3' and r[8]), None))
                snapshots['three'] = windows()
                first.terminate()
                first.wait(timeout=5)
                wait_for(lambda: opened(2))
                checks['closing_hidden_keeps_row'] = all(int(r[5]) == int(active[5]) for r in windows() if r[8])
                third.terminate()
                third.wait(timeout=5)
                wait_for(lambda: opened(1))
                final = wait_for(lambda: next((r for r in windows() if r[3] == 'tab-2' and int(r[7]) == int(single[7])), None))
                snapshots['last'] = final
                checks['last_tab_recovers_content'] = int(final[5]) == int(single[5]) and int(final[7]) == int(single[7])
                checks['remaining_client_alive'] = second.poll() is None
                assert control('tab').strip() == 'ok'
                fourth = terminal(4)
                wait_for(lambda: opened(2))
                wait_for(lambda: next((r for r in windows() if r[3] == 'tab-4' and r[8] and int(r[7]) == int(single[7]) - 30), None))
                second.terminate()
                second.wait(timeout=5)
                wait_for(lambda: opened(1))
                last = wait_for(lambda: next((r for r in windows() if r[3] == 'tab-4' and int(r[7]) == int(single[7])), None))
                checks['closing_hidden_last_recovers_content'] = int(last[5]) == int(single[5]) and fourth.poll() is None
                snapshots['last_after_hidden_close'] = last
                fourth.terminate()
                fourth.wait(timeout=5)
                wait_for(lambda: len(windows()) == 0)
                fifth = terminal(5)
                normal = wait_for(lambda: opened(1))[0]
                states('--maximize', 'tab-5')
                wait_for(lambda: maximized('tab-5'))
                # Esperar a que el cliente confirme también la geometría.
                wait_for(lambda: int(windows()[0][6]) > int(normal[6]))
                assert control('tab').strip() == 'ok'
                sixth = terminal(6)
                transition = []
                def next_maximized():
                    rows = states()
                    transition.append(rows)
                    return any(w['title'] == 'tab-6' and w['maximized'] and w['active'] for w in rows)
                wait_for(next_maximized)
                wait_for(lambda: opened(2))
                checks['new_tab_stays_maximized'] = bool(wait_for(lambda: maximized('tab-6')))
                checks['opening_tab_keeps_maximized_focus'] = all(any(w['active'] and w['maximized'] for w in rows) for rows in transition)
                snapshots['new_tab_transition'] = transition
                snapshots['maximized_tabs'] = states()
                sixth.terminate()
                sixth.wait(timeout=5)
                wait_for(lambda: opened(1))
                checks['closing_active_keeps_maximized'] = bool(wait_for(lambda: maximized('tab-5')))
                assert control('tab').strip() == 'ok'
                seventh = terminal(7)
                wait_for(lambda: opened(2))
                wait_for(lambda: maximized('tab-7'))
                states('--restore', 'tab-7')
                restored = wait_for(lambda: next((r for r in windows() if r[3] == 'tab-7' and r[8] and int(r[6]) == int(normal[6]) and int(r[7]) == int(normal[7]) - 30), None))
                checks['new_tab_keeps_restore_geometry'] = bool(restored)
                checks['restored_tab_publishes_normal_state'] = not any(w['maximized'] for w in states() if w['active'])
                seventh.terminate()
                seventh.wait(timeout=5)
                wait_for(lambda: opened(1))
                recovered = wait_for(lambda: next((r for r in windows() if r[3] == 'tab-5' and int(r[7]) == int(normal[7])), None))
                checks['last_restored_tab_keeps_original_size'] = bool(recovered)
                snapshots['restored_last'] = recovered

            finally:
                for child in children:
                    if child.poll() is None:
                        child.terminate()
                        child.wait(timeout=5)
                compositor.terminate()
                compositor.wait(timeout=5)
                (DOCS / 'nested-terminal.json').write_text(json.dumps({
                    'command': 'python3 scripts/test_terminal_tabs.py', 'checks': checks,
                    'snapshots': snapshots, 'passed': bool(checks) and all(checks.values()),
                }, ensure_ascii=False, indent=2) + '\n')
    assert checks and all(checks.values()), checks
    print(json.dumps(checks))


if __name__ == '__main__':
    main()
