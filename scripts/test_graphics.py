#!/usr/bin/env python3
"""Prueba anidada de desarrollo con un cliente EGL Wayland del anfitrión."""
import argparse
import re
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/graphics'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--input', action='store_true', help='Validar entrada mediante XTest sobre X11/Xwayland')
    parser.add_argument('--egl-client', action='store_true', help='Comprobar también un cliente EGL con DMA-BUF')
    args = parser.parse_args()
    DOCS.mkdir(parents=True, exist_ok=True)
    commands = [
        ['cargo', 'test', '-p', 'cairn-compositor'],
        ['cargo', 'build', '-p', 'cairn-compositor', '-p', 'cairn-wayland-check'],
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
        if args.input:
            env.pop('WAYLAND_DISPLAY', None)
        elif os.environ.get('WAYLAND_DISPLAY'):
            env['WAYLAND_DISPLAY'] = str(Path(host_runtime) / os.environ['WAYLAND_DISPLAY'])
        # Los repintados del compositor y los callbacks del cliente no son 1:1.
        # Reserva margen para configuraciones y arranque bajo carga.
        command = [str(ROOT / 'build/cargo/debug/cairn-compositor'), '--backend',
                   'winit', '--socket', 'cairn-validation', '--frame-log',
                   str(frames), '--log-every', '30', '--frames', '1500' if args.egl_client else '1200']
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
                    commands.append([str(ROOT / 'build/cargo/debug/cairn-wayland-check'), '600'])
                    client = subprocess.Popen(commands[-1], env=client_env,
                                              stdout=client_log, stderr=client_log)
                    time.sleep(3)
                    if args.input:
                        from graphics_input import exercise
                        exercise()
                    client.wait(timeout=25)
                    alive = client.returncode == 0
                    if args.egl_client:
                        with (DOCS / 'nested-egl-client.log').open('w') as egl_log:
                            commands.append(['es2gears_wayland', '-info'])
                            egl = subprocess.Popen(commands[-1], env=client_env, stdout=egl_log, stderr=egl_log)
                            try:
                                time.sleep(3)
                                if egl.poll() is not None:
                                    raise RuntimeError('El cliente EGL terminó antes de completar la prueba')
                            finally:
                                if egl.poll() is None:
                                    egl.terminate()
                                try:
                                    egl.wait(timeout=5)
                                except subprocess.TimeoutExpired:
                                    egl.kill(); egl.wait()
                    compositor.wait(timeout=20)
                    alive = alive and compositor.returncode == 0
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
        'client_and_compositor_exit_success': alive,
        'client_received_600_frames': '"event":"complete","frames":600' in trace,
        'xdg_toplevel': 'get_toplevel(' in trace,
        'buffer_attached': '.attach(wl_buffer' in trace,
        'frame_callback': '.done(' in trace and 'wl_callback' in trace,
        'buffer_released': '.release()' in trace,
        'metrics_recorded': frames.exists() and frames.stat().st_size > 0,
    }
    renderer = next((json.loads(line) for line in (DOCS / 'nested-session.log').read_text().splitlines() if line.startswith('{"renderer"')), None)
    checks['accelerated_renderer'] = renderer is not None and renderer['software'] is False
    if args.egl_client:
        checks['egl_dmabuf_imported'] = '{"dmabuf_imported":true}' in (DOCS / 'nested-session.log').read_text()
    if args.input:
        checks.update({
            'keyboard_key': bool(re.search(r'wl_keyboard#\d+\.key\(', trace)),
            'pointer_motion': bool(re.search(r'wl_pointer#\d+\.motion\(', trace)),
            'pointer_button': bool(re.search(r'wl_pointer#\d+\.button\(', trace)),
        })
    report = {'passed': all(checks.values()), 'renderer': renderer, 'scope': 'host-nested-development',
              'checks': checks, 'commands': commands,
              'unverified': ([] if args.input else ['keyboard', 'pointer']) + ['drm-presentation', 'cairnos-image']}
    (DOCS / 'nested-validation.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report, indent=2))
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
