#!/usr/bin/env python3
"""Genera los datos geográficos de Ajustes → Idioma y región.

- `places.tsv`: países y ciudades de las zonas horarias en los idiomas del
  escritorio, de Unicode CLDR.
- `land.bin`: tierra firme en una cuadrícula de 1 bit (2° por celda), de
  Natural Earth (dominio público).

Las fuentes están fijadas por versión y SHA-256; el resultado se guarda en el
repositorio, así que solo hace falta ejecutarlo al cambiar de versión.
"""
import hashlib
import json
import shutil
from pathlib import Path

from bootstrap import download

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / 'crates/cairn-shell/data'
DOCS = ROOT / 'docs/settings'
CACHE = ROOT / 'downloads/places'
LANGUAGES = ('es', 'en', 'pt', 'fr', 'de', 'it')
CLDR = '49.0.0'
CLDR_URL = f'https://raw.githubusercontent.com/unicode-org/cldr-json/{CLDR}'
LAND_URL = 'https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_110m_land.geojson'
TZDATA = ROOT / 'build/base/sources/tzdata-2026f'
STEP = 2


def sources():
    urls = {'cldr-LICENSE': f'{CLDR_URL}/LICENSE', 'ne_110m_land.geojson': LAND_URL}
    for lang in LANGUAGES:
        urls[f'{lang}-territories.json'] = f'{CLDR_URL}/cldr-json/cldr-localenames-full/main/{lang}/territories.json'
        urls[f'{lang}-zones.json'] = f'{CLDR_URL}/cldr-json/cldr-dates-full/main/{lang}/timeZoneNames.json'
    CACHE.mkdir(parents=True, exist_ok=True)
    lock = DOCS / 'places.lock.json'
    known = json.loads(lock.read_text())['files'] if lock.exists() else {}
    records = {}
    for name, url in urls.items():
        download(url, CACHE / name)
        sha = hashlib.sha256((CACHE / name).read_bytes()).hexdigest()
        if name in known and known[name]['url'] == url and known[name]['sha256'] != sha:
            raise SystemExit(f'Fuente alterada: {name}')
        records[name] = {'url': url, 'sha256': sha}
    lock.write_text(json.dumps({'cldr': CLDR, 'license': {'cldr': 'Unicode-3.0', 'natural-earth': 'Public-Domain'},
                                'files': records}, indent=2) + '\n')
    (DOCS / 'licenses').mkdir(exist_ok=True)
    shutil.copy2(CACHE / 'cldr-LICENSE', DOCS / 'licenses/CLDR-LICENSE')


def places():
    table = [line.split('\t') for line in (TZDATA / 'zone.tab').read_text().splitlines() if not line.startswith('#')]
    # CLDR conserva los nombres antiguos (Asia/Calcutta): se buscan todos los alias.
    alias = {}
    for line in (TZDATA / 'backward').read_text().splitlines():
        f = line.split('#')[0].split()
        if f[:1] == ['Link']:
            alias.setdefault(f[1], set()).add(f[2])
            alias.setdefault(f[2], set()).add(f[1])
    names, cities = {}, {}
    for lang in LANGUAGES:
        names[lang] = json.loads((CACHE / f'{lang}-territories.json').read_text())['main'][lang]['localeDisplayNames']['territories']
        tree = json.loads((CACHE / f'{lang}-zones.json').read_text())['main'][lang]['dates']['timeZoneNames']['zone']
        cities[lang] = tree

    def city(lang, zone):
        for name in (zone, *sorted(alias.get(zone, ()))):
            node = cities[lang]
            for part in name.split('/'):
                node = node.get(part, {}) if isinstance(node, dict) else {}
            if 'exemplarCity' in node:
                return node['exemplarCity']
        return zone.rsplit('/', 1)[-1].replace('_', ' ')

    def country(lang, code):
        # Solo estos tres tienen un nombre corto que la gente reconoce mejor.
        short = names[lang].get(f'{code}-alt-short') if code in ('HK', 'MO', 'PS') else None
        return short or names[lang][code]

    rows = [f'# Unicode CLDR {CLDR} (Unicode-3.0). Generado por scripts/update_places.py.', '\t'.join(('#', *LANGUAGES))]
    rows += ['\t'.join((code, *(country(lang, code) for lang in LANGUAGES))) for code in sorted({r[0] for r in table})]
    rows += ['\t'.join((zone, *(city(lang, zone) for lang in LANGUAGES))) for zone in sorted(r[2] for r in table)]
    (DATA / 'places.tsv').write_text('\n'.join(rows) + '\n')
    return len(rows) - 2


def land():
    """Cada celda es tierra si lo es su centro (regla par-impar)."""
    rings = []
    for feature in json.loads((CACHE / 'ne_110m_land.geojson').read_text())['features']:
        geometry = feature['geometry']
        polygons = [geometry['coordinates']] if geometry['type'] == 'Polygon' else geometry['coordinates']
        rings += [ring for polygon in polygons for ring in polygon]
    bits = bytearray()
    for row in range(180 // STEP):
        lat = 90 - STEP * (row + .5)
        crossings = sorted(x1 + (lat - y1) * (x2 - x1) / (y2 - y1) for ring in rings
                           for (x1, y1), (x2, y2) in zip((p[:2] for p in ring), (p[:2] for p in ring[1:]))
                           if (y1 > lat) != (y2 > lat))
        value = [sum(x > -180 + STEP * (col + .5) for x in crossings) % 2 for col in range(360 // STEP)]
        value += [0] * (-len(value) % 8)
        bits += bytes(int(''.join(map(str, value[i:i + 8])), 2) for i in range(0, len(value), 8))
    (DATA / 'land.bin').write_bytes(bits)


if __name__ == '__main__':
    DATA.mkdir(exist_ok=True)
    sources()
    print('Nombres:', places())
    land()
