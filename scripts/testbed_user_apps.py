#!/usr/bin/env python3
"""Copiar y pegar en la Terminal, y una app gráfica instalada con `cairn`.

Maneja el escritorio con ratón y teclado: selecciona texto, lo copia y lo pega;
comprueba que Ctrl+C sin selección sigue interrumpiendo; instala Ghostty desde
internet, lo busca en Aplicaciones, lo abre con un clic y espera su ventana."""
import argparse
import json
from pathlib import Path
import time

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/programs'
CONFIG = ROOT / 'config/base'
SYSROOT = ROOT / 'sysroot'
FILES = {f'/usr/bin/{name}': SYSROOT / 'usr/bin' / name
         for name in ('cairn-compositor', 'cairn-shell', 'cairn-terminal', 'cairn-settings', 'cairn', 'foot')}
FILES |= {f'/{p}': CONFIG / p for p in ('etc/xdg/foot/foot.ini', 'etc/zsh/zshrc')}
FILES['/usr/bin/cairn-session'] = CONFIG.parent.parent / 'sysroot/usr/lib/cairn/cairn-session'
MODES = {'/etc/xdg/foot/foot.ini': 0o100644, '/etc/zsh/zshrc': 0o100644}
SHELL_LOG = '~/.local/state/cairn/shell.log'


def drag(s, start, end):
    """Selecciona texto arrastrando con el botón izquierdo."""
    from testbed_graphics import qmp_call

    def button(down):
        qmp_call(s.stream, 'input-send-event', {'events': [{'type': 'btn', 'data': {'down': down, 'button': 'left'}}]})
        time.sleep(.2)
    s.move(*start)
    button(True)
    for i in range(1, 6):
        s.move(start[0] + (end[0] - start[0]) * i / 5, start[1] + (end[1] - start[1]) * i / 5)
    button(False)
    time.sleep(.5)


def click_right(s):
    from testbed_graphics import qmp_call
    for down in (True, False):
        qmp_call(s.stream, 'input-send-event', {'events': [{'type': 'btn', 'data': {'down': down, 'button': 'right'}}]})
        time.sleep(.1)
    time.sleep(.5)


def install_app(s, checks, shot):
    s.wait('test -f /run/network.ready', 60, 'red')
    s.send('sudo -v; echo AUTH_"OK"')
    s.expect('contrase')
    s.send(s.password)
    s.expect('AUTH_OK')
    code, out = s.run('cairn install ghostty', 900)
    checks['installed'] = code == 0 and 'Ábrelo desde Aplicaciones' in out
    checks['drivers'] = s.run('test -e /nix/graphics/lib/libEGL_mesa.so.0')[0] == 0
    # Una instalación anterior, sin controladores: volver a pedirla la repara.
    s.run('sudo rm /nix/graphics /etc/glvnd/egl_vendor.d/50_nixpkgs_mesa.json')
    checks['repaired'] = (s.run('cairn install ghostty', 300)[0] == 0
                          and s.run('test -e /nix/graphics/lib/libEGL_mesa.so.0')[0] == 0)
    s.run(f'echo "--- lanzador" >> {SHELL_LOG}')
    launcher(s)
    s.type('ghostty')
    time.sleep(2)
    shot('ghostty-aplicaciones')
    s.key('ret')
    s.wait(f'grep -q \'"dock-state","app":"com.mitchellh.ghostty","running":true\' {SHELL_LOG}', 40, 'ventana de Ghostty')
    time.sleep(5)
    shot('ghostty-abierto')
    checks['opened'] = s.run('cat /proc/[0-9]*/comm | grep -q ghostty')[0] == 0
    checks['no_gl_error'] = s.run(f'grep -q "no EGL driver\\|failed to initialize surface" {SHELL_LOG}')[0] != 0
    s.run('kill $(grep -l ghostty /proc/[0-9]*/comm | cut -d/ -f3)')
    code, _ = s.run('cairn desinstalar ghostty && cairn clean', 120)
    checks['cleaned'] = code == 0 and s.run('test -z "$(ls /nix/store)" && ! test -e /etc/glvnd/egl_vendor.d/50_nixpkgs_mesa.json')[0] == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--terminal', action='store_true', help='solo copiar y pegar')
    only_terminal = parser.parse_args().terminal
    checks = {}
    DOCS.mkdir(parents=True, exist_ok=True)
    with Session('user-apps', FILES, file_modes=MODES, ram='4096') as s:
        def shot(name):
            s.shot(DOCS / f'{name}.png')
        try:
            s.desktop()
            s.run('printf "touch /tmp/pegado\\n" > /tmp/orden.txt')
            s.run('cairn-terminal sh -c "cat /tmp/orden.txt; exec zsh" >/tmp/terminal.log 2>&1 &')
            time.sleep(5)
            shot('terminal-copiar')
            # Primera línea del texto, en la primera ventana de la sesión.
            drag(s, (95, 181), (95 + 8 * 18, 181))
            shot('terminal-seleccion')
            s.key('ctrl', 'c')
            s.key('ctrl', 'v')
            s.key('ret')
            time.sleep(1)
            shot('terminal-pegado')
            checks['copy_paste'] = s.run('test -e /tmp/pegado')[0] == 0
            # Solo con el ratón: menú del clic derecho, Copiar y después Pegar.
            s.run('rm -f /tmp/pegado')
            drag(s, (95, 181), (95 + 8 * 18, 181))
            for row, name in ((0, 'copiar'), (1, 'pegar')):
                s.move(400, 300)
                click_right(s)
                time.sleep(1.5)
                shot(f'terminal-menu-{name}')
                s.click(440, 300 + 6 + 17 + 34 * row, pause=2)
            s.key('ret')
            time.sleep(1)
            checks['mouse'] = (s.run('test -e /tmp/pegado')[0] == 0
                               and s.run(f'grep -c \'"terminal-action".*"done":true\' {SHELL_LOG} | grep -qx 2')[0] == 0)
            # El atajo clásico de las terminales también vale.
            s.run('rm -f /tmp/pegado')
            drag(s, (95, 181), (95 + 8 * 18, 181))
            s.key('ctrl', 'shift', 'c')
            s.key('ctrl', 'shift', 'v')
            s.key('ret')
            time.sleep(1)
            checks['shift_keys'] = s.run('test -e /tmp/pegado')[0] == 0
            s.type('sleep 500\n')
            time.sleep(1)
            running = s.run('cat /proc/[0-9]*/comm | grep -qx sleep')[0] == 0
            s.key('ctrl', 'c')
            time.sleep(1)
            checks['interrupt'] = running and s.run('cat /proc/[0-9]*/comm | grep -qx sleep')[0] != 0
            s.run('killall foot 2>/dev/null || kill $(grep -lx foot /proc/[0-9]*/comm | cut -d/ -f3)')

            if not only_terminal:
                install_app(s, checks, shot)
        finally:
            if s.process.poll() is None:
                s.run(f'tail -n 40 {SHELL_LOG}; cat /tmp/terminal.log')
            (DOCS / 'user-apps.log').write_text(s.transcript)
    expected = ['copy_paste', 'mouse', 'shift_keys', 'interrupt']
    if not only_terminal:
        expected += ['installed', 'drivers', 'repaired', 'opened', 'no_gl_error', 'cleaned']
    passed = all(checks.get(name) for name in expected)
    (DOCS / 'user-apps.json').write_text(json.dumps({'passed': passed, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit('Falló la prueba de apps del usuario')


def launcher(s):
    # Último icono del dock: Aplicaciones.
    s.click(812, 756, pause=2)


if __name__ == '__main__':
    main()
