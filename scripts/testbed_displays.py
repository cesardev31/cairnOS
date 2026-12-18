#!/usr/bin/env python3
"""Varias pantallas en la máquina de prueba: enchufar, extender, duplicar y desenchufar.

La GPU virtual tiene dos salidas. La segunda se «enchufa» y se «desenchufa» con
la interfaz D-Bus de QEMU, como un monitor por HDMI. Se comprueba lo que hace
el compositor (registro), lo que ve Ajustes (`cairn-displays`) y lo que sale por
cada pantalla (capturas de cada salida).
"""
import json
import re
import time
from pathlib import Path

from testbed_graphics import qmp_call, read_ppm
from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/displays'
LOG = '/tmp/session.log'
PUBLISHED = '/run/user/1000/cairn-displays'
SHELL_LOG = '~/.local/state/cairn/shell.log'
# Cabecera de las ventanas (`cairn_shell::decoration::TITLEBAR_H`).
TITLEBAR = 34


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    checks = {}
    error = None
    with Session('displays', ram='4096', outputs=2) as s:
        def layouts():
            out = s.run(f"grep '\"displays\":\"layout\"' {LOG}")[1]
            return [json.loads(line[line.index('{'):]) for line in out.splitlines() if line.strip().startswith('{"displays":"layout"')]

        def wait_layout(count, mirror=False, timeout=30):
            end = time.monotonic() + timeout
            while time.monotonic() < end:
                found = layouts()
                if found and len(found[-1]['heads']) == count and any(h['mirror'] for h in found[-1]['heads']) == mirror:
                    return found[-1]['heads']
                time.sleep(1)
            raise RuntimeError(f'No llegó la colocación con {count} pantallas (espejo={mirror}): {layouts()[-1:]}')

        def last(kind):
            out = s.run(f"grep '{kind}' {LOG} | tail -1")[1]
            found = re.search(r'\{.*\}', out)
            return json.loads(found.group(0)) if found else None

        def capture(head):
            raw = s.qmp_path.with_suffix(f'.head{head}.ppm')
            qmp_call(s.stream, 'screendump', {'filename': str(raw), 'device': 'video0', 'head': head})
            time.sleep(.5)
            return read_ppm(raw)

        def difference(a, b):
            """Diferencia media por canal entre dos capturas del mismo tamaño (0-255)."""
            (_, _, x), (_, _, y) = a, b
            step = 97  # una muestra cada pocos píxeles basta
            total = sum(abs(x[i] - y[i]) for i in range(0, min(len(x), len(y)), step))
            return total / max(1, min(len(x), len(y)) // step)

        def varied(image):
            _, _, data = image
            values = data[::101]
            return max(values) - min(values) > 40

        def drag(start, end):
            s.move(*start)
            qmp_call(s.stream, 'input-send-event', {'events': [{'type': 'btn', 'data': {'button': 'left', 'down': True}}]})
            time.sleep(.4)
            for k in range(1, 6):
                s.move(start[0] + (end[0] - start[0]) * k / 5, start[1] + (end[1] - start[1]) * k / 5)
            time.sleep(.4)
            qmp_call(s.stream, 'input-send-event', {'events': [{'type': 'btn', 'data': {'button': 'left', 'down': False}}]})
            time.sleep(2)

        try:
            s.desktop()
            # Sin animaciones: las posiciones se leen al momento.
            s.run("mkdir -p ~/.config/cairn; grep -q reduced_motion ~/.config/cairn/desktop.conf 2>/dev/null || "
                  "printf 'reduced_motion=true\\n' >> ~/.config/cairn/desktop.conf")
            checks['one_display'] = len(wait_layout(1)) == 1 and s.run(f'test "$(wc -l < {PUBLISHED})" -eq 1')[0] == 0

            # Enchufar: por defecto se amplía el escritorio a la derecha.
            s.plug(1, (1280, 800))
            heads = wait_layout(2)
            second = next(h for h in heads if not h['primary'])
            checks['plugged_extends_right'] = (second['x'], second['y'], second['mirror']) == (1280, 0, False)
            checks['published_two'] = s.run(f'test "$(wc -l < {PUBLISHED})" -eq 2')[0] == 0
            s.desktop_rect = (0, 0, 2560, 800)
            time.sleep(3)
            empty = capture(1)
            checks['second_shows_wallpaper'] = varied(empty)
            s.shot(DOCS / 'extender-principal.png')
            s.shot(DOCS / 'extender-segunda.png', head=1)

            # Una ventana pasa a la segunda pantalla con Super + Mayús + →.
            s.run('cairn-terminal >/tmp/terminal.log 2>&1 &')
            time.sleep(5)
            s.key('meta_l', 'shift', 'right', pause=2)
            moved = last('"displays":"moved"')
            checks['window_moved_to_second'] = bool(moved) and moved['x'] >= 1280
            with_window = capture(1)
            checks['second_shows_window'] = difference(empty, with_window) > 3
            s.shot(DOCS / 'ventana-en-la-segunda.png', head=1)

            # Arrastrarla de vuelta: el puntero cruza el borde entre pantallas.
            if moved:
                title = (moved['x'] + moved['w'] // 2, moved['y'] - TITLEBAR // 2)
                drag(title, (640, 300))
                back = last('"window":"move"')
                checks['dragged_back_across'] = bool(back) and back['x'] < 1280
                # Y otra vez a la segunda, para maximizarla allí con doble clic.
                drag((640, 300 - TITLEBAR // 2 + 4), (1920, 300))
                there = last('"window":"move"')
                checks['dragged_to_second'] = bool(there) and there['x'] >= 1280
                if there:
                    s.click(there['x'] + there['w'] // 2, there['y'] - TITLEBAR // 2, times=2, pause=2)
                maxed = last('"window":"maximize"')
                checks['maximized_on_second'] = bool(maxed) and (maxed['x'], maxed['w']) == (1280, 1280)
                s.shot(DOCS / 'maximizada-en-la-segunda.png', head=1)

            # Super + P: duplicar. La segunda muestra lo mismo que la principal.
            s.move(640, 400)
            s.key('meta_l', 'p', pause=2)
            wait_layout(2, mirror=True)
            checks['super_p_mirrors'] = s.run("grep -q '^displays=mirror' ~/.config/cairn/desktop.conf")[0] == 0
            checks['island_says_mirror'] = s.run(f"grep -q 'Pantallas: Duplicar' {SHELL_LOG}")[0] == 0
            time.sleep(3)
            checks['mirror_matches'] = difference(capture(0), capture(1)) < 6
            s.shot(DOCS / 'duplicar-segunda.png', head=1)
            # La ventana maximizada en la segunda vuelve a la principal.
            rescued = last('"displays":"rescued"')
            checks['mirror_rescues_window'] = bool(rescued) and rescued['x'] < 1280

            # Otra vez a extender y, desde Ajustes, la otra pantalla a la izquierda.
            s.key('meta_l', 'p', pause=2)
            wait_layout(2, mirror=False)
            s.run("sed -i 's/^display_side=.*/display_side=left/' ~/.config/cairn/desktop.conf; "
                  "grep -q '^display_side=' ~/.config/cairn/desktop.conf || echo display_side=left >> ~/.config/cairn/desktop.conf")
            time.sleep(3)
            heads = layouts()[-1]['heads']
            second = next(h for h in heads if not h['primary'])
            checks['side_left'] = (second['x'], second['y']) == (-1280, 0)
            s.desktop_rect = (-1280, 0, 2560, 800)

            s.run('printf pantallas > $XDG_RUNTIME_DIR/cairn-settings.section; cairn-settings >/tmp/settings.log 2>&1 &')
            time.sleep(6)
            s.shot(DOCS / 'ajustes-pantallas.png')

            # Desenchufar: la ventana que estuviera en la segunda vuelve a la principal.
            s.key('meta_l', 'shift', 'left', pause=2)
            s.plug(1, (0, 0))
            heads = wait_layout(1)
            checks['unplugged'] = len(heads) == 1 and s.run(f'test "$(wc -l < {PUBLISHED})" -eq 1')[0] == 0
            checks['compositor_alive'] = s.run('grep -qx cairn-composito /proc/[0-9]*/comm')[0] == 0
            s.desktop_rect = (0, 0, 1280, 800)
            s.shot(DOCS / 'desenchufada.png')
        except Exception as e:  # noqa: BLE001 - se informa con lo ya comprobado
            error = e
            checks['finished'] = False
        log = s.run(f"grep -E 'displays|drm|panic|error' {LOG} | tail -60")[1] if s.process.poll() is None else ''
        (DOCS / 'compositor.log').write_text(log)
        (DOCS / 'testbed.log').write_text(s.transcript[-8000:])
    passed = bool(checks) and all(checks.values())
    (DOCS / 'testbed.json').write_text(json.dumps({'passed': passed, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit(f'Falló: {error or [k for k, v in checks.items() if not v]}')
    print('Varias pantallas: correcto.')


if __name__ == '__main__':
    main()
