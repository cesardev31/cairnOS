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
    p.add_argument('--check-hot-update', action='store_true')
    args = p.parse_args()
    args.docs.mkdir(parents=True, exist_ok=True)
    work = ROOT / 'build/graphics/installed-boot'
    work.mkdir(parents=True, exist_ok=True)
    image = work / 'disk.qcow2'
    image.unlink(missing_ok=True)
    subprocess.run([qemu_binary('qemu-img'), 'create', '-f', 'qcow2', '-F', 'raw', '-b', str(args.image.resolve()), str(image)], check=True)
    accel, cpu, code, variables = qemu_host()
    nvram = work / 'OVMF.fd'
    shutil.copy2(variables, nvram)
    command = [qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accel}', '-cpu', cpu,
               '-m', '4096', '-smp', '4', '-display', 'none', '-serial', 'stdio', '-monitor', 'none',
               '-no-reboot', '-drive', f'if=pflash,format=raw,readonly=on,file={code}',
               '-drive', f'if=pflash,format=raw,file={nvram}',
               '-drive', f'file={image},format=qcow2,if=virtio',
               '-nic', 'none', '-vga', 'none', '-device', 'virtio-vga']
    if args.check_hot_update:
        at=command.index('-nic')
        command[at:at+2]=['-netdev','user,id=network0,hostfwd=tcp:127.0.0.1:17824-:7823','-device','virtio-net-pci,netdev=network0']
    vm = VM(command, 'unused-validation-token')
    try:
        vm.wait('CAIRN_GREETER_READY', 120)
        reply = None
        if args.check_hot_update:
            import time
            from testbed_hot_update import upload
            conf=json.loads((ROOT/'build/secrets/devsync.json').read_text())
            token=Path(conf['token_file']).read_text().strip()
            for attempt in range(30):
                try:
                    reply=upload(['cairn-monitor'],17824,token)
                    break
                except (OSError,RuntimeError):
                    if attempt==29:raise
                    time.sleep(1)
        (args.docs / 'installed-boot.json').write_text(json.dumps({
            'passed': True, 'uefi': True, 'greeter_ready': True, 'accelerator': accel,
            'source_image': str(args.image), 'tested_copy': True, 'overlay': True, 'hot_update_authenticated': reply is not None, 'hot_update_reply': reply,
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
