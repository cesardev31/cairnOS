#!/usr/bin/env python3
"""Teclas especiales en la máquina de prueba: volumen, silencio y multimedia.

Se pulsan como en el teclado de un portátil (teclas Fn): el compositor las
recibe, el escritorio cambia el sonido y lo enseña en la isla. Cada cambio se
comprueba fuera del escritorio con `wpctl`. La máquina de prueba no tiene brillo
ni panel táctil: eso lo cubren las pruebas de `cairn-shell` y `cairn-compositor`.
"""
import json
import re
import time
from pathlib import Path

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/keys'
SOUND = ['-audiodev', 'none,id=sound', '-device', 'intel-hda', '-device', 'hda-duplex,audiodev=sound']
SHELL_LOG = '~/.local/state/cairn/shell.log'
# El compositor escribe en la salida de la sesión (Session.desktop la guarda aquí).
COMPOSITOR_LOG = '/tmp/session.log'


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    checks = {}
    error = None
    with Session('keys', extra_args=SOUND, ram='4096') as s:
        def volume():
            out = s.run('wpctl get-volume @DEFAULT_AUDIO_SINK@')[1]
            found = re.search(r'Volume: ([0-9.]+)( \[MUTED\])?', out)
            return (round(float(found.group(1)) * 100), bool(found.group(2))) if found else (None, False)

        def shown(key):
            out = s.run(f'grep \'"hotkey","key":"{key}"\' {SHELL_LOG} | tail -1')[1]
            found = re.search(r'"shown":"([^"]*)"', out)
            return found.group(1) if found else None

        try:
            s.desktop()
            s.wait('wpctl status | grep -q "\\[vol"', 30, 'salida de sonido')
            s.run('wpctl set-volume @DEFAULT_AUDIO_SINK@ 0.40; wpctl set-mute @DEFAULT_AUDIO_SINK@ 0')
            time.sleep(3)  # el escritorio lee el volumen nuevo
            start = volume()
            checks['start_40'] = start == (40, False)
            s.key('volumeup', pause=.8)
            # El aviso dura 2,2 s en la isla: se captura enseguida.
            s.shot(DOCS / 'subir-volumen.png')
            checks['volume_up'] = volume() == (45, False)
            checks['volume_up_shown'] = shown('volume-up') == 'Volumen: 45 %'
            s.key('volumedown', pause=1.5)
            s.key('volumedown', pause=2)
            checks['volume_down_twice'] = volume() == (35, False)
            s.key('audiomute', pause=.8)
            s.shot(DOCS / 'silencio.png')
            checks['mute'] = volume()[1] is True
            checks['mute_shown'] = shown('mute') == 'Sonido silenciado'
            s.key('audiomute', pause=2)
            checks['unmute'] = volume() == (35, False)
            # Subir el volumen también quita el silencio.
            s.key('audiomute', pause=2)
            s.key('volumeup', pause=2)
            checks['volume_up_unmutes'] = volume() == (40, False)
            s.key('audioplay', pause=1.5)
            checks['media_key_reaches_compositor'] = s.run(f'grep -q \'"hotkey","key":"play-pause","sent":true\' {COMPOSITOR_LOG}')[0] == 0
            # Las teclas no llegan a las apps como texto: la terminal no recibe nada raro.
            checks['compositor_logged_all'] = s.run(f'test "$(grep -c \'"input":"hotkey"\' {COMPOSITOR_LOG})" -ge 7')[0] == 0
        except Exception as e:  # noqa: BLE001 - se informa con lo ya comprobado
            error = e
            checks['finished'] = False
        log = s.transcript[-8000:]
    (DOCS / 'testbed.log').write_text(log)
    passed = bool(checks) and all(checks.values())
    (DOCS / 'testbed.json').write_text(json.dumps({'passed': passed, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit(f'Falló: {error or [k for k, v in checks.items() if not v]}')
    print('Teclas especiales: correcto.')


if __name__ == '__main__':
    main()
