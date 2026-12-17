#!/usr/bin/env python3
"""Actualiza CairnOS desde el propio sistema, contra el repositorio publicado.

Arranca la imagen del sistema con la red de la VM y la `mirrorlist` tal como
viene (la release `cairn-x86_64` de GitHub). Comprueba que pacman descarga y
verifica la base de datos firmada, que `cairn system` instala la versión
publicada de `cairn-desktop` cuando la imagen tiene una anterior, que una base
de datos alterada se rechaza y que el botón «Actualizar» de Ajustes abre la
Terminal con `cairn system`.
"""
import json
from pathlib import Path
import re
import time

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/updates'
# Botón «Actualizar» de Ajustes → Privacidad y seguridad, a 1280x800.
UPDATE_BUTTON = (948, 252)


def version(text):
    """Versión de pacman (AAAA.MM.DD.HHMM-N) sin los códigos de la terminal."""
    match = re.search(r'(\d{4}\.\d\d\.\d\d\.\d{4}-\d+)', text)
    return match.group(1) if match else ''


def main():
    checks = {}
    log = []
    error = None
    with Session('system-update') as s:
        def run(command, timeout=120):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out

        def sudo(command, timeout=300):
            s.count += 1
            tag = f'CAIRN_SUDO_{s.count}'
            s.send(f'sudo sh -c \'{command}\' > /tmp/{tag}.log 2>&1; echo {tag}_"RC"=$?')
            match = s.expect(rf'[Cc]ontraseña|[Pp]assword|{tag}_RC=\d+', 30)
            if b'RC=' not in match.group(0):
                s.send(s.password)
                match = s.expect(rf'{tag}_RC=(\d+)', timeout)
            out = run(f'cat /tmp/{tag}.log')[1]
            code = int(re.search(rb'RC=(\d+)', match.group(0)).group(1))
            log.append(f'# sudo {command} → {code}\n')
            return code, out

        try:
            s.wait('test -f /run/network.ready', 60, 'red')
            installed = version(run('pacman -Q cairn-desktop')[1])
            checks['image_has_desktop_package'] = bool(installed)
            code, out = sudo('pacman -Sy')
            checks['signed_database_downloaded'] = code == 0
            published = version(run('pacman -Si cairn-desktop | grep -i "^Versi"')[1])
            checks['published_version_listed'] = bool(published)
            # Una base de datos alterada no pasa la firma.
            code, _ = sudo('cp /var/lib/pacman/sync/cairn.db /tmp/db && printf x >> /var/lib/pacman/sync/cairn.db && '
                           'pacman -Si cairn-desktop >/dev/null 2>&1; rc=$?; cp /tmp/db /var/lib/pacman/sync/cairn.db; '
                           'pacman -Ss cairn-desktop >/dev/null 2>&1 || exit 9; exit $rc')
            checks['tampered_database_rejected'] = code != 0 and code != 9
            s.send('cairn system')
            match = s.expect(r'[Cc]ontraseña|[Pp]assword|está al día|no se completó', 60)
            if re.search(rb'[Cc]ontrase|[Pp]assword', match.group(0)):
                s.send(s.password)
                s.expect(r'está al día|no se completó', 600)
            now = version(run('pacman -Q cairn-desktop')[1])
            checks['updated_to_published'] = now == published
            checks['update_was_newer'] = bool(installed) and installed < published
            checks['files_from_package'] = run('pacman -Qk cairn-desktop')[0] == 0
            log.append(f'Versión de la imagen: {installed}; publicada: {published}; tras actualizar: {now}\n')
            s.desktop()
            run('printf privacidad > $XDG_RUNTIME_DIR/cairn-settings.section; cairn-settings >/tmp/settings.log 2>&1 &')
            time.sleep(8)
            s.shot(DOCS / 'ajustes-actualizar.png')
            if UPDATE_BUTTON != (0, 0):
                s.click(*UPDATE_BUTTON, pause=6)
                s.shot(DOCS / 'terminal-actualizar.png')
                checks['button_opens_terminal'] = run('cat /proc/[0-9]*/cmdline | tr "\\0" " " | grep -q "cairn syste[m]"')[0] == 0
        except Exception as e:  # noqa: BLE001 - se informa al final con lo ya comprobado
            error = e
            checks['finished'] = False
        log.append(s.transcript[-5000:])
    (DOCS / 'system-update.log').write_text('\n'.join(log))
    passed = bool(checks) and all(checks.values())
    (DOCS / 'system-update.json').write_text(json.dumps({'passed': passed, 'mirror': 'release cairn-x86_64 de GitHub',
                                                         'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit(f'Falló: {error or [k for k, v in checks.items() if not v]}')
    print('Actualización desde el propio sistema: correcto.')


if __name__ == '__main__':
    main()
