#!/usr/bin/env python3
"""Actualiza CairnOS desde el propio sistema, contra el repositorio publicado.

Arranca la imagen del sistema con la red de la VM y la `mirrorlist` tal como
viene (la release `cairn-x86_64` de GitHub). Comprueba que pacman descarga y
verifica la base de datos firmada, que `cairn system` instala la versión
publicada de `cairn-desktop` cuando la imagen tiene una anterior, que una base
de datos alterada se rechaza y que todo se hace desde Ajustes → Privacidad:
mira solo si hay versión nueva, pide la contraseña en la propia ventana
(rechaza una equivocada), enseña el avance y al final recarga el escritorio
sin cerrar sesión: el shell es otro proceso y el compositor, con sus ventanas, sigue.

La imagen lleva `cairn` y `cairn-settings` recién compilados; la versión
publicada (más nueva) los trae también.
"""
import json
import os
from pathlib import Path
import re
import time

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/updates'
SYSROOT = ROOT / 'sysroot/usr/bin'
# Botón de la tarjeta de Actualizaciones (Ajustes → Privacidad), a 1280x800.
UPDATE_BUTTON = (948, 252)


def version(text):
    """Versión de pacman (AAAA.MM.DD.HHMM-N) sin los códigos de la terminal."""
    match = re.search(r'(\d{4}\.\d\d\.\d\d\.\d{4}-\d+)', text)
    return match.group(1) if match else ''


def live(files, checks, log):
    """Arrancada como la sesión live del USB (raíz en solo lectura con overlay en RAM): no se actualiza."""
    with Session('system-update-live', files=files, append='cairn.live=1') as s:
        def run(command, timeout=120):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out

        checks['live_session_booted'] = run('grep -q " / overlay " /proc/mounts')[0] == 0
        code, out = run('cairn system --check')
        checks['live_check_refuses'] = code != 0 and 'sesión live' in out
        code, out = run('cairn system')
        checks['live_update_refuses_without_password'] = code != 0 and 'sesión live' in out and 'ontraseña' not in out
        s.desktop()
        run('printf actualizaciones > $XDG_RUNTIME_DIR/cairn-settings.section; cairn-settings >/tmp/settings.log 2>&1 &')
        time.sleep(10)
        s.shot(DOCS / 'ajustes-sesion-live.png')
        checks['live_settings_says_so'] = '"@en-vivo"' in run('cat /tmp/settings.log')[1]


def image_client():
    """Como en un equipo ya instalado: actualiza con el `cairn` que trae la imagen,
    sin inyectar uno nuevo. Un paquete nuevo tiene que poder instalarse con el
    cliente viejo (por ejemplo, sin `--overwrite` para archivos que antes no
    eran de ningún paquete)."""
    checks, log = {}, []
    with Session('system-update-image-client') as s:
        def run(command, timeout=120):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out
        try:
            s.wait('test -f /run/network.ready', 60, 'red')
            before = version(run('pacman -Q cairn-desktop')[1])
            # Con CAIRN_TEST_MIRROR se prueba un repositorio local antes de publicarlo
            # (la firma se comprueba igual, con la misma clave).
            mirror = os.environ.get('CAIRN_TEST_MIRROR')
            prefix = f"printf 'Server = {mirror}\\n' > /etc/pacman.d/mirrorlist && " if mirror else ''
            s.send(f"sudo sh -c \"{prefix}/usr/bin/cairn __system-update --store\" > /tmp/update.log 2>&1; "
                   'echo CAIRN_UPDATE_"RC"=$?')
            match = s.expect(r'[Cc]ontraseña|[Pp]assword|CAIRN_UPDATE_RC=\d+', 30)
            if b'RC=' not in match.group(0):
                s.send(s.password)
                match = s.expect(r'CAIRN_UPDATE_RC=(\d+)', 900)
            checks['update_succeeded'] = match.group(0).endswith(b'=0')
            run('tail -n 30 /tmp/update.log')
            after = version(run('pacman -Q cairn-desktop')[1])
            published = version(run('pacman -Si cairn-desktop | grep -i "^Versi"')[1])
            checks['updated_to_published'] = bool(after) and after == published and after != before
            checks['session_is_link_to_program'] = run(
                'test "$(readlink /usr/bin/cairn-session)" = /usr/lib/cairn/cairn-session && '
                'head -c 4 /usr/lib/cairn/cairn-session | grep -q ELF')[0] == 0
            checks['login_is_link_to_program'] = run(
                'test "$(readlink /usr/bin/cairn-login)" = /usr/lib/cairn/cairn-login && '
                'cmp -s /usr/bin/cairn-login /usr/lib/cairn/cairn-login')[0] == 0
            checks['files_from_packages'] = run('pacman -Qk cairn-desktop cairn-kernel')[0] == 0
            log.append(f'Antes:\n{before}\nDespués:\n{after}\n')
        except Exception as e:  # noqa: BLE001
            checks['finished'] = False
            log.append(f'Error: {e}\n')
        log.append(s.transcript[-4000:])
    (DOCS / 'image-client-update.log').write_text('\n'.join(log))
    passed = bool(checks) and all(checks.values())
    (DOCS / 'image-client-update.json').write_text(json.dumps(
        {'passed': passed, 'mirror': os.environ.get('CAIRN_TEST_MIRROR', 'release cairn-x86_64 de GitHub'),
         'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit('Falló la actualización con el cliente de la imagen')
    print('Actualización con el cliente de la imagen: correcto.')


def main():
    checks = {}
    log = []
    error = None
    files = {f'/usr/bin/{n}': SYSROOT / n for n in ('cairn', 'cairn-settings')}
    with Session('system-update', files=files) as s:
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
            code, out = run('cairn system --check')
            checks['check_without_password_finds_new_version'] = code == 0 and published in out
            s.desktop()
            run('printf actualizaciones > $XDG_RUNTIME_DIR/cairn-settings.section; cairn-settings >/tmp/settings.log 2>&1 &')
            time.sleep(10)
            s.shot(DOCS / 'ajustes-version-nueva.png')
            settings = lambda: run('cat /tmp/settings.log')[1]
            checks['settings_checked_by_itself'] = 'Check' in settings()
            pids = lambda comm: run(f'grep -lx {comm} /proc/[0-9]*/comm')[1].split()  # comm: 15 letras como mucho
            shell_before, compositor_before = pids('cairn-shell'), pids('cairn-composito')
            s.click(*UPDATE_BUTTON, pause=4)
            s.shot(DOCS / 'ajustes-contrasena.png')
            checks['password_asked_in_settings'] = '"@clave"' in settings()
            s.type('equivocada')
            s.key('ret', pause=8)
            checks['wrong_password_asked_again'] = '"@clave-mal"' in settings()
            s.shot(DOCS / 'ajustes-contrasena-mal.png')
            for c in s.password:  # teclado español: «-» y «_» en la tecla de la barra
                keys = ('shift', c.lower()) if c.isupper() else ('slash',) if c == '-' else ('shift', 'slash') if c == '_' else (c,)
                s.key(*keys, pause=.15)
            s.key('ret', pause=.2)
            shot = False
            for _ in range(600):
                text = settings()
                if '@listo' in text or '"Err' in text:
                    break
                if not shot and '@paso descargar' in text:
                    s.shot(DOCS / 'ajustes-actualizando.png')
                    shot = True
                time.sleep(.5)
            time.sleep(3)
            s.shot(DOCS / 'ajustes-actualizado.png')
            text = settings()
            log.append('Registro de Ajustes:\n' + text)
            steps = re.findall(r'@paso (\w+)', text)
            checks['steps_reported'] = {'buscar', 'descargar', 'instalar'} <= set(steps)
            checks['finished_without_log_out'] = bool(re.search(r'@listo (escritorio|reiniciar)', text))
            checks['no_terminal_opened'] = run('cat /proc/[0-9]*/cmdline | tr "\\0" " " | grep -q "cairn-termina[l]"')[0] != 0
            now = version(run('pacman -Q cairn-desktop')[1])
            checks['updated_to_published'] = now == published
            checks['update_was_newer'] = bool(installed) and installed < published
            checks['files_from_package'] = run('pacman -Qk cairn-desktop')[0] == 0
            code, out = run('cairn system --check')
            checks['up_to_date_afterwards'] = code == 0 and 'al día' in out
            log.append(f'Versión de la imagen: {installed}; publicada: {published}; tras actualizar: {now}\n')
            time.sleep(3)
            checks['shell_reloaded'] = bool(shell_before) and bool(pids('cairn-shell')) and pids('cairn-shell') != shell_before
            checks['session_kept'] = bool(compositor_before) and pids('cairn-composito') == compositor_before
            checks['settings_still_open'] = bool(pids('cairn-settings'))
            s.shot(DOCS / 'escritorio-recargado.png')
        except Exception as e:  # noqa: BLE001 - se informa al final con lo ya comprobado
            error = e
            checks['finished'] = False
        log.append(s.transcript[-5000:])
    if error is None:
        try:
            live(files, checks, log)
        except Exception as e:  # noqa: BLE001
            error = e
            checks['live_finished'] = False
    (DOCS / 'system-update.log').write_text('\n'.join(log))
    passed = bool(checks) and all(checks.values())
    (DOCS / 'system-update.json').write_text(json.dumps({'passed': passed, 'mirror': 'release cairn-x86_64 de GitHub',
                                                         'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit(f'Falló: {error or [k for k, v in checks.items() if not v]}')
    print('Actualización desde el propio sistema: correcto.')


if __name__ == '__main__':
    import sys
    if sys.argv[1:] == ['--cliente-de-la-imagen']:
        image_client()
        raise SystemExit
    main()
