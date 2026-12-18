#!/usr/bin/env python3
"""Prueba de Bluetooth en la máquina de prueba, con controladores simulados.

El kernel del banco de pruebas (`build_boot.py wifi-testbed-kernel`) añade el
controlador virtual del kernel (vhci). `btvirt`, el emulador de BlueZ compilado
solo para esta prueba, crea dos controladores que se ven entre sí: `hci0` es el
del equipo y `hci1` hace de dispositivo cercano («Cairn prueba»).

Comprueba: el bus del sistema y bluetoothd arrancan con el init, el firmware de
los adaptadores reales está en la imagen, PipeWire trae el módulo de audio
Bluetooth, y desde Ajustes con el ratón: ver el dispositivo, emparejarlo, apagar
y encender Bluetooth y olvidarlo.

- `tools`: compila `btvirt` desde las fuentes verificadas de BlueZ.
- sin argumentos: compila la herramienta y ejecuta la prueba.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/bluetooth-testbed'
KERNEL = ROOT / 'build/kernel-wifi-testbed/vmlinuz'
DOCS = ROOT / 'docs/bluetooth'
BTVIRT = WORK / 'btvirt'
TESTS = '/usr/libexec/cairn-tests'
NAME = 'Cairn prueba'
# Contenido de la ventana de Ajustes al abrirse (980×660), como en testbed_region.
X, Y = 72, 146
# Sección Bluetooth: interruptor y primera fila de la lista (ver paint_bluetooth).
TOGGLE = (X + 278 + 660 - 36, Y + 72 + 30)
FIRST_ROW = (X + 278 + 200, Y + 197)
FORGET = (X + 278 + 660 - 16 - 34, Y + 197)


def tools():
    sys.path.insert(0, str(Path(__file__).parent))
    from bootstrap import TARGET, target_env
    source = WORK / 'bluez'
    shutil.rmtree(source, ignore_errors=True)
    WORK.mkdir(parents=True, exist_ok=True)
    # Copia aparte de las fuentes verificadas: el BlueZ del sistema no cambia.
    shutil.copytree(ROOT / 'build/graphics/sources/bluez-5.88', source, symlinks=True)
    env = target_env()
    env['PATH'] = str(ROOT / 'build/toolchain/bin') + ':' + os.environ['PATH']
    subprocess.run([source / 'configure', f'--host={TARGET}', '--build=x86_64-pc-linux-gnu', '--prefix=/usr',
                    '--enable-testing', '--disable-systemd', '--disable-manpages', '--disable-client',
                    '--disable-tools', '--disable-obex', '--disable-mesh', '--disable-midi', '--disable-cups',
                    '--disable-udev', '--disable-monitor', '--disable-datafiles'],
                   cwd=source, env=env, check=True, stdout=subprocess.DEVNULL)
    subprocess.run(['make', '-j4', 'emulator/btvirt'], cwd=source, env=env, check=True, stdout=subprocess.DEVNULL)
    shutil.copy2(source / 'emulator/btvirt', BTVIRT)
    shutil.rmtree(source)


def main():
    if sys.argv[1:] == ['tools']:
        tools()
        return
    from platform_tools import run_linux
    from testbed_session import Session
    if not KERNEL.exists():
        raise SystemExit('Construye primero `build_boot.py wifi-testbed-kernel`')
    if not BTVIRT.exists():
        run_linux(['python3', str(Path(__file__).resolve()), 'tools'], check=True)
    DOCS.mkdir(parents=True, exist_ok=True)
    WORK.mkdir(parents=True, exist_ok=True)
    (WORK / 'devices.sh').write_text(f'''#!/bin/sh
# Dos controladores simulados; hci1 hace de dispositivo visible y emparejable.
{TESTS}/btvirt -l2 >/tmp/btvirt.log 2>&1 &
for i in $(seq 50); do test -e /sys/class/bluetooth/hci1 && break; sleep .2; done
sleep 2
set_prop() {{ dbus-send --system --print-reply --dest=org.bluez /org/bluez/hci1 org.freedesktop.DBus.Properties.Set string:org.bluez.Adapter1 "string:$1" "$2" >/dev/null; }}
set_prop Alias "variant:string:{NAME}"
set_prop Powered variant:boolean:true
set_prop Pairable variant:boolean:true
set_prop DiscoverableTimeout variant:uint32:0
set_prop Discoverable variant:boolean:true
echo CAIRN_BT_"READY"
''')
    files = {f'{TESTS}/btvirt': BTVIRT, f'{TESTS}/devices.sh': WORK / 'devices.sh'}
    checks = {}
    log = []
    error = None
    with Session('bluetooth', files, kernel=KERNEL, ram='4096') as s:
        def run(command, timeout=60):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out

        def waits(command, timeout=30):
            end = time.monotonic() + timeout
            while time.monotonic() < end:
                if run(command)[0] == 0:
                    return True
                time.sleep(1)
            return False

        def bluez(path, interface, name):
            return run(f'dbus-send --system --print-reply --dest=org.bluez {path} org.freedesktop.DBus.Properties.Get '
                       f'string:{interface} string:{name} 2>&1')[1]

        try:
            checks['system_bus'] = waits('test -S /run/dbus/system_bus_socket', 20)
            # /proc no enseña los procesos de root a una cuenta: se pregunta al bus.
            checks['bluetoothd_running'] = waits('dbus-send --system --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus '
                                                 'org.freedesktop.DBus.NameHasOwner string:org.bluez | grep -q true', 20)
            s.send('sudo sh -c \'test "$(cat /run/cairn/bluetooth.pid)" = "$(pgrep -x bluetoothd)" && echo CAIRN_BT_"FROM_INIT"\'; echo CAIRN_BT_"ASKED"')
            s.expect('[Cc]ontraseña|[Pp]assword'); s.send(s.password)
            checks['bluetoothd_from_init'] = b'CAIRN_BT_FROM_INIT' in s.expect('CAIRN_BT_(FROM_INIT|ASKED)', 20).group(0)
            # Los avisos de bluetoothd no llevan rutas del equipo que compiló.
            checks['no_build_paths'] = run('grep -ac /home/ /usr/lib/bluetooth/bluetoothd')[1].strip().endswith('0')
            checks['firmware_intel'] = run('ls /usr/lib/firmware/intel/ibt-0040-0041.sfi.xz /usr/lib/firmware/intel/ibt-17-16-1.sfi.xz')[0] == 0
            checks['firmware_realtek'] = run('ls /usr/lib/firmware/rtl_bt/rtl8761bu_fw.bin.xz')[0] == 0
            checks['pipewire_bluetooth_audio'] = run('ls /usr/lib/spa-0.2/bluez5/libspa-bluez5.so')[0] == 0
            # sudo recuerda la contraseña de antes.
            s.send(f'sudo sh {TESTS}/devices.sh')
            s.expect('CAIRN_BT_READY', 40)
            checks['two_adapters'] = waits('test -e /sys/class/bluetooth/hci0 && test -e /sys/class/bluetooth/hci1', 10)
            address = bluez('/org/bluez/hci1', 'org.bluez.Adapter1', 'Address').split('"')[-2]
            device = '/org/bluez/hci0/dev_' + address.replace(':', '_')
            log.append(f'Dispositivo de prueba: {device}\n')
            s.desktop()
            s.run('printf bluetooth > $XDG_RUNTIME_DIR/cairn-settings.section; cairn-settings >/tmp/settings.log 2>&1 &')
            time.sleep(6)
            checks['adapter_powered_on'] = 'true' in bluez('/org/bluez/hci0', 'org.bluez.Adapter1', 'Powered') or (
                s.click(*TOGGLE, pause=3) or waits(f'dbus-send --system --print-reply --dest=org.bluez /org/bluez/hci0 org.freedesktop.DBus.Properties.Get string:org.bluez.Adapter1 string:Powered | grep -q true', 15))
            checks['searching'] = waits('dbus-send --system --print-reply --dest=org.bluez /org/bluez/hci0 org.freedesktop.DBus.Properties.Get string:org.bluez.Adapter1 string:Discovering | grep -q true', 20)
            checks['device_seen'] = waits(f'dbus-send --system --print-reply --dest=org.bluez {device} org.freedesktop.DBus.Properties.Get string:org.bluez.Device1 string:Name | grep -q "{NAME}"', 40)
            time.sleep(4)  # Ajustes refresca cada 1,5 s
            s.shot(DOCS / 'ajustes-cerca.png')
            s.click(*FIRST_ROW, pause=2)
            checks['paired_from_settings'] = waits(f'dbus-send --system --print-reply --dest=org.bluez {device} org.freedesktop.DBus.Properties.Get string:org.bluez.Device1 string:Paired | grep -q true', 60)
            checks['trusted'] = 'true' in bluez(device, 'org.bluez.Device1', 'Trusted')
            time.sleep(4)
            s.shot(DOCS / 'ajustes-emparejado.png')
            checks['settings_asked_pairing'] = run('grep -q \'"order":"Pair(\' /tmp/settings.log')[0] == 0
            s.click(*TOGGLE, pause=3)
            checks['turns_off'] = waits('dbus-send --system --print-reply --dest=org.bluez /org/bluez/hci0 org.freedesktop.DBus.Properties.Get string:org.bluez.Adapter1 string:Powered | grep -q false', 15)
            s.click(*TOGGLE, pause=3)
            checks['turns_on'] = waits('dbus-send --system --print-reply --dest=org.bluez /org/bluez/hci0 org.freedesktop.DBus.Properties.Get string:org.bluez.Adapter1 string:Powered | grep -q true', 15)
            time.sleep(4)
            s.click(*FORGET, pause=3)
            checks['forgotten'] = waits(f'! dbus-send --system --print-reply --dest=org.bluez {device} org.freedesktop.DBus.Properties.Get string:org.bluez.Device1 string:Paired 2>/dev/null | grep -q true', 20)
            s.shot(DOCS / 'ajustes-olvidado.png')
            run('cat /tmp/settings.log | grep bluetooth | tail -20')
        except Exception as e:  # noqa: BLE001 - se informa al final con lo ya comprobado
            error = e
            checks['finished'] = False
        log.append(s.transcript[-6000:])
    (DOCS / 'testbed.log').write_text('\n'.join(log))
    passed = bool(checks) and all(checks.values())
    (DOCS / 'testbed.json').write_text(json.dumps({'passed': passed, 'kernel': 'build_boot.py wifi-testbed-kernel',
                                                   'controllers': 'btvirt -l2', 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit(f'Falló: {error or [k for k, v in checks.items() if not v]}')
    print('Bluetooth: correcto.')


if __name__ == '__main__':
    main()
