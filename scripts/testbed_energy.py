#!/usr/bin/env python3
"""Ahorro de energía en la máquina de prueba.

Deja el equipo sin tocar hasta que el compositor apaga la pantalla, comprueba
que una tecla la enciende, pulsa el botón de encendido (ACPI, como el de un PC)
y espera el menú de energía, y abre Ajustes → Energía. La máquina de prueba no
tiene batería, tapa ni suspensión (virtio-gpu pierde la imagen al despertar):
eso lo cubren las pruebas de `cairn-compositor` y `cairn-shell` con un `/sys`
de portátil. Resultado en docs/energy/."""
import json
import time
from pathlib import Path

from testbed_graphics import qmp_call
from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/energy'
BIN = ROOT / 'sysroot/usr/bin'
FILES = {f'/usr/bin/{name}': BIN / name for name in ('cairn-compositor', 'cairn-shell', 'cairn-settings')}
SHELL_LOG = '~/.local/state/cairn/shell.log'
SESSION_LOG = '/tmp/session.log'


def main():
    checks, facts, log = {}, {}, []
    DOCS.mkdir(parents=True, exist_ok=True)
    with Session('energy', FILES, ram='4096') as s:
        def run(command, timeout=60):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out

        def appears(pattern, where, timeout):
            try:
                s.wait(f"grep -qE '{pattern}' {where}", timeout)
                return True
            except RuntimeError:
                return False

        try:
            # La pantalla se apaga a los 2 minutos (el mínimo que ofrece Ajustes).
            run("mkdir -p ~/.config/cairn && printf 'screen_off_ac=2\\npower_key=ask\\n' >> ~/.config/cairn/desktop.conf")
            s.desktop()
            started = time.monotonic()
            facts['can_suspend'] = run('cairn-power state')[1].strip().replace('\n', ' ')
            checks['screen_off_when_idle'] = appears('"power":"screen","on":false', SESSION_LOG, 200)
            facts['screen_off_after_secs'] = round(time.monotonic() - started)
            checks['not_before_two_minutes'] = facts['screen_off_after_secs'] >= 110
            s.shot(DOCS / 'pantalla-apagada.png')
            s.key('shift')
            checks['key_turns_it_on'] = appears('"power":"screen","on":true', SESSION_LOG, 10)
            time.sleep(2)
            s.shot(DOCS / 'pantalla-encendida.png')
            # Botón de encendido de la máquina (ACPI): con «Preguntar» abre el menú.
            qmp_call(s.stream, 'system_powerdown')
            checks['power_key_seen'] = appears('"power":"key","action":"ask"', SESSION_LOG, 15)
            checks['power_menu_opens'] = appears('"shell":"power-menu"', SHELL_LOG, 10)
            time.sleep(2)
            s.shot(DOCS / 'boton-encendido.png')
            checks['still_running'] = run('pgrep -x cairn-composito >/dev/null')[0] == 0
            s.key('esc')
            run('printf energia > $XDG_RUNTIME_DIR/cairn-settings.section; cairn-settings >/tmp/settings.log 2>&1 &')
            time.sleep(8)
            s.shot(DOCS / 'ajustes-energia.png')
            checks['settings_open'] = run('pgrep -x cairn-settings >/dev/null')[0] == 0
            facts['power_log'] = run(f"grep '\"power\"' {SESSION_LOG} | head -n 20")[1]
        finally:
            (DOCS / 'testbed.log').write_text(''.join(log) + '\n--- consola ---\n' + s.transcript)
    result = {'passed': all(checks.values()), 'checks': checks, 'facts': facts}
    (DOCS / 'testbed.json').write_text(json.dumps(result, indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(checks, indent=2))
    raise SystemExit(0 if result['passed'] else 1)


if __name__ == '__main__':
    main()
