#!/usr/bin/env python3
"""Prueba anidada de desarrollo con un cliente EGL Wayland del anfitrión."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/graphics'


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    commands = [
        ['cargo', 'test', '-p', 'cairn-compositor'],
        ['cargo', 'build', '-p', 'cairn-compositor'],
    ]
    with (DOCS / 'nested-build.log').open('w') as log:
        for command in commands:
            log.write('$ ' + ' '.join(command) + '\n')
            log.flush()
            subprocess.run(command, cwd=ROOT, stdout=log, stderr=log, check=True)
    frames = DOCS / 'nested-frames.jsonl'
    frames.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(prefix='cairn-graphics-') as runtime:
        # Socket aislado; el backend se conecta a la sesión del anfitrión por ruta absoluta.
        host_runtime = os.environ.get('XDG_RUNTIME_DIR', '')
        env = {**os.environ, 'XDG_RUNTIME_DIR': runtime}
        if os.environ.get('WAYLAND_DISPLAY'):
            env['WAYLAND_DISPLAY'] = str(Path(host_runtime) / os.environ['WAYLAND_DISPLAY'])
        command = [str(ROOT / 'build/cargo/debug/cairn-compositor'), '--backend',
                   'winit', '--socket', 'cairn-validation', '--frame-log',
                   str(frames), '--log-every', '30']
        commands.append(command)
        with (DOCS / 'nested-session.log').open('w') as log:
            compositor = subprocess.Popen(command, env=env, stdout=log, stderr=log)
            client = None
            try:
                deadline = time.monotonic() + 15
                while not Path(runtime, 'cairn-validation').exists():
                    if compositor.poll() is not None or time.monotonic() > deadline:
                        raise RuntimeError('El compositor no abrió su socket; ver nested-session.log')
                    time.sleep(.1)
                client_env = {**env, 'WAYLAND_DISPLAY': 'cairn-validation', 'WAYLAND_DEBUG': '1'}
                with (DOCS / 'nested-client.log').open('w') as client_log:
                    commands.append(['es2gears_wayland'])
                    client = subprocess.Popen(commands[-1], env=client_env,
                                              stdout=client_log, stderr=client_log)
                    time.sleep(8)
                    alive = client.poll() is None and compositor.poll() is None
            finally:
                for process in (client, compositor):
                    if process is not None:
                        if process.poll() is None:
                            process.terminate()
                        try:
                            process.wait(timeout=5)
                        except subprocess.TimeoutExpired:
                            process.kill()
                            process.wait()
    trace = (DOCS / 'nested-client.log').read_text()
    checks = {
        'processes_alive_after_8s': alive,
        'xdg_toplevel': 'get_toplevel(' in trace,
        'buffer_attached': '.attach(wl_buffer' in trace,
        'frame_callback': '.done(' in trace and 'wl_callback' in trace,
        'buffer_released': '.release()' in trace,
        'metrics_recorded': frames.exists() and frames.stat().st_size > 0,
    }
    report = {'passed': all(checks.values()), 'scope': 'host-nested-development',
              'checks': checks, 'commands': commands,
              'unverified': ['keyboard', 'pointer', 'accelerated-renderer',
                             'drm-presentation', 'cairnos-image']}
    (DOCS / 'nested-validation.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report, indent=2))
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
