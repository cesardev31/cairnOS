#!/usr/bin/env python3
"""Pestañas y carpetas de la Terminal entre dos sesiones, con foot real en un
compositor anidado. La prueba hace de shell: abre lo guardado en su orden."""
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/session-restore'
COMPOSITOR = Path(os.environ.get('CAIRN_TEST_COMPOSITOR', ROOT / 'build/cargo/debug/cairn-compositor'))
FOOT = os.environ.get('CAIRN_TEST_FOOT', 'foot')


def libraries():
    """Bibliotecas del sysroot, si quien prueba no las tiene instaladas."""
    path = os.environ.get('CAIRN_TEST_LIBRARY_PATH')
    return {'LD_LIBRARY_PATH': path} if path else {}


class Session:
    """Un compositor y sus terminales; al salir se cierra como al apagar."""
    def __init__(self, base, log):
        self.base, self.log, self.children = base, log, []

    def __enter__(self):
        self.runtime = Path(tempfile.mkdtemp(dir=self.base))
        host = Path(os.environ['XDG_RUNTIME_DIR']) / os.environ['WAYLAND_DISPLAY']
        self.env = {**os.environ, 'HOME': str(self.base), 'XDG_CONFIG_HOME': str(self.base / '.config'),
                    'XDG_STATE_HOME': str(self.base / 'state'), 'XDG_RUNTIME_DIR': str(self.runtime)}
        self.compositor = subprocess.Popen(
            [str(COMPOSITOR), '--backend', 'winit', '--socket', 'restore', '--frame-log', str(self.runtime / 'frames.jsonl')],
            env={**self.env, 'WAYLAND_DISPLAY': str(host), **libraries()}, stdout=self.log, stderr=self.log)
        try:
            self.wait(lambda: (self.runtime / 'restore').exists())
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        for child in [self.compositor, *self.children]:
            child.terminate()
        for child in [self.compositor, *self.children]:
            child.wait(timeout=5)

    def wait(self, ready):
        end = time.monotonic() + 10
        while time.monotonic() < end:
            if self.compositor.poll() is not None:
                raise RuntimeError('el compositor terminó; ver nested.log')
            if value := ready():
                return value
            time.sleep(0.05)
        raise TimeoutError(f'no llegó el estado esperado: {self.windows()}, terminales {[c.poll() for c in self.children]}')

    def ask(self, line):
        with socket.socket(socket.AF_UNIX) as stream:
            stream.settimeout(3)
            stream.connect(str(self.runtime / 'cairn-workspaces.sock'))
            stream.sendall((line + '\n').encode())
            stream.shutdown(socket.SHUT_WR)
            data = bytearray()
            while chunk := stream.recv(8192):
                data.extend(chunk)
        return data.decode()

    def windows(self):
        return [line.split('\t') for line in self.ask('list').splitlines()]

    def terminal(self, directory, shell='sleep 60'):
        env = {**self.env, 'WAYLAND_DISPLAY': 'restore', **libraries()}
        child = subprocess.Popen([FOOT, '--config=/dev/null', '--app-id=org.cairnos.Terminal', '--override=resize-by-cells=no',
                                  '--override=initial-window-size-pixels=600x300', f'--working-directory={directory}',
                                  'sh', '-c', shell], env=env, stdout=self.log, stderr=self.log)
        self.children.append(child)

    def saved(self):
        assert self.ask('prepare-exit').strip() == 'ok'
        rows = (self.base / 'state/cairn/session.windows').read_text().splitlines()
        assert rows[0] == 'cairn-session-v2', rows
        return [row.split('\t') for row in rows[1:]]


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    checks, saved = {}, []
    try:
        with tempfile.TemporaryDirectory(prefix='cairn-session-') as temporary, (DOCS / 'nested.log').open('w') as log:
            base = Path(temporary)
            (base / '.config/cairn').mkdir(parents=True)
            (base / '.config/cairn/desktop.conf').write_text('restore_session=true\n')
            folders = [base / name for name in ('uno', 'dos con espacio', 'tres ñ', 'sola')]
            for folder in folders:
                folder.mkdir()
            with Session(base, log) as s:
                # La primera se abre en otra carpeta y entra con `cd`, como una persona.
                s.terminal(base, f'cd "{folders[0]}"; sleep 60; :')
                s.wait(lambda: [int(w[6]) > 1 for w in s.windows()] == [True])
                for i in (1, 2):
                    assert s.ask('tab').strip() == 'ok'
                    s.terminal(folders[i])
                    s.wait(lambda: len(s.windows()) == i + 1 and all(int(w[6]) > 1 for w in s.windows()))
                s.terminal(folders[3])
                s.wait(lambda: len(s.windows()) == 4 and all(int(w[6]) > 1 for w in s.windows()))
                time.sleep(0.5)
                saved.append(s.saved())
            first = saved[0]
            decoded = [unquote(r[10]) for r in first]
            checks['guarda_cada_carpeta'] = decoded == [str(folders[i]) for i in (3, 2, 0, 1)]
            checks['guarda_el_grupo_y_el_orden'] = [r[9] for r in first] == ['0', '2', '0', '1'] and first[0][8] == '0' \
                and len({r[8] for r in first[1:]}) == 1 and first[1][8] != '0'
            # Columna del archivo que cambia en las tres pestañas de cada caso.
            for name, column in (('vuelve_igual', None), ('y_otra_vez', None), ('en_otro_escritorio', 1), ('maximizada', 6), ('minimizada', 7)):
                before = [list(r) for r in first]
                if column:
                    for row in before[1:]:
                        row[column] = '1'
                    state = '\n'.join(['cairn-session-v2', *map('\t'.join, before)]) + '\n'
                    (base / 'state/cairn/session.windows').write_text(state)
                with Session(base, log) as s:
                    # Como la cola: cada ventana espera a la anterior; las pestañas, 0,4 s.
                    for i, folder in enumerate(decoded):
                        s.terminal(folder)
                        if i < 2:
                            s.wait(lambda: [int(w[6]) > 1 for w in s.windows()] == [True] * (i + 1))
                        time.sleep(0.4)
                    s.wait(lambda: len(s.windows()) == 4)
                    time.sleep(0.3)
                    rows = s.windows()
                    after = s.saved()
                checks[name] = after == before and sum(bool(r[8]) for r in rows) == 2
                if not checks[name]:
                    saved += [name, before, after, rows]
    finally:
        (DOCS / 'nested.json').write_text(json.dumps({
            'command': 'python3 scripts/test_session_restore.py', 'checks': checks,
            'passed': bool(checks) and all(checks.values()),
        }, ensure_ascii=False, indent=2) + '\n')
    if not all(checks.values()):
        print(*saved, sep='\n')
    assert checks and all(checks.values()), checks
    print(json.dumps(checks, ensure_ascii=False))


if __name__ == '__main__':
    main()
