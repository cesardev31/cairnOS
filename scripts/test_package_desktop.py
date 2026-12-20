#!/usr/bin/env python3
"""El paquete lleva el abridor y migra su entrada antigua sin conflictos."""
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import package_repo

ROOT = Path(__file__).resolve().parent.parent


class DesktopPackage(unittest.TestCase):
    def test_opener_is_packaged_without_stripping_it(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
            root = Path(temporary)
            binary = root / 'sysroot/usr/bin/cairn-compositor'
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b'\x7fELFtest')
            source = root / 'config/base/usr/bin/xdg-open'
            source.parent.mkdir(parents=True)
            source.write_bytes((ROOT / 'config/base/usr/bin/xdg-open').read_bytes())
            with patch.multiple(package_repo, ROOT=root, WORK=root / 'build/package-manager',
                                SYSROOT_BIN=binary.parent, DESKTOP=('cairn-compositor',), DESKTOP_DATA=()), \
                    patch.object(package_repo.subprocess, 'run') as strip:
                files, version = package_repo.desktop_files()
            self.assertTrue(version)
            self.assertNotIn('xdg-open', ' '.join(map(str, strip.call_args.args[0])))
            with tarfile.open(files[0]) as archive:
                self.assertEqual(set(archive.getnames()), {'usr/bin/cairn-compositor', 'usr/lib/cairn/xdg-open'})
                self.assertEqual(archive.extractfile('usr/lib/cairn/xdg-open').read(), source.read_bytes())
                self.assertEqual(archive.getmember('usr/lib/cairn/xdg-open').mode & 0o777, 0o755)

    def test_archive_tools_and_thunar_defaults_are_packaged(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
            root = Path(temporary)
            binary = root / 'sysroot/usr/bin/cairn-compositor'
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b'\x7fELFtest')
            for source, _, _ in package_repo.DESKTOP_DATA + (('config/base/usr/bin/xdg-open', '', 0),):
                (root / source).parent.mkdir(parents=True, exist_ok=True)
                (root / source).write_bytes((ROOT / source).read_bytes())
            with patch.multiple(package_repo, ROOT=root, WORK=root / 'build/package-manager',
                                SYSROOT_BIN=binary.parent, DESKTOP=('cairn-compositor',)), \
                    patch.object(package_repo.subprocess, 'run'):
                files, _ = package_repo.desktop_files()
            with tarfile.open(files[0]) as archive:
                for _, target, mode in package_repo.DESKTOP_DATA:
                    self.assertEqual(archive.getmember(target).mode & 0o777, mode)
                uca = archive.extractfile('usr/share/cairn/defaults/Thunar/uca.xml').read().decode()
                self.assertIn('/usr/lib/cairn/cairn-archive extract %F', uca)
                thunar = archive.extractfile('usr/share/cairn/defaults/xfce4/xfconf/xfce-perchannel-xml/thunar.xml').read().decode()
                self.assertIn('THUNAR_THUMBNAIL_MODE_ONLY_LOCAL', thunar)

    def test_hook_migrates_an_existing_unowned_opener(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
            root = Path(temporary)
            (root / 'bin').mkdir()
            (root / 'lib/cairn').mkdir(parents=True)
            opener = root / 'lib/cairn/xdg-open'
            opener.write_text('#!/bin/sh\nexit 0\n')
            opener.chmod(0o755)
            old = root / 'bin/xdg-open'
            old.write_text('old opener')
            hook = (ROOT / 'packages/cairn-desktop/cairn-desktop.install').read_text().replace('/usr/', str(root) + '/')
            for action in ['post_install', 'post_upgrade']:
                subprocess.run(['sh', '-c', hook + '\n' + action], check=True)
                self.assertTrue(old.is_symlink())
                self.assertEqual(old.resolve(), opener)
                self.assertFalse((root / 'bin/.xdg-open.nuevo').exists())


if __name__ == '__main__':
    unittest.main()
