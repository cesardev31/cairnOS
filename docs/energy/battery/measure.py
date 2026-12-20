#!/usr/bin/env python3
"""Read-only battery sampling on the running machine; no power settings changed."""
import datetime
import json
import platform
import statistics
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
FIELDS = "type status present online capacity voltage_now current_now power_now charge_now charge_full charge_full_design energy_now energy_full energy_full_design cycle_count model_name manufacturer".split()
def read(path):
    try:
        return path.read_text().strip()
    except OSError:
        return None

def snapshot():
    supplies = {}
    for device in sorted(Path('/sys/class/power_supply').iterdir()):
        supplies[device.name] = {key: value for key in FIELDS if (value := read(device / key)) is not None}
    backlights = {p.name: {k: read(p / k) for k in ('brightness', 'actual_brightness', 'max_brightness')} for p in Path('/sys/class/backlight').iterdir()}
    return {'utc': datetime.datetime.now(datetime.timezone.utc).isoformat(), 'elapsed_s': time.monotonic() - start, 'supplies': supplies, 'backlights': backlights, 'loadavg': read(Path('/proc/loadavg'))}

start = time.monotonic()
samples = []
with (ROOT / 'samples.jsonl').open('w') as log:
    for index in range(19):
        if index:
            time.sleep(max(0, start + index * 10 - time.monotonic()))
        sample = snapshot()
        samples.append(sample)
        log.write(json.dumps(sample) + '\n')
        log.flush()
        print(sample['utc'], sample['supplies'], flush=True)

batteries = {}
for name, first in samples[0]['supplies'].items():
    if first.get('type') != 'Battery':
        continue
    readings = [s['supplies'].get(name, {}) for s in samples]
    watts = []
    for r in readings:
        if 'power_now' in r:
            watts.append(int(r['power_now']) / 1e6)
        elif 'current_now' in r and 'voltage_now' in r:
            watts.append(int(r['current_now']) * int(r['voltage_now']) / 1e12)
    last = readings[-1]
    result = {'discharging_entire_sample': all(r.get('status') == 'Discharging' for r in readings), 'power_sample_count': len(watts)}
    if watts:
        result.update(mean_power_w=statistics.mean(watts), min_power_w=min(watts), max_power_w=max(watts), median_power_w=statistics.median(watts))
    if all(k in first for k in ('charge_full', 'charge_full_design')):
        result['retained_capacity_percent'] = 100 * int(first['charge_full']) / int(first['charge_full_design'])
    if all(k in first and k in last for k in ('charge_now', 'voltage_now')):
        delta = int(first['charge_now']) - int(last['charge_now'])
        voltage = statistics.mean(int(r['voltage_now']) for r in readings) / 1e6
        result['charge_drop_ah'] = delta / 1e6
        result['charge_delta_estimated_mean_w'] = delta / 1e6 * voltage * 3600 / samples[-1]['elapsed_s']
        if watts and statistics.mean(watts) > 0:
            result['remaining_hours_estimate'] = int(last['charge_now']) / 1e6 * int(last['voltage_now']) / 1e6 / statistics.mean(watts)
    batteries[name] = result
report = {'os_release': read(Path('/etc/os-release')), 'kernel': platform.release(), 'duration_s': samples[-1]['elapsed_s'], 'sample_interval_s': 10, 'sample_count': len(samples), 'started_utc': samples[0]['utc'], 'ended_utc': samples[-1]['utc'], 'batteries': batteries, 'limits': ['Uncontrolled current workload; sampler and agent active.', 'Firmware readings, not an external wattmeter.', 'Remaining runtime is an instantaneous extrapolation, not a measured full discharge.', 'No equivalent CachyOS measurement; no comparative claim established.', 'Charge delta energy uses mean voltage, not integrated energy.']}
(ROOT / 'result.json').write_text(json.dumps(report, indent=2) + '\n')
print(json.dumps(report, indent=2))
