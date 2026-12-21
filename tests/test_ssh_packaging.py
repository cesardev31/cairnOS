"""Separación de paquetes SSH e integridad del manifiesto."""
import hashlib
import json
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
import build_ssh
import package_repo


class SshPackages(unittest.TestCase):
    def test_client_has_no_server_or_host_keys(self):
        paths = build_ssh.paths()
        self.assertIn('usr/bin/ssh', paths)
        self.assertIn('usr/bin/scp', paths)
        self.assertIn('usr/bin/sftp', paths)
        self.assertFalse(set(paths) & set(build_ssh.paths(True)))
        self.assertFalse(any('host_' in p or 'sshd' in p for p in paths))
        self.assertIn('cairn-ssh', package_repo.BASE)
        self.assertNotIn('cairn-ssh-server', package_repo.BASE)

    def test_archive_contains_only_manifest_and_rejects_changed_file(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            records = []
            for relative in build_ssh.paths():
                dest = root / 'sysroot' / relative
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(b'test fixture')
                dest.chmod(0o700)
                records.append({'file': relative, 'sha256': hashlib.sha256(dest.read_bytes()).hexdigest()})
            (root / 'docs/ssh').mkdir(parents=True)
            (root / 'docs/ssh/files.json').write_text(json.dumps({'version': '10.6p2', 'files': records}))
            with patch.object(package_repo, 'ROOT', root), patch.object(package_repo, 'WORK', root / 'work'):
                files, version = package_repo.ssh_files()
                self.assertEqual(version, '10.6p2')
                with tarfile.open(files[0]) as archive:
                    self.assertEqual(set(archive.getnames()), set(build_ssh.paths()))
                    # Aunque el constructor deje 0700, ssh es para todos.
                    modes = {m.name: m.mode for m in archive.getmembers()}
                    self.assertEqual(modes['usr/bin/ssh'], 0o755)
                    self.assertEqual(modes['etc/ssh/ssh_config'], 0o644)
                    self.assertTrue(all(m.uid == 0 for m in archive.getmembers()))
                (root / 'sysroot/usr/bin/ssh').write_bytes(b'altered')
                with self.assertRaisesRegex(RuntimeError, 'Cambió'):
                    package_repo.ssh_files()


if __name__ == '__main__':
    unittest.main()
