#!/usr/bin/env python3
"""Arranque KVM y pruebas del sistema de rescate. Solo discos y firmware copiados al proyecto."""
import argparse
import datetime
import json
import os
from pathlib import Path
import selectors
import shutil
import subprocess
import time
import tomllib

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/boot'
IMAGES = ROOT / 'images'
DOCS = ROOT / 'docs/boot'
CONFIG = tomllib.loads((ROOT / 'config/resources.toml').read_text())['vm']


def qemu(mode, test):
    if not os.access('/dev/kvm', os.R_OK | os.W_OK):
        raise RuntimeError('KVM no está accesible. No se recurrirá a emulación TCG.')
    disk = IMAGES / 'cairn-test.qcow2'
    if not disk.exists():
        subprocess.run(['qemu-img', 'create', '-f', 'qcow2', str(disk), f'{CONFIG["disk_capacity_gib"]}G'], check=True)
    args = ['qemu-system-x86_64', '-machine', 'q35,accel=kvm', '-cpu', CONFIG['cpu'],
            '-m', str(CONFIG['memory_mib']), '-smp', str(CONFIG['vcpus']),
            '-display', 'none', '-serial', 'stdio', '-monitor', 'none', '-no-reboot',
            '-device', 'virtio-rng-pci', '-netdev', 'user,id=net0,restrict=on',
            '-device', 'virtio-net-pci,netdev=net0',
            '-drive', f'file={disk},format=qcow2,if=virtio']
    if mode == 'direct':
        args += ['-kernel', str(IMAGES / 'vmlinuz-7.3.8-cairn'),
                 '-initrd', str(IMAGES / 'initramfs.cpio.gz'), '-append',
                 'console=ttyS0,115200 rdinit=/init loglevel=4 panic=-1' + (' cairn.test=1' if test else '')]
    else:
        qmp = WORK / ('qmp-test.sock' if test else 'qmp-rescue.sock')
        qmp.unlink(missing_ok=True)
        variables = WORK / ('OVMF-test.fd' if test else 'OVMF-rescue.fd')
        shutil.copy2('/usr/share/edk2/x64/OVMF_VARS.4m.fd', variables)
        efi = WORK / ('efi-test' if test else 'efi-rescue')
        if not (efi / 'EFI/BOOT/BOOTX64.EFI').exists():
            raise RuntimeError('Primero construir los archivos UEFI: build_boot.py efi')
        args += ['-drive', 'if=pflash,format=raw,readonly=on,file=/usr/share/edk2/x64/OVMF_CODE.4m.fd',
                 '-drive', f'if=pflash,format=raw,file={variables}',
                 '-drive', f'file={IMAGES}/efi-{"test" if test else "rescue"}.img,format=raw,if=none,id=efi,snapshot=on',
                 '-device', 'virtio-blk-pci,drive=efi,bootindex=1',
                 '-qmp', f'unix:{qmp},server=on,wait=off']
    return args


def check(mode, interactive=False):
    name = mode + ('-interactive' if interactive else '-smoke')
    args = qemu(mode, not interactive)
    print('Probando:', name, flush=True)
    process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    selector = selectors.DefaultSelector()
    selector.register(process.stdout, selectors.EVENT_READ)
    started = time.monotonic()
    data = bytearray()
    log_path = DOCS / (name + '.log')
    log_path.write_bytes(b'')
    sent = False
    timed_out = False
    try:
        while process.poll() is None:
            if time.monotonic() - started > 120:
                timed_out = True
                process.kill()
                break
            for key, _ in selector.select(timeout=0.5):
                chunk = os.read(key.fileobj.fileno(), 65536)
                if chunk:
                    data.extend(chunk)
                    with log_path.open('ab') as live_log:
                        live_log.write(chunk)
            if interactive and not sent and b'cairn# ' in data:
                # Probar un shell interactivo real y terminarlo normalmente.
                process.stdin.write(b"printf 'CAIRN_INTERACTIVE_OK\\n'; uname -r; exit\n")
                process.stdin.flush()
                sent = True
            if mode == 'uefi' and b'grub> ' in data:
                process.kill()
                break
        process.wait(timeout=10)
        data.extend(process.stdout.read())
    finally:
        selector.close()
        if process.poll() is None:
            process.kill()
            process.wait()
    transcript = data.decode(errors='replace')
    (DOCS / (name + '.log')).write_text(transcript)
    markers = ['CairnOS: PID 1 en Rust', 'CAIRN_INIT_READY', 'CAIRN_SHELL_EXIT_OK', 'CAIRN_POWEROFF',
               'CAIRN_INTERACTIVE_OK' if interactive else 'CAIRN_SMOKE_OK']
    missing = [marker for marker in markers if marker not in transcript]
    failures = [text for text in ['Kernel panic', 'CAIRN_INIT_FAILED', 'CAIRN_INIT_PANIC',
                                  'job control turned off', "can't access tty", 'error:'] if text in transcript]
    passed = not missing and not failures and not timed_out and process.returncode == 0
    report = {'passed': passed, 'mode': mode, 'interactive': interactive, 'command': args,
              'returncode': process.returncode, 'timeout': timed_out, 'missing_markers': missing,
              'failures': failures, 'seconds': round(time.monotonic() - started, 2),
              'captured_at': datetime.datetime.now(datetime.timezone.utc).isoformat()}
    (DOCS / (name + '.json')).write_text(json.dumps(report, indent=2) + '\n')
    print(transcript[-2200:], flush=True)
    if not passed:
        raise RuntimeError('Falló la prueba ' + name + '; revisar ' + str(DOCS / (name + '.json')))
    print('Correcto:', name, flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('action', choices=['test', 'run'])
    parser.add_argument('--uefi', action='store_true')
    args = parser.parse_args()
    DOCS.mkdir(exist_ok=True)
    if args.action == 'test':
        if not args.uefi:
            check('direct')
            check('direct', interactive=True)
        check('uefi')
        check('uefi', interactive=True)
    else:
        print('Consola CairnOS. Escribe exit para apagar la VM.', flush=True)
        subprocess.run(qemu('uefi' if args.uefi else 'direct', False), check=True)


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
