#!/usr/bin/env python3
"""Muestra CPU por hilo y actividad DRM sin duplicar descriptores del mismo cliente."""
import argparse
import json
import os
from pathlib import Path
import time


def counters():
    processes = {}
    clients = {}
    for proc in Path('/proc').iterdir():
        if not proc.name.isdigit():
            continue
        try:
            name = (proc / 'comm').read_text().strip()
            stat = (proc / 'stat').read_text().rsplit(') ', 1)[1].split()
            ticks = int(stat[11]) + int(stat[12])
            threads = {}
            for task in (proc / 'task').iterdir():
                try:
                    row = (task / 'stat').read_text().rsplit(') ', 1)[1].split()
                    threads[task.name] = {'name': (task / 'comm').read_text().strip(),
                                          'ticks': int(row[11]) + int(row[12])}
                except (OSError, ValueError):
                    pass
            processes[proc.name] = {'name': name, 'ticks': ticks, 'threads': threads}
            for fd in (proc / 'fdinfo').iterdir():
                try:
                    fields = dict(line.split(':', 1) for line in fd.read_text().splitlines() if ':' in line)
                    if 'drm-client-id' not in fields:
                        continue
                    # El mismo cliente puede aparecer en muchos fd y procesos.
                    device = fields.get('drm-pdev', '').strip()
                    key = device + ':' + fields['drm-client-id'].strip()
                    engines = {k.removeprefix('drm-engine-'): int(v.split()[0])
                               for k, v in fields.items()
                               if k.startswith('drm-engine-') and not k.startswith('drm-engine-capacity-')}
                    clients[key] = {'process': name, 'pid': proc.name, 'engines_ns': engines}
                except (OSError, ValueError):
                    pass
        except (OSError, ValueError, ProcessLookupError):
            pass
    return processes, clients


def sample(seconds):
    before, gpu_before = counters()
    start = time.monotonic()
    time.sleep(seconds)
    after, gpu_after = counters()
    elapsed = time.monotonic() - start
    tick_ms = 100 / os.sysconf('SC_CLK_TCK') / elapsed
    processes = []
    for pid, now in after.items():
        if pid not in before:
            continue
        old = before[pid]
        cpu = (now['ticks'] - old['ticks']) * tick_ms
        threads = [{'tid': tid, 'name': thread['name'],
                    'cpu_one_core_percent': round((thread['ticks'] - old['threads'][tid]['ticks']) * tick_ms, 2)}
                   for tid, thread in now['threads'].items() if tid in old['threads']]
        processes.append({'pid': pid, 'name': now['name'], 'cpu_one_core_percent': round(cpu, 2),
                          'threads': sorted(threads, key=lambda t: -t['cpu_one_core_percent'])})
    clients = []
    for key, now in gpu_after.items():
        if key not in gpu_before:
            continue
        old = gpu_before[key]['engines_ns']
        activity = {engine: round((ns - old[engine]) / (elapsed * 1e9) * 100, 2)
                    for engine, ns in now['engines_ns'].items() if engine in old and ns >= old[engine]}
        clients.append({'client': key, 'process': now['process'], 'pid': now['pid'], 'engine_percent': activity})
    return {'seconds': elapsed, 'logical_cpus': os.cpu_count(),
            'cpu_units': '100% equivale a un núcleo; el proceso incluye hilos terminados durante la muestra',
            'gpu_limit': 'Solo clientes DRM legibles; motores separados, sin sumarlos entre sí; no mide esperas ni ancho de banda',
            'processes': sorted(processes, key=lambda p: -p['cpu_one_core_percent']), 'gpu_clients': clients}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--seconds', type=float, default=5)
    args = parser.parse_args()
    if not 0 < args.seconds <= 30:
        parser.error('--seconds debe estar entre 0 y 30')
    print(json.dumps(sample(args.seconds), indent=2, ensure_ascii=False))


if __name__ == '__main__':
    main()
