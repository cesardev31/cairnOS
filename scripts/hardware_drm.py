#!/usr/bin/env python3
"""Validación DRM/KMS en la GPU física del equipo, desde un TTY libre.

Ejecuta el compositor y el cliente de comprobación del sysroot de CairnOS
(compilados desde fuentes) sobre el hardware real. Usa un espacio de montaje
privado: no escribe en discos ni deja montajes al terminar.

Uso, como root y desde una consola de texto (Ctrl+Alt+F3):
    sudo python3 scripts/hardware_drm.py
Durante la prueba: pulsa la tecla «a» y haz clic sobre la ventana.
"""
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
SYSROOT = ROOT / 'sysroot'
CLIENT_FRAMES = 1200

# Se ejecuta dentro del sysroot; LIBSEAT_BACKEND=builtin toma el seat sin logind.
GUEST = f"""
set -u
mkdir -p /tmp/xdg && chmod 700 /tmp/xdg
export XDG_RUNTIME_DIR=/tmp/xdg LIBSEAT_BACKEND=builtin HOME=/tmp
cairn-wayland-check --fonts > /tmp/fonts.log 2>&1; echo $? > /tmp/fonts.rc
cairn-compositor --backend drm --socket cairn-hw --frames {CLIENT_FRAMES * 2} \\
    --frame-log /tmp/frames.jsonl > /tmp/compositor.log 2>&1 &
compositor=$!
n=0
while ! test -S /tmp/xdg/cairn-hw; do
    sleep 0.1; n=$((n+1))
    if test $n -ge 100 || ! kill -0 $compositor 2>/dev/null; then break; fi
done
WAYLAND_DISPLAY=cairn-hw cairn-wayland-check {CLIENT_FRAMES} > /tmp/client.log 2>&1
echo $? > /tmp/client.rc
wait $compositor; echo $? > /tmp/compositor.rc
"""

# Montajes en un espacio privado: desaparecen al terminar el proceso.
HOST = """
set -eu
mount --make-rprivate /
mount --rbind /dev "$1/dev"
mount -t proc proc "$1/proc"
mount --rbind /sys "$1/sys"
mkdir -p "$1/run"
mount -t tmpfs -o mode=0755 tmpfs "$1/run"
mkdir -p "$1/run/udev"
mount --bind -o ro /run/udev "$1/run/udev"
mount -t tmpfs -o mode=1777 tmpfs "$1/tmp"
chroot "$1" /bin/sh -c "$2"
mkdir -p "$3"
cp "$1"/tmp/*.log "$1"/tmp/*.rc "$1"/tmp/frames.jsonl "$3"/ 2>/dev/null || :
"""


def records(path):
    result = []
    if path.exists():
        for line in path.read_text(errors='replace').splitlines():
            try:
                result.append(json.loads(line))
            except ValueError:
                pass
    return result


def main():
    if os.geteuid() != 0:
        sys.exit('Ejecuta como root: sudo python3 scripts/hardware_drm.py')
    if os.environ.get('WAYLAND_DISPLAY') or os.environ.get('DISPLAY'):
        sys.exit('Ejecuta desde un TTY libre (Ctrl+Alt+F3), no dentro de la sesión gráfica.')
    for binary in ('usr/bin/cairn-compositor', 'usr/bin/cairn-wayland-check'):
        if not (SYSROOT / binary).exists():
            sys.exit(f'Falta {binary} en el sysroot: ejecuta antes make graphics-compositor')
    gpu = subprocess.run(['lspci', '-d', '::0300'], capture_output=True, text=True).stdout.strip()
    vendor = 'intel' if 'Intel' in gpu else 'amd' if ('AMD' in gpu or 'ATI' in gpu) else 'other'
    out = ROOT / 'docs/graphics' / f'hardware-{vendor}'
    work = Path('/tmp/cairn-hardware-drm')
    shutil.rmtree(work, ignore_errors=True)
    print(f'GPU: {gpu}\nPulsa «a» y haz clic sobre la ventana durante los próximos ~20 s.')
    time.sleep(3)
    started = time.monotonic()
    subprocess.run(['unshare', '--mount', 'sh', '-c', HOST, 'host', str(SYSROOT), GUEST, str(work)])
    seconds = round(time.monotonic() - started, 2)
    out.mkdir(parents=True, exist_ok=True)
    for item in work.iterdir():
        shutil.copy(item, out / item.name)
    rc = lambda name: (work / f'{name}.rc').read_text().strip() if (work / f'{name}.rc').exists() else None
    events = records(work / 'client.log')
    log = records(work / 'compositor.log') + records(work / 'frames.jsonl')
    renderer = next((r for r in log if 'renderer' in r), None)
    checks = {
        'font_shaping': rc('fonts') == '0',
        'compositor_exit_success': rc('compositor') == '0',
        'client_exit_success': rc('client') == '0',
        'client_frames': any(e.get('event') == 'complete' and e.get('frames') == CLIENT_FRAMES for e in events),
        'drm_flip_metrics': any(r.get('backend') == 'drm-interval' and r.get('total_frames', 0) >= CLIENT_FRAMES for r in log),
        'keyboard': any(e.get('event') == 'key' and e.get('code') == 30 for e in events),
        'pointer': any(e.get('event') == 'button' for e in events),
        'accelerated_renderer': renderer is not None and renderer.get('software') is False,
    }
    intervals = [r for r in log if r.get('backend') == 'drm-interval']
    report = {
        'passed': all(checks.values()), 'checks': checks, 'scope': f'physical-{vendor}-drm',
        'gpu': gpu, 'renderer': renderer, 'flip_intervals': intervals[-1] if intervals else None,
        'kernel_host': platform.release(), 'seconds': seconds,
        'note': 'Userland CairnOS del sysroot sobre el kernel del anfitrión, desde un TTY libre.',
    }
    (out / 'result.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report, indent=2))
    print(f'\nResultados en {out}')
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
