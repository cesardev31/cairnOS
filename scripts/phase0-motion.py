#!/usr/bin/env python3
"""Graba el prototipo ya construido sin red ni reinstalaciones."""
import json
import os
from pathlib import Path
import shutil
import subprocess

root = Path(__file__).resolve().parent.parent
node = shutil.which('node')
if not node:
    candidates = list((Path.home() / '.nvm/versions/node').glob('v*/bin/node'))
    if candidates:
        node = str(max(candidates, key=lambda p: tuple(map(int, p.parents[1].name[1:].split('.')))))
ffmpeg = shutil.which('ffmpeg')
chrome = root / 'build/recovered-chromium/chrome-linux64/chrome'
page = root / 'build/visual-reference/app/dist/index.html'
module = root / 'build/visual-reference/tooling/node_modules/playwright/index.mjs'
if not node or not ffmpeg or not all(p.exists() for p in (chrome, page, module)):
    raise SystemExit('Falta Node, FFmpeg o el prototipo preparado con Chromium. No se descargará nada.')
output = root / 'docs/phase-0/references/motion'
output.mkdir(exist_ok=True)
env = os.environ.copy()
env['CAIRN_FFMPEG_PATH'] = ffmpeg
print('Grabando animaciones con Chromium y FFmpeg locales…', flush=True)
result = subprocess.run([node, str(root / 'scripts/record-motion.mjs'), page.as_uri(),
                         str(output), str(module), str(chrome)], env=env)
if result.returncode:
    raise SystemExit('La grabación no terminó. Consulta motion/motion-report.json si existe.')
probe = shutil.which('ffprobe')
if probe:
    media = subprocess.run([probe, '-v', 'error', '-show_format', '-show_streams',
                            '-of', 'json', str(output / 'cairn-motion.webm')],
                           capture_output=True, text=True, check=True)
    info = json.loads(media.stdout)
    assert float(info['format']['duration']) > 10, 'Vídeo incompleto'
    (output / 'media-info.json').write_text(json.dumps(info, indent=2) + '\n')
print('Grabación guardada en', output, flush=True)
