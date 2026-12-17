#!/usr/bin/env python3
"""Steam de Flathub con `cairn` en la máquina de prueba, con internet.

Steam solo habla X11 y dibuja su ventana con OpenGL (GLX). Instala el .deb
oficial de Valve como lo haría una persona y comprueba que `cairn` pone en su
lugar la versión de Flathub, que el servidor X11 que `cairn` le da a las apps
trae GLX, que
pasa el punto donde antes moría («GLX is not present») y que se descarga solo
su cliente. Guarda la salida en docs/steam/."""
import base64
import json
from pathlib import Path
import time
import urllib.request

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/steam'
SYSROOT = ROOT / 'sysroot'
WORK = ROOT / 'build/graphics/testbed'
DEB = WORK / 'steam.deb'
DEB_URL = 'https://cdn.fastly.steamstatic.com/client/installer/steam.deb'
FILES = {'/usr/bin/cairn': SYSROOT / 'usr/bin/cairn', '/usr/libexec/cairn-tests/steam.deb': DEB}
APP = 'com.valvesoftware.Steam'
LOG = '/tmp/steam.log'
# Pide al servidor X11 la extensión GLX desde dentro del encierro de Steam.
PROBE = '''import ctypes, os
x = ctypes.CDLL("libX11.so.6"); x.XOpenDisplay.restype = ctypes.c_void_p
d = x.XOpenDisplay(os.environ["DISPLAY"].encode()); n = ctypes.c_int()
print("GLX", x.XQueryExtension(ctypes.c_void_p(d), b"GLX", ctypes.byref(n), ctypes.byref(n), ctypes.byref(n)))
'''


def main():
    checks, facts = {}, {}
    DOCS.mkdir(parents=True, exist_ok=True)
    WORK.mkdir(parents=True, exist_ok=True)
    if not DEB.exists():
        urllib.request.urlretrieve(DEB_URL, DEB)
    with Session('steam', FILES, ram='6144') as s:
        try:
            s.wait('test -f /run/network.ready', 60, 'red')
            s.send('sudo -v; echo AUTH_"DONE"')
            if b'DONE' not in s.expect(r'[Cc]ontraseña|[Pp]assword|AUTH_DONE', 30).group(0):
                s.send(s.password)
                s.expect('AUTH_DONE', 30)
            code, out = s.run('cp /usr/libexec/cairn-tests/steam.deb /tmp/ && cairn install /tmp/steam.deb > /tmp/deb.log 2>&1', 2400)
            facts['deb_install'] = s.run('head -n 3 /tmp/deb.log; tail -n 1 /tmp/deb.log')[1].strip()
            checks['deb_goes_to_flathub'] = code == 0 and s.run("grep -q '^Steam se instala desde Flathub' /tmp/deb.log")[0] == 0
            checks['installed'] = s.run(f'flatpak list --app --columns=application | grep -qx {APP}')[0] == 0
            checks['no_deb_copy'] = s.run('! cairn list | grep -q steam-launcher')[0] == 0
            checks['name_goes_to_flathub'] = s.run(f'cairn install steam 2>&1 | tail -2; flatpak list --app | grep -c {APP} | grep -qx 1', 600)[0] == 0
            s.desktop()
            s.run(f"echo {base64.b64encode(PROBE.encode()).decode()} | base64 -d > /tmp/glx.py")
            code, out = s.run(f'cairn run --filesystem=/tmp --command=python3 {APP} /tmp/glx.py 2>&1 | tail -1', 180)
            facts['glx_probe'] = out.strip().splitlines()[-1] if out.strip() else ''
            checks['x11_has_glx'] = 'GLX 1' in out
            s.run(f'cairn run {APP} > {LOG} 2>&1 &')
            for _ in range(80):
                time.sleep(15)
                if s.run(f'grep -q -E "GLX is not present|Fatal assert|steamwebhelper.*started|BuildCompleteAppOverviewChange" {LOG}')[0] == 0:
                    break
            time.sleep(20)
            s.shot(DOCS / 'steam.png')
            _, tail = s.run(f'tail -n 40 {LOG}')
            facts['log_tail'] = tail[-3000:]
            checks['no_glx_error'] = s.run(f'! grep -q "GLX is not present" {LOG}')[0] == 0
            checks['no_fatal_assert'] = s.run(f'! grep -q "Fatal assert" {LOG}')[0] == 0
            checks['client_downloaded'] = s.run(
                f'test -f ~/.var/app/{APP}/.local/share/Steam/ubuntu12_32/steamui.so')[0] == 0
        finally:
            (DOCS / 'steam.log').write_text(s.transcript)
    result = {'passed': all(checks.values()), 'checks': checks, 'facts': facts}
    (DOCS / 'steam.json').write_text(json.dumps(result, indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(checks, indent=2))
    raise SystemExit(0 if result['passed'] else 1)


if __name__ == '__main__':
    main()
