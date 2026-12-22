#!/usr/bin/env python3
"""Verifica contenido y estructura del medio ISO sin arrancar ni modificar discos."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/usb/publication'

def sha(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()

def command(args):
    result = subprocess.run(list(map(str, args)), capture_output=True, text=True, check=True)
    return result.stdout + result.stderr

def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    iso = ROOT / 'images/cairnos.iso'
    record = json.loads((ROOT / 'docs/usb/image.json').read_text())
    assert sha(iso) == record['sha256']
    assert (ROOT / 'images/cairnos.iso.sha256').read_text().strip() == record['sha256'] + '  cairnos.iso'
    report = command(['xorriso', '-indev', iso, '-report_el_torito', 'plain', '-report_system_area', 'plain'])
    assert 'UEFI' in report and 'GPT' in report
    (DOCS / 'iso-structure.log').write_text(report)
    payload = json.loads((ROOT / 'docs/install/payload.json').read_text())
    files = []
    with tempfile.TemporaryDirectory(dir=ROOT / 'build', prefix='iso-validation-') as temporary:
        tmp = Path(temporary)
        image = tmp / 'root.img'
        command(['xorriso', '-osirrox', 'on', '-indev', iso, '-extract', '/cairn/root.img', image])
        assert sha(image) == payload['root_sha256']
        assert image.stat().st_size == payload['root_bytes']
        command(['e2fsck', '-fn', image])
        def read(path):
            target = tmp / 'readback'
            target.unlink(missing_ok=True)
            command(['debugfs', '-R', f'dump {path} {target}', image])
            return target.read_bytes()
        shadow = read('/etc/shadow').decode()
        assert all(line.split(':')[1] in ('!', '*', '!!') for line in shadow.splitlines() if line)
        for relative in ('usr/bin/cairn-shell', 'usr/bin/cairn-compositor', 'usr/bin/cairn', 'usr/bin/ssh',
                         'usr/share/fonts/cairn/NotoEmoji-variable.ttf', 'usr/lib/libatomic.so.1'):
            digest = hashlib.sha256(read('/' + relative)).hexdigest()
            pattern = 'cairn-ssh-[0-9]*.pkg.tar.zst' if relative == 'usr/bin/ssh' else 'cairn-desktop-*.pkg.tar.zst'
            package = next((ROOT / 'build/package-manager/repo/cairn/os/x86_64').glob(pattern))
            packaged = subprocess.check_output(['bsdtar', '-xOf', str(package), relative])
            assert digest == hashlib.sha256(packaged).hexdigest(), relative
            files.append({'path': relative, 'sha256': digest, 'package': package.name})
        for path, expected in (('/', 0o755), ('/usr', 0o755), ('/usr/bin', 0o755), ('/etc', 0o755), ('/usr/bin/sudo', 0o4755), ('/etc/shadow', 0o600)):
            output = command(['debugfs', '-R', 'stat ' + path, image])
            mode = re.search(r'Mode:\s+([0-7]+)', output)
            assert mode and int(mode[1], 8) == expected, path
        manifest = json.loads(read('/usr/share/cairnos/installer/manifest.json'))
        assert manifest['medium'] == 'live'
        for path in ('/etc/cairn/devsync.token', '/etc/cairn/ssh.enabled', '/usr/sbin/sshd'):
            output = command(['debugfs', '-R', 'stat ' + path, image])
            assert 'File not found' in output, path
    result = {'passed': True, 'iso': record, 'checks': ['sha256 sidecar', 'UEFI El Torito and GPT',
              'embedded root hash and size', 'e2fsck read-only', 'locked accounts', 'public and private permissions',
              'installer manifest', 'no dev token or enabled SSH server', 'binaries match signature-verified installed packages'],
              'files': files, 'boot_tested': False, 'boot_test_limit': 'No /dev/kvm in the host; TCG is forbidden.'}
    (DOCS / 'validation.json').write_text(json.dumps(result, indent=2) + '\n')
    print('ISO verificada: estructura UEFI, raíz íntegra, permisos y archivos actuales. Arranque no probado.')

if __name__ == '__main__':
    main()
