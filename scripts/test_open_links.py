#!/usr/bin/env python3
"""Prueba el recorrido de autenticación sin abrir un navegador ni usar la red."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent


class OpenLinks(unittest.TestCase):
    def test_authentication_uses_cairn_and_preserves_url(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            config = work / 'cairn'
            config.mkdir()
            (config / 'desktop.conf').write_text('browser=com.brave.Browser\n')
            runner = work / 'runner'
            runner.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n')
            runner.chmod(0o755)
            # Sustituye solo el destino de exec por un capturador de argumentos.
            source = (ROOT / 'config/base/usr/bin/xdg-open').read_text()
            source = source.replace('/usr/bin/cairn', '/bin/sh ' + str(runner))
            script = work / 'xdg-open'
            script.write_text(source)
            env = {**os.environ, 'XDG_CONFIG_HOME': str(work)}
            url = 'https://github.com/login/device?x=1&return_to=%2Fsettings'
            result = subprocess.run(['sh', str(script), url], env=env, text=True, capture_output=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.splitlines(), ['run', 'com.brave.Browser', url])
            (config / 'desktop.conf').write_text('browser=invalid;command\n')
            result = subprocess.run(['sh', str(script), url], env=env, text=True, capture_output=True)
            self.assertEqual(result.returncode, 3)


if __name__ == '__main__':
    unittest.main()
