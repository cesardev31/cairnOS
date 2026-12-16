#!/usr/bin/env python3
"""Comprueba por UEFI una copia del disco instalado hasta el inicio de sesión."""
import argparse
import json
import shutil
import subprocess
from pathlib import Path
from testbed import qemu_host, qemu_binary
from testbed_install import VM

ROOT = Path(__file__).resolve().parent.parent

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--image', type=Path, required=True)
    p.add_argument('--docs', type=Path, required=True)
    args = p.parse_args()
    args.docs.mkdir(parents=True, exist_ok=True)
    work = ROOT / 'build/graphics/installed-boot'
    work.mkdir(parents=True, exist_ok=True)
    image = work / 'disk.img'
    subprocess.run(['cp', '--reflink=auto', '--sparse=always', str(args.image), str(image)], check=True)
    accel, cpu, code, variables = qemu_host()
    nvram = work / 'OVMF.fd'
    shutil.copy2(variables, nvram)
    command = [qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accel}', '-cpu', cpu,
               '-m', '4096', '-smp', '4', '-display', 'none', '-serial', 'stdio', '-monitor', 'none',
               '-no-reboot', '-drive', f'if=pflash,format=raw,readonly=on,file={code}',
               '-drive', f'if=pflash,format=raw,file={nvram}',
               '-drive', f'file={image},format=raw,if=virtio',
               '-nic', 'none', '-vga', 'none', '-device', 'virtio-vga']
    vm = VM(command, 'unused-validation-token')
    try:
        vm.wait('CAIRN_GREETER_READY', 120)
        (args.docs / 'installed-boot.json').write_text(json.dumps({
            'passed': True, 'uefi': True, 'greeter_ready': True, 'accelerator': accel,
            'source_image': str(args.image), 'tested_copy': True,
        }, indent=2) + '\n')
        print('UEFI: pantalla de inicio de sesión lista')
    finally:
        if vm.p.poll() is None:
            vm.p.terminate()
        try:
            vm.p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            vm.p.kill()
            vm.p.wait()
        vm.data.extend(vm.p.stdout.read())
        (args.docs / 'installed-boot.log').write_text(vm.clean())
        image.unlink(missing_ok=True)

if __name__ == '__main__':
    main()
