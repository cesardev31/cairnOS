#!/usr/bin/env python3
"""Iconos lucide del escritorio a partir del paquete verificado.

Descarga `lucide-react` en la versión fijada por el lockfile del prototipo,
comprueba su SHA-512 (integridad npm) y SHA-256, y genera
`crates/cairn-shell/src/lucide.rs` con la geometría de los iconos que usa el
prototipo. Cada elemento SVG (path, circle, ellipse, rect, line, polyline,
polygon) se reescribe como un trazado `d` equivalente. La licencia ISC y el
manifiesto quedan en `docs/desktop/`.
"""
import base64
import hashlib
import json
from pathlib import Path
import re
import tarfile

from bootstrap import digest, download

ROOT = Path(__file__).resolve().parent.parent
DOWNLOADS = ROOT / 'downloads'
DOCS = ROOT / 'docs/desktop'
PROTOTYPE = ROOT / 'cairn-desktop-src/cairn/src'
LOCK = ROOT / 'docs/design/references/prototype-package-lock.json'
OUTPUT = ROOT / 'crates/cairn-shell/src/lucide.rs'
SHA256 = '6154f9f36299d916928912d3d05e7b6a63c198f120a0ce1ea20322100a9bc40a'


def locked_package():
    lock = json.loads(LOCK.read_text())
    entry = lock['packages']['node_modules/lucide-react']
    return entry['version'], entry['resolved'], entry['integrity']


def prototype_icons() -> list[str]:
    names = set()
    for source in sorted(PROTOTYPE.rglob('*.jsx')):
        for block in re.findall(r'import\s*{([^}]*)}\s*from\s*"lucide-react"', source.read_text()):
            for item in block.split(','):
                item = item.strip()
                if item:
                    names.add(item.split(' as ')[0].strip())
    return sorted(names)


# Iconos que no importa el prototipo pero usa el tema de iconos del sistema
# (lugares, tipos de archivo y acciones de GTK/Thunar).
SYSTEM_ICONS = ['ArrowUp', 'ChevronUp', 'File', 'FileArchive', 'FileAudio', 'FileImage', 'FileVideo',
                'FileTerminal', 'FolderOpen', 'Menu', 'Network', 'Trash', 'Upload', 'Link', 'Usb',
                'Disc', 'Server', 'History', 'Grid2x2', 'Filter', 'Download',
                # Cursores del tema Cairn.
                # Centro de control, energía e indicadores de privacidad.
                'Power', 'LogOut', 'Users', 'Mic', 'MicOff', 'Video', 'ScreenShare', 'Gauge', 'Zap', 'Plug', 'PlugZap', 'BatteryLow', 'BatteryMedium', 'RefreshCw',
                # Tienda: categorías y avisos.
                'ShoppingBag', 'MessageCircle', 'Send', 'Share2', 'BookOpen', 'Music', 'Gamepad2', 'Database',
                'PenTool', 'Film', 'Box', 'Package', 'KeyRound', 'Archive', 'Mail', 'Info', 'Play', 'AudioLines',
                # Redes Wi-Fi según su señal.
                'WifiHigh', 'WifiLow',
                'BatteryCharging', 'Cable', 'Headphones', 'Speaker', 'Monitor',
                # Ajustes: dock, isla y animaciones.
                'PanelBottom', 'RectangleEllipsis', 'Wind',
                'Pointer', 'Hand', 'Grab', 'CircleHelp', 'Ban', 'LoaderCircle']


def num(value: str) -> float:
    return float(value)


def fmt(value: float) -> str:
    text = f'{value:.4f}'.rstrip('0').rstrip('.')
    return text if text not in ('-0', '') else '0'


def element_path(tag: str, attrs: dict[str, str]) -> str:
    if tag == 'path':
        return attrs['d']
    if tag in ('circle', 'ellipse'):
        cx, cy = num(attrs['cx']), num(attrs['cy'])
        rx = num(attrs.get('rx', attrs.get('r', '0')))
        ry = num(attrs.get('ry', attrs.get('r', '0')))
        return (f'M{fmt(cx - rx)} {fmt(cy)}a{fmt(rx)} {fmt(ry)} 0 1 0 {fmt(2 * rx)} 0'
                f'a{fmt(rx)} {fmt(ry)} 0 1 0 {fmt(-2 * rx)} 0Z')
    if tag == 'rect':
        x, y = num(attrs.get('x', '0')), num(attrs.get('y', '0'))
        w, h = num(attrs['width']), num(attrs['height'])
        rx = num(attrs.get('rx', attrs.get('ry', '0')))
        ry = num(attrs.get('ry', attrs.get('rx', '0')))
        rx, ry = min(rx, w / 2), min(ry, h / 2)
        if rx == 0 or ry == 0:
            return f'M{fmt(x)} {fmt(y)}h{fmt(w)}v{fmt(h)}h{fmt(-w)}Z'
        a = lambda dx, dy: f'a{fmt(rx)} {fmt(ry)} 0 0 1 {fmt(dx)} {fmt(dy)}'
        return (f'M{fmt(x + rx)} {fmt(y)}h{fmt(w - 2 * rx)}{a(rx, ry)}v{fmt(h - 2 * ry)}'
                f'{a(-rx, ry)}h{fmt(-(w - 2 * rx))}{a(-rx, -ry)}v{fmt(-(h - 2 * ry))}{a(rx, -ry)}Z')
    if tag == 'line':
        return f'M{attrs["x1"]} {attrs["y1"]}L{attrs["x2"]} {attrs["y2"]}'
    if tag in ('polyline', 'polygon'):
        points = attrs['points'].replace(',', ' ').split()
        pairs = [f'{points[i]} {points[i + 1]}' for i in range(0, len(points), 2)]
        return 'M' + 'L'.join(pairs) + ('Z' if tag == 'polygon' else '')
    raise RuntimeError(f'Elemento SVG no soportado: {tag}')


def icon_paths(tar: tarfile.TarFile, exports: dict[str, str], name: str) -> list[str]:
    module = exports.get(name)
    if module is None:
        raise RuntimeError(f'lucide-react no exporta {name}')
    source = tar.extractfile(f'package/dist/esm/icons/{module}').read().decode()
    body = source[source.index('createLucideIcon('):]
    elements = re.findall(r'\[\s*"(\w+)",\s*{([^}]*)}\s*\]', body)
    if not elements:
        raise RuntimeError(f'Icono sin geometría: {name}')
    paths = []
    for tag, raw in elements:
        attrs = dict(re.findall(r'(\w+):\s*"([^"]*)"', raw))
        paths.append(element_path(tag, attrs))
    return paths


def main():
    version, url, integrity = locked_package()
    archive = DOWNLOADS / f'lucide-react-{version}.tgz'
    DOWNLOADS.mkdir(exist_ok=True)
    download(url, archive)
    algorithm, expected = integrity.split('-', 1)
    actual = base64.b64encode(hashlib.new(algorithm, archive.read_bytes()).digest()).decode()
    if actual != expected or digest(archive) != SHA256:
        raise SystemExit(f'No coincide la verificación de {archive.name}')

    names = sorted(set(prototype_icons()) | set(SYSTEM_ICONS))
    with tarfile.open(archive) as tar:
        index = tar.extractfile('package/dist/esm/lucide-react.js').read().decode()
        exports = {}
        for aliases, module in re.findall(r"export {([^}]*)} from './icons/([\w-]+\.js)';", index):
            for alias in re.findall(r'default as (\w+)', aliases):
                exports[alias] = module
        icons = {name: icon_paths(tar, exports, name) for name in names}
        license_text = tar.extractfile('package/LICENSE').read()

    lines = [
        f'//! Generado por `scripts/build_icons.py` desde lucide-react {version} (ISC).',
        '//! No editar a mano. Licencia: `docs/desktop/licenses/lucide-react/LICENSE`.',
        '//! Trazados en el espacio 24x24 de lucide; se dibujan con trazo redondeado.',
        '',
        '/// (nombre del componente, trazados SVG).',
        'pub const ICONS: &[(&str, &[&str])] = &[',
    ]
    for name, paths in icons.items():
        lines.append(f'    ("{name}", &[')
        lines += [f'        "{p}",' for p in paths]
        lines.append('    ]),')
    lines.append('];')
    OUTPUT.write_text('\n'.join(lines) + '\n')

    licenses = DOCS / 'licenses/lucide-react'
    licenses.mkdir(parents=True, exist_ok=True)
    (licenses / 'LICENSE').write_bytes(license_text)
    manifest = {
        'name': 'lucide-react',
        'version': version,
        'url': url,
        'integrity': integrity,
        'sha256': SHA256,
        'license': 'ISC',
        'license_files': ['LICENSE'],
        'verified': True,
        'output': str(OUTPUT.relative_to(ROOT)),
        'icons': names,
    }
    (DOCS / 'icons.json').write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + '\n')
    print(f'Iconos lucide generados: {len(names)} desde lucide-react {version}')


if __name__ == '__main__':
    main()
