#!/usr/bin/env python3
"""La pantalla de inicio responde al borrar igual que al escribir.

Teclea tres letras, espera y captura (referencia). Luego teclea otras tres,
espera, borra esas tres seguidas y captura a los ~150 ms. La franja de la
contraseña tiene que coincidir con la referencia: si la pantalla no se
redibuja hasta su cuadro de cada medio segundo, aún se ven los puntos borrados.

Uso: testbed_greeter_input.py [BINARIO_DEL_GREETER]  (por omisión, el recién compilado).
"""
import json
from pathlib import Path
import re
import sys
import time

from testbed_graphics import qmp_call, read_ppm
from testbed_session import TARGET_BIN, WORK, Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/greeter'
# Franja central donde están el campo y los puntos, a 1280x800 (sin el reloj).
BAND = (300, 620)


def band(s, name):
    raw = WORK / f'greeter-{name}.ppm'
    qmp_call(s.stream, 'screendump', {'filename': str(raw), 'device': 'video0', 'head': 0})
    time.sleep(.2)
    w, h, pixels = read_ppm(raw)
    return pixels[BAND[0] * w * 3:BAND[1] * w * 3], w


def main():
    binary = Path(sys.argv[1]) if len(sys.argv) > 1 else TARGET_BIN / 'cairn-greeter'
    DOCS.mkdir(parents=True, exist_ok=True)
    marker = WORK / 'installed'
    WORK.mkdir(parents=True, exist_ok=True)
    marker.write_text('')
    files = {'/etc/cairn/installed': marker, '/usr/bin/cairn-greeter': binary}
    with Session('greeter-input', files, file_modes={'/etc/cairn/installed': 0o100644}, screen_console=True) as s:
        end = time.monotonic() + 90
        while 'CAIRN_GREETER_READY' not in s.transcript:
            if time.monotonic() > end:
                raise SystemExit('No salió la pantalla de inicio')
            s.run('sleep 1')
        time.sleep(4)
        for c in 'abc':
            s.key(c, pause=.15)
        time.sleep(1.5)
        reference, width = band(s, 'reference')
        for c in 'def':
            s.key(c, pause=.15)
        time.sleep(1.5)
        for _ in range(3):
            qmp_call(s.stream, 'send-key', {'keys': [{'type': 'qcode', 'data': 'backspace'}], 'hold-time': 30})
            time.sleep(.05)
        time.sleep(.15)
        after, _ = band(s, 'after-delete')
        differing = sum(1 for i in range(0, len(after), 3) if after[i:i + 3] != reference[i:i + 3])
    result = {'binary': str(binary.name if binary.parent == TARGET_BIN else binary), 'differing_pixels': differing,
              'passed': differing < 50}
    print(json.dumps(result))
    return result


if __name__ == '__main__':
    raise SystemExit(0 if main()['passed'] else 1)
