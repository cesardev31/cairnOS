#!/usr/bin/env python3
"""Publica el repositorio firmado [cairn] como release de GitHub.

pacman descarga `cairn.db`, `cairn.db.sig` y los paquetes con sus firmas desde
`https://github.com/<repo>/releases/download/<etiqueta>/`, la dirección que
trae `/etc/pacman.d/mirrorlist`. Sube lo que construyó `package_repo.py build`
y borra de la release los paquetes que ya no están en la base de datos. La
confianza no depende de GitHub: pacman exige la firma de la clave de `cairn-keyring`.
"""
import json
from pathlib import Path
import subprocess
import tempfile

from package_repo import REPO, REPO_NAME

TAG = 'cairn-x86_64'
GITHUB = 'cesardev31/cairnOS'


def gh(*args, **kwargs):
    return subprocess.run(['gh', *args, '--repo', GITHUB], check=True, text=True, **kwargs)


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
        gh('release', 'upload', TAG, '--clobber', *map(str, sorted(stage.iterdir())))
        published = json.loads(gh('release', 'view', TAG, '--json', 'assets', capture_output=True).stdout)['assets']
        for asset in published:
            if asset['name'] not in names:
                gh('release', 'delete-asset', TAG, asset['name'], '--yes')
    print(f'Publicado en https://github.com/{GITHUB}/releases/tag/{TAG}:', ', '.join(names))


if __name__ == '__main__':
    main()
