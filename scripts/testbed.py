#!/usr/bin/env python3
"""Banco de pruebas de arranque y sistema persistente."""
import argparse
import datetime
import hashlib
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
DOCS = ROOT / 'docs/testbed'
RESOURCES = tomllib.loads((ROOT / 'config/resources.toml').read_text())
CONFIG = RESOURCES['testbed']
KERNEL = IMAGES / f"vmlinuz-{RESOURCES['boot']['kernel_release']}"


def qemu_binary(name):
    preferred = Path('/usr/local/bin') / name
    return str(preferred if preferred.exists() else (shutil.which(name) or preferred))


def qemu_host():
    if shutil.which('uname') and subprocess.check_output(['uname', '-s'], text=True).strip() == 'Darwin':
        accelerator, cpu = CONFIG['accelerator_macos'], CONFIG['cpu_macos']
        firmware = Path('/usr/local/share/qemu')
        code = firmware / 'edk2-x86_64-code.fd'
        if not code.exists():
            code = Path('/opt/homebrew/share/qemu/edk2-x86_64-code.fd')
        if not code.exists():
            raise RuntimeError('No se encontró firmware UEFI x86_64 de QEMU en la instalación local.')
        source_code = code
        source_vars = code.parent / 'edk2-i386-vars.fd'
        if not source_vars.exists():
            raise RuntimeError('No se encontró el almacén de variables UEFI de QEMU.')
        copied = WORK / 'OVMF_CODE.fd'
        copied_vars = WORK / 'OVMF_VARS.fd'
        if not copied.exists():
            shutil.copy2(code, copied)
        if not copied_vars.exists():
            shutil.copy2(source_vars, copied_vars)
        DOCS.mkdir(exist_ok=True)
        version = subprocess.check_output([qemu_binary('qemu-system-x86_64'), '--version'], text=True).splitlines()[0]
        firmware_record = {'code_source': str(source_code), 'code_copy': str(copied),
                           'code_sha256': hashlib.sha256(copied.read_bytes()).hexdigest(),
                           'variables_source': str(source_vars), 'variables_copy': str(copied_vars),
                           'variables_sha256': hashlib.sha256(copied_vars.read_bytes()).hexdigest(),
                           'qemu': version, 'accelerator': accelerator}
        (DOCS / 'firmware.json').write_text(json.dumps(firmware_record, indent=2) + '\n')
        code, vars_file = copied, copied_vars
    else:
        accelerator, cpu = CONFIG['accelerator_linux'], CONFIG['cpu_linux']
        if not os.access('/dev/kvm', os.R_OK | os.W_OK):
            raise RuntimeError('KVM no está accesible. No se recurrirá a emulación TCG.')
        code, vars_file = Path('/usr/share/edk2/x64/OVMF_CODE.4m.fd'), Path('/usr/share/edk2/x64/OVMF_VARS.4m.fd')
    return accelerator, cpu, code, vars_file


GRUBENV = b'# GRUB Environment Block\n'


def serial_console(image, scan=4 * 1024**3):
    """Pide la consola serie en el `grubenv` de una imagen de disco o ISO.

    El sistema arranca con la pantalla como consola; el banco de pruebas lee sus
    marcas por el puerto serie. Cada bloque mide siempre 1024 bytes: se reescribe
    en su sitio, sin tocar el sistema de archivos. Se cambian todas las copias (una
    ISO lleva una en su sistema de archivos y otra en la partición EFI). Devuelve
    'estaba', 'añadida' o None si la imagen no tiene grubenv.
    """
    line = b'cairn_console=ttyS0\n'
    chunk = 64 * 1024**2
    found = []
    with open(image, 'r+b') as stream:
        offset = 0
        while offset < scan:
            stream.seek(offset)
            data = stream.read(chunk + 1024)
            if not data:
                break
            at = data.find(GRUBENV)
            while 0 <= at < chunk:
                block = data[at:at + 1024]
                # Un grubenv de verdad: texto y relleno '#' hasta el final (el
                # binario de GRUB también contiene la firma).
                valid = len(block) == 1024 and block.endswith(b'#') and all(9 < b < 127 for b in block)
                if valid:
                    if line in block:
                        found.append('estaba')
                    else:
                        end = block.index(b'#', len(GRUBENV))
                        body = block[:end] + line
                        if len(body) > 1024:
                            raise RuntimeError('grubenv lleno')
                        stream.seek(offset + at)
                        stream.write(body + b'#' * (1024 - len(body)))
                        found.append('añadida')
                at = data.find(GRUBENV, at + 1)
            offset += chunk
    if not found:
        return None
    return 'añadida' if 'añadida' in found else 'estaba'


def qemu(mode, test, profile="rescue"):
    accelerator, cpu, code, vars_file = qemu_host()
    disk = IMAGES / 'cairn-test.qcow2'
    if not disk.exists():
        qemu_img = qemu_binary('qemu-img')
        subprocess.run([qemu_img, 'create', '-f', 'qcow2', str(disk), f'{CONFIG["disk_capacity_gib"]}G'], check=True)
    args = [qemu_binary('qemu-system-x86_64'), '-machine', f'q35,accel={accelerator}', '-cpu', cpu,
            '-m', str(CONFIG['memory_mib']), '-smp', str(CONFIG['vcpus']),
            '-display', 'none', '-serial', 'stdio', '-monitor', 'none', '-no-reboot',
            '-device', 'virtio-rng-pci', '-netdev', 'user,id=net0,restrict=on',
            '-device', 'virtio-net-pci,netdev=net0',
            '-drive', f'file={disk},format=qcow2,if=virtio']
    if mode == 'direct':
        args += ['-kernel', str(KERNEL),
                 '-initrd', str(IMAGES / 'initramfs.cpio.gz'), '-append',
                 'console=ttyS0,115200 rdinit=/init loglevel=4 panic=-1' + (' cairn.test=1' if test else '')]
    else:
        qmp = WORK / ('qmp-test.sock' if test else 'qmp-rescue.sock')
        qmp.unlink(missing_ok=True)
        variables = WORK / ('OVMF-test.fd' if test else 'OVMF-rescue.fd')
        if vars_file is not None:
            shutil.copy2(vars_file, variables)
        media = ('base-test' if test else 'base') if profile == 'base' else ('test' if test else 'rescue')
        efi = WORK / ('efi-' + media)
        if not (efi / 'EFI/BOOT/BOOTX64.EFI').exists():
            raise RuntimeError('Primero construir los archivos UEFI: build_boot.py efi')
        args += ['-drive', f'if=pflash,format=raw,readonly=on,file={code}',
                 '-drive', f'if=pflash,format=raw,file={variables}',
                 '-drive', f'file={IMAGES}/efi-{media}.img,format=raw,if=none,id=efi,snapshot=on',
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
    log_path = WORK / 'testbed-logs' / (name + '.log')
    log_path.parent.mkdir(parents=True, exist_ok=True)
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
    log_path.write_text(transcript)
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
    parser.add_argument('suite', nargs='?', choices=['boot', 'base'], default='boot')
    parser.add_argument('action', choices=['test', 'run'])
    parser.add_argument('--uefi', action='store_true')
    args = parser.parse_args()
    if args.suite == 'base':
        import sys
        sys.argv = ['testbed.py', args.action] + (['--uefi'] if args.uefi else [])
        from testbed_base import main as base_main
        base_main()
        return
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
