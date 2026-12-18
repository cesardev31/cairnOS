#!/usr/bin/env python3
"""Portapapeles y aviso de actualizaciones en la máquina de prueba.

Portapapeles: una terminal copia dos textos (OSC 52, como al copiar en `foot`),
el compositor los recoge y el escritorio los guarda. Super + V abre el
historial; se escribe para buscar, Intro lo vuelve a poner en el portapapeles y
otra terminal lo pega con Ctrl + Mayús + V. Lo pegado se comprueba en un archivo.

Actualizaciones: el servicio del sistema (`cairn system --watch`) arranca con
el equipo. Se simula lo que escribe al ver una versión nueva y se comprueba que
sale el aviso en la barra y que al pulsarlo se abre Ajustes → Actualizaciones.
"""
import json
import re
import time
from pathlib import Path

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/clipboard'
SHELL_LOG = '~/.local/state/cairn/shell.log'
COMPOSITOR_LOG = '/tmp/session.log'


def osc52(text):
    """Orden para que la terminal copie `text` (lo hace `foot`, no el guion)."""
    return f"printf '\\033]52;c;%s\\007' $(printf '{text}' | base64 -w0)"


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    checks = {}
    error = None
    with Session('clipboard', ram='4096') as s:
        def logged(pattern, where=SHELL_LOG, timeout=15):
            try:
                s.wait(f"grep -q '{pattern}' {where}", timeout, pattern)
                return True
            except RuntimeError:
                return False

        def count(pattern, where=COMPOSITOR_LOG):
            out = s.run(f"grep -c '{pattern}' {where}")[1].strip().splitlines()
            return int(out[-1]) if out and out[-1].isdigit() else 0

        try:
            s.desktop()
            # El servicio mira el repositorio publicado al minuto de arrancar y deja lo que vio.
            checks['update_service_checked'] = logged('^checked [0-9]', '/run/cairn-updates', timeout=150)
            s.run('cat /run/cairn-updates')
            # Una terminal copia dos textos, uno tras otro, con el foco puesto.
            script = f"sleep 2; {osc52('primero cairn')}; sleep 1; {osc52('segundo texto copiado')}; sleep 600"
            s.run(f'foot --app-id=copia sh -c "{script}" >/dev/null 2>&1 &')
            time.sleep(7)
            checks['compositor_captured_two'] = count('"clipboard":"copied"') >= 2
            s.key('meta_l', 'v', pause=1)
            checks['panel_opened'] = logged('"quick-panel","panel":"Some(Clipboard)"')
            checks['shell_received_two'] = s.run(f"test $(grep -c clipboard-copied {SHELL_LOG}) -ge 2")[0] == 0
            # Sin GPU la animación de apertura tarda en la máquina de prueba.
            time.sleep(2)
            s.shot(DOCS / 'historial.png')
            s.type('prim')
            time.sleep(1)
            s.shot(DOCS / 'busqueda.png')
            s.key('ret', pause=1.5)
            checks['set_requested'] = logged('"shell":"clipboard-set"')
            checks['compositor_owns_selection'] = count('"clipboard":"set"') >= 1
            s.shot(DOCS / 'copiado.png')
            # Otra terminal pega lo elegido.
            s.run('rm -f /tmp/pegado; foot --app-id=pega sh -c "cat > /tmp/pegado" >/dev/null 2>&1 &')
            time.sleep(3)
            s.key('ctrl', 'shift', 'v', pause=1)
            s.key('ret', pause=.5)
            s.key('ctrl', 'd', pause=1.5)
            pasted = s.run('cat /tmp/pegado')[1]
            checks['pasted_the_chosen_entry'] = 'primero cairn' in pasted and 'segundo' not in pasted

            # Aviso de actualización: lo que escribe el servicio al ver algo nuevo.
            s.send(f"sudo sh -c 'printf \"checked {int(time.time())}\\nnueva cairn-desktop 0.1.0-1 0.1.0-2\\n\" > /run/cairn-updates.new && chmod 644 /run/cairn-updates.new && mv /run/cairn-updates.new /run/cairn-updates'")
            s.expect('[Cc]ontraseña|[Pp]assword')
            s.send(s.password)
            s.expect(r'cairn\$ ')
            checks['indicator_seen'] = logged('"system-updates","newer":1', timeout=25)
            time.sleep(2)
            out = s.run(f"grep update-slot {SHELL_LOG} | tail -1")[1]
            found = re.search(r'"rect":\[([0-9.]+),([0-9.]+),([0-9.]+),([0-9.]+)\]', out)
            checks['indicator_in_bar'] = found is not None
            s.shot(DOCS / 'aviso-actualizacion.png')
            if found:
                x, y, w, h = (float(v) for v in found.groups())
                s.click(x + w / 2, y + h / 2, pause=4)
                checks['indicator_opens_settings'] = logged('"update-indicator","opened":true')
                s.shot(DOCS / 'ajustes-actualizaciones.png')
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
    print('Portapapeles y aviso de actualizaciones: correcto.')


if __name__ == '__main__':
    main()
