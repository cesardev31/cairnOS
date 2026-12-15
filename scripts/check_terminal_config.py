#!/usr/bin/env python3
"""Comprueba la configuración de la Terminal con los binarios del sysroot.

- `foot --check-config` valida /etc/xdg/foot/foot.ini y rechaza una opción inválida.
- zsh, en un pseudoterminal, carga /etc/zsh/zshrc y se comprueban el prompt,
  OSC 7, OSC 133, el título, la duración de órdenes largas y el completado.

Resultado en docs/apps/terminal-config.json.
"""
import json
import os
import pty
import pwd
import select
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SYSROOT = ROOT / 'sysroot'
LOADER = SYSROOT / 'usr/lib/ld-linux-x86-64.so.2'
FOOT_INI = ROOT / 'config/base/etc/xdg/foot/foot.ini'
ZSHRC = ROOT / 'config/base/etc/zsh/zshrc'
OUTPUT = ROOT / 'docs/apps/terminal-config.json'


def sysroot_command(binary, *args):
    return [str(LOADER), '--library-path', str(SYSROOT / 'usr/lib'), str(SYSROOT / binary), *args]


def foot_checks():
    good = subprocess.run(sysroot_command('usr/bin/foot', '--check-config', '-c', str(FOOT_INI)),
                          capture_output=True, text=True)
    with tempfile.NamedTemporaryFile('w', suffix='.ini') as bad:
        bad.write('[main]\nopcion-inexistente=1\n')
        bad.flush()
        invalid = subprocess.run(sysroot_command('usr/bin/foot', '--check-config', '-c', bad.name),
                                 capture_output=True, text=True)
    return {
        'foot_config_valid': good.returncode == 0 and not good.stderr.strip(),
        'foot_rejects_invalid_option': invalid.returncode != 0,
    }


class Pty:
    def __init__(self, env):
        functions = SYSROOT / 'usr/share/zsh'
        version = next(p for p in functions.iterdir() if p.name[0].isdigit()) / 'functions'
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            command = sysroot_command('usr/bin/zsh', '-f', '-i')
            os.execve(command[0], command, env)
        self.send(f'fpath=({version} {version}/*(N/)); source {ZSHRC}\n')
        self.read(3)

    def send(self, text):
        os.write(self.fd, text.encode())

    def read(self, seconds):
        out, end = b'', time.time() + seconds
        while time.time() < end:
            ready, _, _ = select.select([self.fd], [], [], .1)
            if ready:
                try:
                    out += os.read(self.fd, 65536)
                except OSError:
                    break
        return out

    def run(self, line, seconds=1.2):
        self.send(line + '\n')
        return self.read(seconds)

    def close(self):
        self.send('\x03exit\n')
        self.read(.5)
        os.kill(self.pid, 9)
        os.waitpid(self.pid, 0)
        os.close(self.fd)


def zsh_checks():
    home = Path(tempfile.mkdtemp(prefix='cairn-terminal-'))
    base = {'HOME': str(home), 'TERMINFO': str(SYSROOT / 'usr/share/terminfo'),
            'PATH': f'{SYSROOT}/usr/bin:/usr/bin', 'LANG': 'C.UTF-8', 'HOST': 'cairn', 'USER': 'cairn'}
    shell = Pty({**base, 'TERM': 'xterm-256color', 'WAYLAND_DISPLAY': 'cairn-0'})
    moved = shell.run(f'mkdir -p "{home}/a b"; cd "{home}/a b"')
    failed = shell.run('false')
    slow = shell.run('sleep 3.2', 4.5)
    shell.send('ech\t')
    completed = shell.read(1.5)
    shell.close()
    console = Pty({**base, 'TERM': 'vt100'})
    plain = console.run('true')
    console.close()
    encoded = f'\x1b]7;file://cairn{home}/a%20b\x1b\\'.encode()
    return {
        'osc7_cwd_percent_encoded': encoded in moved,
        'osc133_prompt_marks': b'\x1b]133;A\x1b\\' in moved and b'\x1b]133;C\x1b\\' in moved,
        'osc133_exit_status': b'\x1b]133;D;1\x1b\\' in failed and b'\x1b]133;D;0\x1b\\' in moved,
        'title_follows_command': b'\x1b]0;mkdir\x07' in moved,
        'title_shows_directory': b'\x1b]0;' in moved and b'/a b\x07' in moved,
        'prompt_red_after_error': b'\x1b[31m$' in failed,
        'prompt_muted_after_success': b'\x1b[90m$' in moved,
        'long_command_duration': b'3.2 s' in slow,
        'tab_completion': b'echo' in completed,
        # `%n` es el usuario real del proceso, no `USER`.
        'console_prompt_short': f'{pwd.getpwuid(os.getuid()).pw_name}$ '.encode() in plain
        and b'@cairn' not in plain,
    }


def main():
    checks = {**foot_checks(), **zsh_checks()}
    result = {
        'passed': all(checks.values()),
        'commands': [
            'foot --check-config -c config/base/etc/xdg/foot/foot.ini (sysroot)',
            'zsh -f -i + source config/base/etc/zsh/zshrc en un pseudoterminal (sysroot)',
        ],
        'checks': checks,
    }
    OUTPUT.write_text(json.dumps(result, indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(result, indent=2, ensure_ascii=False))
    raise SystemExit(0 if result['passed'] else 1)


if __name__ == '__main__':
    main()
