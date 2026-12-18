#!/usr/bin/env python3
"""Actualización de un equipo instalado con lo publicado a lo recién construido.

Reproduce un equipo que ya tiene CairnOS: la imagen baja a los paquetes de la
release `cairn-x86_64` (sin `cairn-bluetooth`, con el usuario `messagebus` y
`/var/run` como estaban antes) y después se actualiza con el `cairn` que trae
ese paquete viejo contra el repositorio local, servido por HTTP desde el
anfitrión. Es el camino de Ajustes → Actualizaciones → Actualizar.

Comprueba que llega `cairn-bluetooth` como dependencia nueva, que su guion deja
listo el sistema (usuario del bus, `/var/run`, `/var/lib/bluetooth`), que
`cairn-desktop` y `cairn-kernel` quedan en la versión nueva y que se pide
reiniciar por el núcleo.
"""
import functools
import http.server
import json
import re
import threading
from pathlib import Path

from package_repo import REPO
from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/updates'
PUBLISHED = 'https://github.com/cesardev31/cairnOS/releases/download/cairn-x86_64'


def version(text):
    """Versión de `pacman -Q` sin los códigos de la terminal."""
    match = re.search(r'cairn-[a-z0-9-]+ ([0-9][^\s\x1b]*-\d+)', text)
    return match.group(1) if match else ''


def serve():
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(REPO))
    handler.log_message = lambda *_: None
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def main():
    checks, log = {}, []
    server = serve()
    # La red de usuario de QEMU lleva 10.0.2.2 al anfitrión.
    mirror = f'http://10.0.2.2:{server.server_address[1]}'
    with Session('update-from-published', ram='4096') as s:
        def run(command, timeout=120):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out

        def sudo(command, timeout=900):
            s.count += 1
            tag = f'CAIRN_SUDO_{s.count}'
            s.send(f'sudo sh -c \'{command}\' > /tmp/{tag}.log 2>&1; echo {tag}_"RC"=$?')
            match = s.expect(rf'[Cc]ontraseña|[Pp]assword|{tag}_RC=\d+', 30)
            if b'RC=' not in match.group(0):
                s.send(s.password)
                match = s.expect(rf'{tag}_RC=(\d+)', timeout)
            out = run(f'tail -n 40 /tmp/{tag}.log')[1]
            code = int(re.search(rb'RC=(\d+)', match.group(0)).group(1))
            log.append(f'# sudo {command} → {code}\n')
            return code, out

        try:
            s.wait('test -f /run/network.ready', 60, 'red')
            new = {name: version(run(f'pacman -Q {name}')[1]) for name in ('cairn-desktop', 'cairn-kernel')}
            # Como un equipo instalado antes de Bluetooth.
            code, _ = sudo(f"printf \"Server = {PUBLISHED}\\n\" > /etc/pacman.d/mirrorlist && "
                           'pacman -Rdd --noconfirm cairn-bluetooth && pacman -Syuu --noconfirm; '
                           "sed -i \"/^messagebus:/d\" /etc/passwd /etc/group; rm -f /var/run && mkdir -p /var/run")
            old = {name: version(run(f'pacman -Q {name}')[1]) for name in ('cairn-desktop', 'cairn-kernel')}
            checks['back_to_published'] = code == 0 and all(old[n] and old[n] != new[n] for n in new)
            checks['old_has_no_bluetooth'] = run('pacman -Q cairn-bluetooth')[0] != 0 and run('test -d /var/run -a ! -L /var/run')[0] == 0
            # Actualizar con el cliente viejo, como el botón de Ajustes.
            code, out = sudo(f"printf \"Server = {mirror}\\n\" > /etc/pacman.d/mirrorlist && /usr/bin/cairn __system-update --store")
            checks['update_succeeded'] = code == 0
            checks['asks_to_restart'] = '@listo reiniciar' in out
            got = {name: version(run(f'pacman -Q {name}')[1]) for name in ('cairn-desktop', 'cairn-kernel')}
            checks['desktop_and_kernel_updated'] = got == new
            checks['bluetooth_installed'] = run('pacman -Q cairn-bluetooth && test -x /usr/lib/bluetooth/bluetoothd')[0] == 0
            checks['bluetooth_firmware'] = run('ls /usr/lib/firmware/intel/ | grep -q "^ibt-"')[0] == 0
            checks['bus_user_added'] = run('grep -q "^messagebus:x:81:81:" /etc/passwd && grep -q "^messagebus:x:81:" /etc/group')[0] == 0
            checks['var_run_is_link'] = run('test "$(readlink /var/run)" = ../run')[0] == 0
            checks['bluetooth_state_dir'] = run('test "$(stat -c %a /var/lib/bluetooth)" = 700')[0] == 0
            checks['new_client_has_watch'] = run('grep -q -- "--watch" /usr/bin/cairn')[0] == 0
            checks['files_from_packages'] = run('pacman -Qk cairn-desktop cairn-bluetooth cairn-kernel')[0] == 0
            log.append(f'Nuevo: {new}\nPublicado: {old}\nTras actualizar: {got}\n')
        except Exception as e:  # noqa: BLE001 - se informa con lo ya comprobado
            checks['finished'] = False
            log.append(f'Error: {e}\n')
        log.append(s.transcript[-6000:])
    server.shutdown()
    (DOCS / 'update-from-published.log').write_text('\n'.join(log))
    passed = bool(checks) and all(checks.values())
    (DOCS / 'update-from-published.json').write_text(json.dumps({'passed': passed, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit('Falló la actualización desde lo publicado')
    print('Actualización desde lo publicado: correcto.')


if __name__ == '__main__':
    main()
