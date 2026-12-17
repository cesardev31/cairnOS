#!/usr/bin/env python3
"""Caja de apps, arrastre al dock y Ajustes, con ratón y teclado en la máquina de prueba.

Abre la caja en sus tres vistas, lleva una app al dock y la saca, abre el
buscador con Super + Espacio y cambia en Ajustes la vista, el dock, la isla y
la velocidad. Cada paso se comprueba en el registro del escritorio o en las
preferencias guardadas, y las capturas quedan en `docs/desktop/launcher/`."""
import json
import re
import time

from testbed_graphics import OUTPUT, qmp_call
from testbed_session import ROOT, Session

DOCS = ROOT / 'docs/desktop/launcher'
NAMES = ('cairn-shell', 'cairn-settings', 'cairn-compositor')
FILES = {f'/usr/bin/{name}': ROOT / 'sysroot/usr/bin' / name for name in NAMES}
LOG = '~/.local/state/cairn/shell.log'
CONF = '~/.config/cairn/desktop.conf'
W, H = OUTPUT
DOCK_Y = H - 40


def button(s, down):
    qmp_call(s.stream, 'input-send-event', {'events': [{'type': 'btn', 'data': {'down': down, 'button': 'left'}}]})


def glide(s, start, end, steps=14):
    """Mueve el puntero poco a poco, como una mano."""
    for i in range(1, steps + 1):
        k = i / steps
        x, y = (a + (b - a) * k for a, b in zip(start, end))
        qmp_call(s.stream, 'input-send-event', {'events': [
            {'type': 'abs', 'data': {'axis': 'x', 'value': round(x * 32767 / W)}},
            {'type': 'abs', 'data': {'axis': 'y', 'value': round(y * 32767 / H)}}]})
        time.sleep(.03)


def events(s, kind):
    """Anotaciones de un tipo en el registro del escritorio."""
    out = s.run(f"grep '\"shell\":\"{kind}\"' {LOG}")[1]
    return [json.loads(line) for line in re.findall(r'^\{.*\}$', out, re.M)]


def dock(position, count):
    """Centro del icono `position` del dock en reposo; `count` es el botón Aplicaciones."""
    return W / 2 - 28 * count - 4 + 56 * position + (9 if position == count else 0), DOCK_Y


def pinned(s):
    return s.run('cat ~/.config/cairn/dock*')[1].strip().removeprefix('pinned=').split(',')


def drag(s, start, end, shot=None):
    s.move(*start)
    button(s, True)
    glide(s, start, end)
    time.sleep(1)
    if shot:
        s.shot(DOCS / shot)
    button(s, False)
    time.sleep(2)


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    checks = {}
    with Session('launcher', FILES) as s:
        s.desktop()
        before = pinned(s) if s.run('ls ~/.config/cairn/dock*')[0] == 0 else ['archivos', 'navegador', 'tienda', 'terminal', 'monitor', 'ajustes']

        # Vista completa.
        s.click(*dock(6, 6), pause=4)
        s.shot(DOCS / 'completa.png')
        checks['full_view'] = events(s, 'launcher')[-1].get('view') == 'Full'
        s.key('esc', pause=4)
        checks['escape_closes'] = events(s, 'launcher')[-1]['open'] is False

        # Sacar una app del dock, lejos de su borde.
        drag(s, dock(3, 6), (500, 300), 'sacar-del-dock.png')
        checks['dragged_out'] = pinned(s) == [a for a in before if a != 'terminal']

        # Llevarla de la caja al dock, entre la segunda y la tercera. La caja
        # tiene seis apps en una fila; Terminal es la quinta.
        s.click(*dock(5, 5), pause=4)
        tile = (W / 2 + 190, 195)
        target = (dock(2, 5)[0] - 28, DOCK_Y)
        drag(s, tile, target, 'llevar-al-dock.png')
        order = pinned(s)
        checks['dragged_in'] = order.count('terminal') == 1 and len(order) == 6
        checks['lands_where_dropped'] = order.index('terminal') in (1, 2)
        checks['launcher_stays_open'] = events(s, 'launcher')[-1]['open'] is True
        s.shot(DOCS / 'en-el-dock.png')

        # Soltar fuera del dock no cambia nada ni abre la app.
        drag(s, tile, (300, 500))
        checks['dropped_elsewhere'] = pinned(s) == order and not events(s, 'launch')
        s.key('esc', pause=4)

        # Buscador con el teclado, con cualquier vista elegida.
        s.key('meta_l', 'spc', pause=3)
        checks['super_space_opens'] = events(s, 'launcher')[-1].get('view') == 'Search'
        s.type('ajus')
        time.sleep(3)
        s.shot(DOCS / 'buscador.png')
        s.key('ret', pause=6)
        checks['enter_launches'] = s.run('grep -lx cairn-settings /proc/[0-9]*/comm')[0] == 0
        s.key('meta_l', 'spc', pause=3)
        s.key('meta_l', 'spc', pause=3)
        checks['super_space_closes'] = events(s, 'launcher')[-1]['open'] is False

        # Ajustes: se busca la sección y se pulsa en ella.
        s.shot(DOCS / 'ajustes.png')
        result = settings(s)
        checks.update(result)
        checks['shell_alive'] = s.run('grep -lx cairn-shell /proc/[0-9]*/comm')[0] == 0
        checks['no_panics'] = s.run(f'! grep -q panicked {LOG} /tmp/session.log')[0] == 0
        (DOCS / 'shell.log').write_text(s.run(f'cat {LOG}')[1])
    report = {'command': 'python3 scripts/testbed_launcher.py', 'checks': checks, 'passed': all(checks.values())}
    (DOCS / 'results.json').write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(report, indent=2, ensure_ascii=False))
    if not report['passed']:
        raise SystemExit(1)


def settings(s):
    """Cambia cada sección de «Escritorio» con el ratón; la ventana está donde la pone el compositor."""
    checks = {}
    section = {'dock': 333, 'caja': 364, 'isla': 395, 'animaciones': 426}

    def choose(name, at, line):
        # Sin GPU la ventana puede tardar en redibujarse: se da tiempo y otra ocasión.
        for _ in range(3):
            s.click(130, section[name], pause=4)
            s.click(*at, pause=2)
            if s.run(f'grep -qx {line} {CONF}')[0] == 0:
                return True
        return False

    checks['settings_launcher_view'] = choose('caja', (678, 307), 'launcher=compacta')
    checks['settings_launcher_icons'] = choose('caja', (951, 462), 'launcher_icons=80')
    s.shot(DOCS / 'ajustes-caja.png')
    checks['settings_dock_bounce'] = choose('dock', (973, 615), 'dock_bounce=false')
    s.shot(DOCS / 'ajustes-dock.png')
    checks['settings_island_hover'] = choose('isla', (973, 356), 'island_hover=false')
    checks['settings_notice_secs'] = choose('isla', (967, 535), 'notice_secs=12')
    s.shot(DOCS / 'ajustes-isla.png')
    checks['settings_speed'] = choose('animaciones', (956, 309), 'speed=rapida')
    s.shot(DOCS / 'ajustes-animaciones.png')
    # La vista elegida se usa al momento desde el botón del dock.
    s.click(*dock(6, 6), pause=4)
    s.shot(DOCS / 'compacta.png')
    checks['compact_view_applies'] = events(s, 'launcher')[-1].get('view') == 'Compact'
    s.key('esc', pause=3)
    checks['settings_no_motion'] = choose('animaciones', (973, 248), 'reduced_motion=true')
    s.click(*dock(6, 6), pause=2)
    checks['opens_without_motion'] = events(s, 'launcher')[-1]['open'] is True
    return checks


if __name__ == '__main__':
    main()
