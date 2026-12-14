#!/usr/bin/env python3
"""Prepara referencias en build/ sin modificar el prototipo ni el sistema."""
import functools
import http.server
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import threading
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build' / 'visual-reference'
SOURCE = ROOT / 'cairn-desktop-src' / 'cairn'


def main():
    env = os.environ.copy()
    node = shutil.which('node')
    if not node:
        candidates = list((Path.home() / '.nvm/versions/node').glob('v*/bin/node'))
        if not candidates:
            raise RuntimeError('No se encontró Node; revisa tu instalación NVM.')
        node = str(max(candidates, key=lambda p: tuple(map(int, p.parents[1].name[1:].split('.')))))
    env['PATH'] = str(Path(node).parent) + os.pathsep + env.get('PATH', '')
    env['npm_config_cache'] = str(ROOT / 'build/npm-cache')
    env['npm_config_fetch_retries'] = '0'
    env['npm_config_fetch_timeout'] = '30000'
    env['PLAYWRIGHT_BROWSERS_PATH'] = str(ROOT / 'build/browsers')
    if shutil.disk_usage(ROOT).free < 20 * 1024**3:
        raise RuntimeError('Se requieren al menos 20 GiB libres antes de continuar.')
    print('Node:', node, flush=True)
    WORK.mkdir(parents=True, exist_ok=True)
    app = WORK / 'app'
    app.mkdir(exist_ok=True)
    shutil.copytree(SOURCE / 'src', app / 'src', dirs_exist_ok=True)
    for name in ('package.json', 'tailwind.config.js', 'build.sh'):
        shutil.copy2(SOURCE / name, app / name)

    def run(args, cwd):
        print('Ejecutando:', ' '.join(args), flush=True)
        subprocess.run(args, cwd=cwd, env=env, check=True)

    npm = shutil.which('npm', path=env['PATH'])
    if not npm:
        raise RuntimeError('Node existe pero no se encontró npm junto a él.')
    run([npm, 'ci' if (app / 'package-lock.json').exists() else 'install',
         '--no-audit', '--no-fund'], app)
    run(['bash', 'build.sh'], app)
    # Guardar las fuentes y CSS para que las capturas no dependan de peticiones externas.
    dist = app / 'dist'
    fontdir = dist / 'fonts'
    fontdir.mkdir(exist_ok=True)
    fontcss = fontdir / 'fonts.css'
    if not fontcss.exists():
        url = 'https://fonts.googleapis.com/css2?family=Bricolage+Grotesque:opsz,wght@12..96,500..800&family=Onest:wght@400..700&display=swap'
        request = urllib.request.Request(url, headers={'User-Agent': 'Mozilla/5.0'})
        with urllib.request.urlopen(request, timeout=30) as response:
            css = response.read().decode()
        for i, remote in enumerate(dict.fromkeys(re.findall(r'url\((https://[^)]+)\)', css))):
            filename = f'font-{i}' + (Path(remote).suffix or '.bin')
            with urllib.request.urlopen(remote, timeout=30) as response:
                (fontdir / filename).write_bytes(response.read())
            css = css.replace(remote, filename)
        fontcss.write_text(css)
    html = (dist / 'index.html').read_text()
    html = re.sub(r'<link[^>]+href="https://[^>]+>', '', html)
    harness = '''<link rel="stylesheet" href="fonts/fonts.css">
<script>window.claude={hot:{data:JSON.parse(new URLSearchParams(location.search).get('boot')||'{}')}};</script>'''
    html = html.replace('<script src="app.js">', harness + '<script src="app.js">')
    (dist / 'index.html').write_text(html)
    tooling = WORK / 'tooling'
    tooling.mkdir(exist_ok=True)
    (tooling / 'package.json').write_text(json.dumps({
        'name': 'cairn-visual-reference', 'private': True,
        'dependencies': {'playwright': '1.57.0'}}, indent=2) + '\n')
    run([npm, 'ci' if (tooling / 'package-lock.json').exists() else 'install',
         '--no-audit', '--no-fund'], tooling)
    # Recuperar una descarga completa cuya extracción por Node quedó incompleta.
    recovered = ROOT / 'build/recovered-chromium'
    executable = recovered / 'chrome-linux64/chrome'
    if not (recovered / '.complete').exists():
        archives = sorted(Path('/tmp').glob('playwright-download-*/playwright-download-chromium-ubuntu24.04-x64-1200.zip'))
        if archives:
            archive = archives[-1]
            print('Verificando y extrayendo ZIP existente:', archive, flush=True)
            with zipfile.ZipFile(archive) as zipped:
                if zipped.testzip() is not None:
                    raise RuntimeError('ZIP de Chromium dañado.')
                recovered.mkdir(exist_ok=True)
                for entry in zipped.infolist():
                    destination = (recovered / entry.filename).resolve()
                    if not destination.is_relative_to(recovered.resolve()):
                        raise RuntimeError('Ruta no válida en ZIP.')
                    zipped.extract(entry, recovered)
                    mode = entry.external_attr >> 16
                    if mode and destination.is_file():
                        destination.chmod(mode & 0o777)
            print('Extracción terminada.', flush=True)
            (recovered / '.complete').write_text('chromium-1200\n')
    if executable.exists() and (recovered / '.complete').exists():
        env['CAIRN_CHROMIUM_PATH'] = str(executable)
        # Vídeo opcional: si falta FFmpeg de Playwright, conservar capturas.
        env['CAIRN_SKIP_VIDEO'] = '1'
        print('Usando Chromium recuperado; vídeo omitido en este recorrido.', flush=True)
    else:
        # Un navegador de captura; no instalar dependencias del sistema con sudo.
        env['DEBUG'] = 'pw:install'
        run([node, 'node_modules/playwright/cli.js', 'install', 'chromium'], tooling)
    output = ROOT / 'docs/phase-0/references'
    output.mkdir(exist_ok=True)
    for src, dst in ((app / 'package-lock.json', output / 'prototype-package-lock.json'),
                     (tooling / 'package-lock.json', output / 'capture-package-lock.json')):
        shutil.copy2(src, dst)
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(dist))
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        run([node, str(ROOT / 'scripts/capture-references.mjs'),
             f'http://127.0.0.1:{server.server_port}', str(output),
             str(tooling / 'node_modules/playwright/index.mjs')], ROOT)
    finally:
        server.shutdown()
    graphics = {}
    for tool in ('glxinfo', 'eglinfo'):
        if shutil.which(tool):
            try:
                result = subprocess.run([tool, '-B'], capture_output=True, text=True, timeout=30)
                graphics[tool] = {'exit_code': result.returncode, 'stdout': result.stdout, 'stderr': result.stderr}
            except subprocess.TimeoutExpired:
                graphics[tool] = {'error': 'timeout'}
    (output / 'host-graphics.json').write_text(json.dumps(graphics, indent=2) + '\n')
    print('Referencias guardadas en', output)


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, OSError, subprocess.CalledProcessError) as error:
        raise SystemExit(f'No se completaron las referencias: {error}')
