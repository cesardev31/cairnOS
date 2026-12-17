#!/usr/bin/env python3
"""Apps de Flathub con `cairn` y la tienda, en la máquina de prueba y con internet.

Abre la tienda, espera el catálogo completo, busca la calculadora de GNOME, la
instala con el ratón y la abre. Después instala por terminal un juego que solo
habla X11, comprueba que abre su ventana y quita las dos apps con sus bibliotecas."""
import json
from pathlib import Path
import time

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/flatpak'
CONFIG = ROOT / 'config/base'
SYSROOT = ROOT / 'sysroot'
FILES = {f'/usr/bin/{name}': SYSROOT / 'usr/bin' / name for name in ('cairn', 'cairn-store', 'cairn-shell', 'cairn-compositor')}
FILES['/usr/bin/cairn-session'] = CONFIG.parent.parent / 'sysroot/usr/lib/cairn/cairn-session'
SHELL_LOG = '~/.local/state/cairn/shell.log'
APP = 'org.gnome.Calculator'
X11_APP = 'com.github.ryanakca.slingshot'
USER_DIR = '~/.local/share/flatpak'
# «Instalar» de la primera tarjeta, con la tienda como primera ventana de la sesión.
INSTALL_BUTTON = (649, 310)


def window(s, app, timeout=90):
    s.wait(f'grep -q \'"dock-state","app":"{app}","running":true\' {SHELL_LOG}', timeout, f'ventana de {app}')
    time.sleep(6)


def main():
    checks, facts = {}, {}
    DOCS.mkdir(parents=True, exist_ok=True)
    with Session('flathub', FILES, ram='6144') as s:
        try:
            s.wait('test -f /run/network.ready', 60, 'red')
            checks['versions'] = s.run('flatpak --version && ostree --version | head -1')[0] == 0
            s.desktop()
            s.run('export LANG=es_CO.UTF-8; cairn-store >/tmp/store.log 2>&1 &')
            s.wait(f'test -s {USER_DIR}/appstream/flathub/x86_64/active/appstream.xml', 240, 'índice de Flathub')
            time.sleep(8)
            s.shot(DOCS / 'tienda.png')
            code, out = s.run(f"cairn __flathub | tr '}}' '\\n' | grep -c '\"id\"'", 60)
            facts['catalog_apps'] = int(out.strip().splitlines()[-1])
            checks['whole_catalog'] = facts['catalog_apps'] > 3000
            checks['search'] = s.run("cairn search calculator | grep -q 'org.gnome.Calculator.*Flathub'", 120)[0] == 0
            checks['terminal_programs_stay'] = s.run("cairn search ripgrep | grep -q '^ripgrep '", 180)[0] == 0

            # Como una persona: escribe y pulsa «Instalar» en la primera coincidencia.
            s.type('calculadora')
            time.sleep(4)
            s.shot(DOCS / 'tienda-busqueda.png')
            s.click(*INSTALL_BUTTON, pause=12)
            s.shot(DOCS / 'tienda-instalando.png')
            s.wait(f'test -e {USER_DIR}/app/{APP}/current', 1500, 'instalación desde la tienda')
            time.sleep(6)
            s.shot(DOCS / 'tienda-instalada.png')
            checks['installed_from_store'] = s.run(f"cairn list | grep -q '{APP} .*Flathub'")[0] == 0
            checks['opens_through_cairn'] = s.run(f'grep -q "^Exec=/usr/bin/cairn run " {USER_DIR}/exports/share/applications/{APP}.desktop')[0] == 0
            s.run('pkill cairn-store 2>/dev/null || kill $(grep -lx cairn-store /proc/[0-9]*/comm | cut -d/ -f3)')
            s.run(f'echo "--- app" >> {SHELL_LOG}; cairn run calculator >/tmp/app.log 2>&1 &')
            window(s, APP)
            s.shot(DOCS / 'app-abierta.png')
            checks['app_opens'] = s.run('cat /tmp/app.log; flatpak ps --columns=application | grep -q ' + APP)[0] == 0
            s.run(f'flatpak kill {APP}')

            # La compatibilidad con X11 va al almacén de root: pide la contraseña.
            s.send('sudo -v; echo AUTH_"OK"')
            s.expect('contrase')
            s.send(s.password)
            s.expect('AUTH_OK')
            code, out = s.run(f'cairn install {X11_APP}', 1500)
            checks['x11_installed'] = code == 0
            s.run(f'cairn run {X11_APP} >/tmp/x11.log 2>&1 &')
            time.sleep(25)
            s.shot(DOCS / 'x11-abierta.png')
            checks['x11_opens'] = s.run(f'cat /tmp/x11.log; flatpak ps --columns=application | grep -q {X11_APP}')[0] == 0
            s.run(f'flatpak kill {X11_APP}')
            time.sleep(3)
            checks['x11_server_ends'] = s.run('cat /proc/[0-9]*/comm | grep -q xwayland-satel')[0] != 0

            checks['unknown_rejected'] = s.run('cairn install org.cairnos.NoExiste', 60)[0] != 0
            checks['update'] = s.run('cairn update', 600)[0] == 0
            facts['disk_mib'] = int(s.run(f'du -sm {USER_DIR} | cut -f1', 120)[1].split()[-1])
            checks['removed'] = s.run(f'cairn remove calculator {X11_APP} --datos && cairn clean', 600)[0] == 0
            checks['nothing_left'] = s.run(f'test -z "$(ls {USER_DIR}/app 2>/dev/null)" && test -z "$(ls {USER_DIR}/runtime 2>/dev/null)"')[0] == 0
        finally:
            if s.process.poll() is None:
                s.run(f'tail -n 30 {SHELL_LOG}; cat /tmp/store.log')
            (DOCS / 'testbed.log').write_text(s.transcript)
            (DOCS / 'testbed.json').write_text(json.dumps({'passed': bool(checks) and all(checks.values()), 'checks': checks, 'facts': facts}, indent=2) + '\n')
    print(json.dumps({'checks': checks, 'facts': facts}, indent=2))
    if not all(checks.values()):
        raise SystemExit('Falló la prueba de Flathub')


if __name__ == '__main__':
    main()
