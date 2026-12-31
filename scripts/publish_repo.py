#!/usr/bin/env python3
"""Publica el repositorio firmado [cairn] como release de GitHub.

pacman descarga `cairn.db`, `cairn.db.sig` y los paquetes con sus firmas desde
`https://github.com/<repo>/releases/download/<etiqueta>/`, la dirección que
trae `/etc/pacman.d/mirrorlist`. Sube lo que cambió de lo que construyó
`package_repo.py build`, con el índice al final para que nunca nombre un paquete que
falta, y borra de la release los paquetes que ya no están en la base de datos. La
confianza no depende de GitHub: pacman exige la firma de la clave de `cairn-keyring`.
"""
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import time

from package_repo import REPO, REPO_NAME

TAG = 'cairn-x86_64'
GITHUB = 'cesardev31/cairnOS'


def gh(*args, **kwargs):
    return subprocess.run(['gh', *args, '--repo', GITHUB], check=True, text=True, **kwargs)


def assets():
    """Lo que ya está publicado: nombre y suma SHA-256."""
    listed = json.loads(gh('release', 'view', TAG, '--json', 'assets', capture_output=True).stdout)['assets']
    return {a['name']: a.get('digest') for a in listed if a.get('state') == 'uploaded'}


def pending(stage, published):
    """Archivos que faltan o cambiaron; la base de datos y su firma, los últimos."""
    changed = [p for p in stage.iterdir()
               if published.get(p.name) != 'sha256:' + hashlib.sha256(p.read_bytes()).hexdigest()]
    return sorted(changed, key=lambda p: (p.name.startswith(f'{REPO_NAME}.db'), p.name))


def upload(stage):
    # GitHub a veces responde 500 al reemplazar un archivo: se mira qué falta y se sigue.
    for wait in (5, 15, 45, 0):
        try:
            for path in pending(stage, assets()):
                print('Sube', path.name, flush=True)
                gh('release', 'upload', TAG, '--clobber', str(path))
            if not pending(stage, assets()):
                return
        except subprocess.CalledProcessError:
            pass
        if wait:
            print(f'GitHub falló; se reintenta en {wait} s', flush=True)
            time.sleep(wait)
    raise SystemExit('GitHub sigue fallando. Repite la publicación: solo subirá lo que falta.')


def main():
    if not (REPO / f'{REPO_NAME}.db').exists():
        raise SystemExit('Construye primero el repositorio: package_repo.py build')
    # Junto al repositorio y no en /tmp, que suele ser un tmpfs pequeño.
    with tempfile.TemporaryDirectory(dir=REPO.parent, prefix='publish-') as temporary:
        stage = Path(temporary)
        # Los enlaces de repo-add (cairn.db → cairn.db.tar.gz) se suben como archivos.
        for path in REPO.iterdir():
            if path.name.endswith(('.pkg.tar.zst', '.pkg.tar.zst.sig')) or path.name in (
                    f'{REPO_NAME}.db', f'{REPO_NAME}.db.sig'):
                (stage / path.name).write_bytes(path.resolve().read_bytes())
        names = sorted(p.name for p in stage.iterdir())
        exists = subprocess.run(['gh', 'release', 'view', TAG, '--repo', GITHUB], capture_output=True).returncode == 0
        if not exists:
            gh('release', 'create', TAG, '--title', 'Repositorio [cairn] x86_64', '--latest=false', '--notes',
               'Paquetes firmados de CairnOS para pacman. No se descargan a mano: '
               'el sistema los usa con «cairn system» o el botón Actualizar de Ajustes.')
        upload(stage)
        for name in assets():
            if name not in names:
                gh('release', 'delete-asset', TAG, name, '--yes')
    print(f'Publicado en https://github.com/{GITHUB}/releases/tag/{TAG}:', ', '.join(names))


if __name__ == '__main__':
    main()
