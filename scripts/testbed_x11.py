#!/usr/bin/env python3
"""Capa X11 del sistema en la máquina de prueba.

Comprueba en el escritorio de la imagen gráfica que `cairn-x11` viene instalado
con pacman, que `cairn x11` no descarga nada (ni el índice de Nixpkgs), y que el
puente arranca Xwayland con GLX: un cliente X11 mínimo (`testbed_x11_probe.c`)
se conecta, pide la versión de GLX y sus configuraciones de color y abre una
ventana, que el compositor muestra como cualquier otra. Resultado en docs/x11/."""
import json
import subprocess
import time
from pathlib import Path

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/x11'
PROBE = ROOT / 'build/x11/x11-probe'


def build_probe():
    PROBE.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run([str(ROOT / 'build/toolchain/bin/x86_64-cairn-linux-gnu-gcc'), f'--sysroot={ROOT}/sysroot',
                    '-O2', '-o', str(PROBE), str(ROOT / 'scripts/testbed_x11_probe.c'), '-lxcb-glx', '-lxcb'],
                   check=True)


def probe(s, run, checks, facts, shot):
    """Arranca el puente como lo hace `cairn run` (sandbox.rs: glamor con OpenGL ES)
    y le conecta el cliente de prueba."""
    run('xwayland-satellite :30 -glamor es >/tmp/satellite.log 2>&1 &')
    try:
        s.wait('test -S /tmp/.X11-unix/X30', 30)
        checks['bridge_listens'] = True
    except RuntimeError:
        checks['bridge_listens'] = False
    run('DISPLAY=:30 cairn-x11-probe 12 >/tmp/probe.log 2>&1 &')
    try:
        s.wait("grep -q '\"window\"' /tmp/probe.log", 40)
    except RuntimeError:
        pass
    time.sleep(4)
    if shot:
        s.shot(DOCS / 'ventana-x11.png')
    lines = [json.loads(line) for line in run('cat /tmp/probe.log')[1].splitlines() if line.startswith('{')]
    merged = {k: v for item in lines for k, v in item.items()}
    facts['probe'] = merged
    checks['client_connects'] = merged.get('connected') is True
    checks['window_mapped'] = 'window' in merged
    facts['memory_kb'] = run("for p in Xwayland xwayland-satel; do printf '%s ' $p; "
                             "grep VmRSS /proc/$(pgrep $p | head -1)/status; done")[1]
    facts['xwayland_libs'] = run("grep -oE '/usr/lib/[^ ]+\\.so[^ ]*' /proc/$(pgrep -x Xwayland | head -1)/maps"
                                 " | sort -u | grep -iE 'gbm|egl|gallium|GL' | head -n 12")[1]
    facts['satellite_log'] = run('tail -n 20 /tmp/satellite.log')[1]
    facts['compositor'] = run("grep -E 'dmabuf|renderer' /tmp/session.log | head -n 4")[1]
    return merged


def session(name, accelerated, steps):
    checks, facts, log = {}, {}, []
    with Session(name, {'/usr/bin/cairn-x11-probe': PROBE}, ram='4096', accelerated=accelerated) as s:
        def run(command, timeout=60):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out
        try:
            s.desktop()
            steps(s, run, checks, facts)
        finally:
            (DOCS / f'{name}.log').write_text(''.join(log) + '\n--- consola ---\n' + s.transcript)
    return checks, facts


def software(s, run, checks, facts):
    """Equipo sin GPU (dibujo por software): el paquete, sin Nix, y la ventana en pantalla."""
    code, out = run('pacman -Q cairn-x11')
    checks['package_installed'] = code == 0
    facts['package'] = out.strip().splitlines()[-1] if out.strip() else ''
    checks['desktop_requires_it'] = 'cairn-x11' in run("pacman -Qi cairn-desktop | grep -i '^Depends\\|^Depende'")[1]
    started = time.monotonic()
    code, _ = run('cairn x11', 120)
    facts['cairn_x11_secs'] = round(time.monotonic() - started, 1)
    checks['cairn_x11_ready_without_download'] = code == 0 and facts['cairn_x11_secs'] < 10
    checks['no_nix_catalog'] = run("find ~/.cache/cairn/programs -name 'catalogo-*' 2>/dev/null | wc -l")[1].strip() == '0'
    # libglvnd, solo para Xwayland: fuera de /usr/lib no rompe OpenGL a GTK (libepoxy).
    checks['glvnd_private'] = run('test ! -e /usr/lib/libGL.so.1 && test -e /usr/lib/xwayland/libGL.so.1')[0] == 0
    checks['no_nix_satellite'] = run("find /nix/store -maxdepth 1 -name '*xwayland*' 2>/dev/null | wc -l")[1].strip() == '0'
    probe(s, run, checks, facts, shot=True)
    checks['keymap_compiles'] = run('xkbcomp -xkb :30 /tmp/keymap.xkb && test -s /tmp/keymap.xkb')[0] == 0


def gpu(s, run, checks, facts):
    """Con GPU (virgl): el compositor ofrece dmabuf con dispositivo, Xwayland usa
    glamor con el Mesa del sistema y anuncia GLX a las apps."""
    merged = probe(s, run, checks, facts, shot=False)
    log = facts['satellite_log']
    checks['glamor_on_gpu'] = 'falling back to sw' not in log and 'Disabling GLAMOR' not in log
    checks['glx_available'] = bool(merged.get('glx'))
    checks['glx_has_configs'] = (merged.get('fb_configs') or 0) > 0
    checks['xwayland_uses_system_mesa'] = '/usr/lib/libgallium' in facts['xwayland_libs']


def main():
    build_probe()
    DOCS.mkdir(parents=True, exist_ok=True)
    plain = session('sin-gpu', False, software)
    accelerated = session('con-gpu', True, gpu)
    checks = {**{'sin_gpu.' + k: v for k, v in plain[0].items()}, **{'con_gpu.' + k: v for k, v in accelerated[0].items()}}
    result = {'passed': all(checks.values()), 'checks': checks,
              'facts': {'sin_gpu': plain[1], 'con_gpu': accelerated[1]}}
    (DOCS / 'testbed.json').write_text(json.dumps(result, indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(checks, indent=2))
    raise SystemExit(0 if result['passed'] else 1)


if __name__ == '__main__':
    main()
