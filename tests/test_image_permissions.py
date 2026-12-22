import os
from pathlib import Path
import sys
import tempfile
import unittest
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from root_image import normalize_public_modes

class ImagePermissions(unittest.TestCase):
    def test_private_builder_modes_do_not_leak_into_public_system_files(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for name, mode in [('usr/bin/tool', 0o700), ('usr/share/data', 0o600), ('etc/fonts/fonts.conf', 0o600), ('etc/shadow', 0o600), ('etc/ssh/ssh_host_ed25519_key', 0o600), ('etc/pacman.d/gnupg/private-keys-v1.d/key', 0o600)]:
                p=root/name;p.parent.mkdir(parents=True,exist_ok=True);p.write_text('fixture');p.chmod(mode)
            (root/'bin').symlink_to('usr/bin')
            normalize_public_modes(root)
            mode=lambda name: (root/name).stat().st_mode & 0o777
            self.assertEqual(mode('usr/bin/tool'),0o755)
            self.assertEqual(mode('usr/share/data'),0o644)
            self.assertEqual(mode('etc/fonts/fonts.conf'),0o644)
            self.assertEqual(mode('usr/bin'),0o755)
            self.assertEqual(mode('etc/shadow'),0o600)
            self.assertEqual(mode('etc/ssh/ssh_host_ed25519_key'),0o600)
            self.assertEqual(mode('etc/pacman.d/gnupg/private-keys-v1.d/key'),0o600)
            self.assertTrue((root/'bin').is_symlink())
if __name__=='__main__':unittest.main()
