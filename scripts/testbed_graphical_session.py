#!/usr/bin/env python3
"""La sesión gráfica completa con `cairn-session`, sin scripts de sh.

Arranca un sistema instalado con `cairn-login` y `cairn-session` recién
compilados. Comprueba que:

- `cairn-login` abre la pantalla de inicio con `cairn-session --greeter`;
- al escribir la contraseña, la sesión (`cairn-session`, un ELF) abre el
  compositor, el shell, el bus y PipeWire con el idioma de la cuenta;
- `cairn-session --reload-shell` abre otro shell sin cerrar el compositor ni
  las ventanas;
- al cerrar el compositor (cerrar sesión) se cierran también el bus y PipeWire,
  y vuelve la pantalla de inicio.
"""
import json
from pathlib import Path
import time

from testbed_session import WORK, Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/session'
SYSROOT = ROOT / 'sysroot/usr/bin'


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    WORK.mkdir(parents=True, exist_ok=True)
    marker = WORK / 'installed'
    marker.write_text('')
    files = {'/etc/cairn/installed': marker,
             '/usr/bin/cairn-session': SYSROOT.parent / 'lib/cairn/cairn-session',
             '/usr/bin/cairn-login': SYSROOT / 'cairn-login',
             **{f'/usr/bin/{name}': SYSROOT / name for name in ('cairn-compositor', 'cairn-shell', 'cairn-greeter')}}
    checks, log, error = {}, [], None
    with Session('graphical-session', files, file_modes={'/etc/cairn/installed': 0o100644}, screen_console=True) as s:
        def run(command, timeout=60):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out

        def pids(name):
            """Procesos por nombre (comm, 15 letras como mucho), de cualquier cuenta."""
            return run(f'grep -lx {name[:15]} /proc/[0-9]*/comm 2>/dev/null | cut -d/ -f3 | sort -n')[1].split()

        def sudo(command, timeout=60):
            """Como root (la cuenta no ve los procesos de otras cuentas: /proc va con hidepid)."""
            s.count += 1
            tag = f'CAIRN_SUDO_{s.count}'
            s.send(f'sudo sh -c \'{command}\' > /tmp/{tag}.log 2>&1; echo {tag}_"RC"=$?')
            match = s.expect(rf'[Cc]ontraseña|[Pp]assword|{tag}_RC=\d+', 30)
            if b'RC=' not in match.group(0):
                s.send(s.password)
                s.expect(rf'{tag}_RC=(\d+)', timeout)
            return run(f'cat /tmp/{tag}.log')[1]

        def greeter(seen, timeout=90):
            """Espera un CAIRN_GREETER_READY nuevo en la consola (los anteriores: `seen`)."""
            end = time.monotonic() + timeout
            while time.monotonic() < end:
                if s.transcript.count('CAIRN_GREETER_READY') > seen:
                    return True
                run('sleep 1')
            return False

        try:
            checks['greeter_shown'] = greeter(0)
            time.sleep(4)
            s.shot(DOCS / 'pantalla-de-inicio.png')
            greeters = sudo('for p in /proc/[0-9]*; do test "$(stat -c %u $p)" = 960 || continue; '
                            'printf "%s " "$(readlink $p/exe)"; tr "\\0" " " < $p/cmdline; echo; done')
            log.append('Procesos de la pantalla de inicio:\n' + greeters)
            checks['greeter_by_cairn_session'] = '/usr/bin/cairn-session /usr/bin/cairn-session --greeter' in greeters
            checks['no_shell_script_for_greeter'] = 'cairn-greeter-session' not in greeters and '/bin/sh' not in greeters and '/usr/bin/zsh' not in greeters
            for c in s.password:  # teclado español: «-» y «_» en la tecla de la barra
                keys = ('shift', c.lower()) if c.isupper() else ('slash',) if c == '-' else ('shift', 'slash') if c == '_' else (c,)
                s.key(*keys, pause=.12)
            s.key('ret', pause=2)
            end = time.monotonic() + 90
            while run('grep -q mapped ~/.local/state/cairn/shell.log 2>/dev/null')[0] != 0 and time.monotonic() < end:
                time.sleep(1)
            time.sleep(3)
            s.shot(DOCS / 'escritorio.png')
            mine = [p for p in pids('cairn-session') if run(f'test -O /proc/{p}/exe 2>/dev/null || stat -c %u /proc/{p} | grep -qx 1000')[0] == 0]
            session = mine[0] if mine else ''
            checks['desktop_opened_after_password'] = bool(pids('cairn-shell')) and bool(session)
            checks['session_is_elf_not_script'] = session != '' and run(f'readlink /proc/{session}/exe')[1].strip() == '/usr/bin/cairn-session'
            shell = (pids('cairn-shell') or [''])[0]
            env = run(f'tr "\\0" "\\n" < /proc/{shell}/environ')[1] if shell else ''
            checks['session_environment'] = all(v in env for v in ('XDG_CURRENT_DESKTOP=Cairn', 'LANG=es_CO.UTF-8', 'LC_TIME=es_CO.UTF-8',
                                                                     'FLATPAK_BINARY=/usr/bin/cairn', 'WAYLAND_DISPLAY=cairn-0'))
            checks['bus_and_sound_started'] = all(pids(n) for n in ('dbus-daemon', 'pipewire', 'wireplumber'))
            checks['control_socket'] = run('test -S /run/user/1000/cairn-session.sock')[0] == 0
            # Una ventana abierta antes de recargar sigue abierta después.
            run('WAYLAND_DISPLAY=cairn-0 XDG_RUNTIME_DIR=/run/user/1000 cairn-settings >/dev/null 2>&1 &')
            time.sleep(6)
            compositor = pids('cairn-compositor')
            settings = pids('cairn-settings')
            code, _ = run('cairn-session --reload-shell')
            time.sleep(4)
            checks['reload_shell_answers'] = code == 0
            checks['shell_reloaded'] = bool(shell) and bool(pids('cairn-shell')) and pids('cairn-shell') != [shell]
            checks['compositor_and_windows_kept'] = bool(compositor) and pids('cairn-compositor') == compositor and pids('cairn-settings') == settings and bool(settings)
            s.shot(DOCS / 'escritorio-tras-recargar.png')
            # Cerrar sesión: terminar el compositor de la cuenta, como hace el menú.
            user_compositor = [p for p in pids('cairn-compositor') if run(f'stat -c %u /proc/{p}')[1].strip() == '1000']
            run(f'kill {user_compositor[0]}' if user_compositor else 'false')
            time.sleep(6)
            checks['session_closed'] = session != '' and run(f'test -d /proc/{session}')[0] != 0
            checks['helpers_closed'] = not any(run(f'stat -c %u /proc/{p} 2>/dev/null')[1].strip() == '1000'
                                               for n in ('dbus-daemon', 'pipewire', 'wireplumber', 'cairn-shell') for p in pids(n))
            checks['socket_removed'] = run('test -e /run/user/1000/cairn-session.sock')[0] != 0
            checks['greeter_back'] = greeter(1, 60)
            time.sleep(3)
            s.shot(DOCS / 'pantalla-de-inicio-otra-vez.png')
        except Exception as e:  # noqa: BLE001 - se informa al final con lo ya comprobado
            error = e
            checks['finished'] = False
        log.append(s.transcript[-6000:].replace(s.password, '[REDACTED]'))
    (DOCS / 'session.log').write_text('\n'.join(log))
    passed = bool(checks) and all(checks.values())
    (DOCS / 'session.json').write_text(json.dumps({'passed': passed, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit(f'Falló: {error or [k for k, v in checks.items() if not v]}')
    print('Sesión gráfica con cairn-session: correcto.')


if __name__ == '__main__':
    main()
