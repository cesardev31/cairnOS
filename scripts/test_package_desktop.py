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

    def test_archive_tools_and_files_entry_are_packaged(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
            root = Path(temporary)
            binary = root / 'sysroot/usr/bin/cairn-compositor'
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b'\x7fELFtest')
            for source, _, _ in package_repo.DESKTOP_DATA + (('config/base/usr/bin/xdg-open', '', 0),):
                (root / source).parent.mkdir(parents=True, exist_ok=True)
                # Lo compilado no está en todos los equipos y aquí solo importan la ruta
                # y los permisos; lo que sí está en git se copia y debe existir.
                compiled = source.startswith('sysroot/')
                (root / source).write_bytes(b'compilado' if compiled else (ROOT / source).read_bytes())
            with patch.multiple(package_repo, ROOT=root, WORK=root / 'build/package-manager',
                                SYSROOT_BIN=binary.parent, DESKTOP=('cairn-compositor',)), \
                    patch.object(package_repo.subprocess, 'run'):
                files, _ = package_repo.desktop_files()
            with tarfile.open(files[0]) as archive:
                for _, target, mode in package_repo.DESKTOP_DATA:
                    self.assertEqual(archive.getmember(target).mode & 0o777, mode)
                entry = archive.extractfile('usr/share/cairn/defaults/applications/org.cairnos.Files.desktop').read().decode()
                self.assertIn('Exec=/usr/bin/cairn-files %U', entry)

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

    def test_hook_moves_the_terminal_to_the_packaged_one(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
            root = Path(temporary)
            (root / 'bin').mkdir()
            (root / 'lib/cairn').mkdir(parents=True)
            packaged = root / 'lib/cairn/foot'
            packaged.write_text('#!/bin/sh\nexit 0\n')
            packaged.chmod(0o755)
            (root / 'bin/foot').write_text('foot de la imagen')
            hook = (ROOT / 'packages/cairn-desktop/cairn-desktop.install').read_text().replace('/usr/', str(root) + '/')
            subprocess.run(['sh', '-c', hook + '\nlink_program foot'], check=True)
            self.assertEqual((root / 'bin/foot').resolve(), packaged)

    def installed_with_thunar(self, root):
        """Un equipo como los instalados antes del explorador propio, con vecinos parecidos."""
        gone = ['usr/bin/thunar', 'usr/bin/Thunar', 'usr/bin/exo-open', 'usr/lib/libthunarx-3.so.0', 'usr/lib/libexo-2.so',
                'usr/lib/libxfce4util.so.7.0.0', 'usr/lib/thunarx-3/thunar-uca.so', 'usr/lib/xfce4/xfconf/xfconfd',
                'usr/share/applications/thunar.desktop', 'usr/share/dbus-1/services/org.xfce.Thunar.FileManager1.service',
                'usr/share/locale/es/LC_MESSAGES/thunar.mo', 'usr/share/icons/hicolor/48x48/apps/org.xfce.thunar.png',
                'usr/share/Thunar/sendto/thunar-sendto-email.desktop', 'usr/include/xfce4/libxfce4util/xfce-utf8.h']
        kept = ['usr/lib/libgtk-3.so.0', 'usr/lib/libexpat.so.1', 'usr/bin/xdg-open', 'usr/share/locale/es/LC_MESSAGES/gtk30.mo',
                'usr/share/applications/org.cairnos.Notes.desktop', 'usr/share/icons/hicolor/48x48/apps/otra.png',
                'usr/share/dbus-1/services/org.freedesktop.portal.Desktop.service']
        for name in gone + kept:
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(name)
        hook = (ROOT / 'packages/cairn-desktop/cairn-desktop.install').read_text()
        hook = hook.replace('/usr/', f'{root}/usr/').replace('/etc/', f'{root}/etc/')
        return gone, kept, hook

    def test_hook_retires_thunar_only_when_the_new_explorer_is_there(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
            root = Path(temporary)
            gone, kept, hook = self.installed_with_thunar(root)

            def retire():
                subprocess.run(['sh', '-c', hook + '\nretire_thunar'], check=True)

            retire()
            self.assertTrue(all((root / name).exists() for name in gone), 'sin sustituto no se quita nada')
            (root / 'usr/bin/cairn-files').write_text('#!/bin/sh\n')
            (root / 'usr/bin/cairn-files').chmod(0o755)
            retire()
            self.assertEqual([name for name in gone if (root / name).exists()], [])
            self.assertEqual([name for name in kept if not (root / name).exists()], [])
            self.assertFalse((root / 'usr/lib/xfce4').exists())
            retire()

    def test_hook_keeps_thunar_settings_somebody_changed(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
            root = Path(temporary)
            _, _, hook = self.installed_with_thunar(root)
            (root / 'usr/bin/cairn-files').write_text('#!/bin/sh\n')
            (root / 'usr/bin/cairn-files').chmod(0o755)
            own = root / 'etc/xdg/Thunar/uca.xml'
            own.parent.mkdir(parents=True)
            own.write_text('cambio propio')
            subprocess.run(['sh', '-c', hook + '\nretire_thunar'], check=True)
            self.assertEqual(own.read_text(), 'cambio propio')

    def test_hook_points_the_files_entry_to_the_new_explorer(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as temporary:
            root = Path(temporary)
            _, _, hook = self.installed_with_thunar(root)
            entry = root / 'usr/share/applications/org.cairnos.Files.desktop'
            entry.write_text('Exec=thunar %U')
            default = root / 'usr/share/cairn/defaults/applications/org.cairnos.Files.desktop'
            default.parent.mkdir(parents=True)
            default.write_text('Exec=/usr/bin/cairn-files %U')
            subprocess.run(['sh', '-c', hook + '\nfile_manager'], check=True)
            self.assertEqual(entry.read_text(), 'Exec=/usr/bin/cairn-files %U')
            self.assertEqual(entry.stat().st_mode & 0o777, 0o644)

    def test_hook_replaces_an_older_shipped_default(self):
        # La lista se comprueba con la función real y un sha256sum simulado.
        hook = (ROOT / 'packages/cairn-desktop/cairn-desktop.install').read_text()
        older = '4ceed8f381d9b754f163dfa5b1d77a3607356d56da62ea201ff3ec428c06e3a9'
        for known, code in ((older, 0), ('0' * 64, 1)):
            script = f"{hook}\nsha256sum() {{ echo '{known}  -'; }}\nshipped_default /dev/null"
            self.assertEqual(subprocess.run(['sh', '-c', script]).returncode, code)


if __name__ == '__main__':
    unittest.main()
