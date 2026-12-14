"""Run filesystem and cross toolchain utilities on the Linux builder when needed."""
import os
from pathlib import Path
import platform
import subprocess

ROOT = Path(__file__).resolve().parent.parent


def run_linux(args, **kwargs):
    command = list(map(str, args))
    if platform.system() == 'Darwin':
        command.insert(0, str(ROOT / 'scripts/in_builder.sh'))
    return subprocess.run(command, **kwargs)
