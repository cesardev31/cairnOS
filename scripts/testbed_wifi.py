#!/usr/bin/env python3
"""Prueba del Wi-Fi en la máquina de prueba, con radios simuladas.

El kernel del banco de pruebas (`build_boot.py wifi-testbed-kernel`) añade
`mac80211_hwsim`: tres radios en la VM. `wlan0` es el adaptador del sistema y lo
maneja `cairn-wifi`; `wlan1` y `wlan2` hacen de puntos de acceso con un
wpa_supplicant aparte, compilado con modo AP solo para esta prueba (el del
sistema no lo lleva). Un servidor DHCP mínimo (`tests/wifi-dhcp.c`) da dirección
en la red WPA2.

Comprueba: detectar el adaptador, ver las redes, rechazar una contraseña mala
sin guardarla, conectar por WPA2 con DHCP y DNS, conectar por WPA3 (SAE),
reconectar tras reiniciar el servicio, apagar y encender la radio, olvidar la
red y elegirla desde Ajustes con el ratón y el teclado.

- `tools`: compila el punto de acceso y el servidor DHCP (en el contenedor en macOS).
- sin argumentos: compila las herramientas y ejecuta la prueba.
"""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / 'build/wifi-testbed'
KERNEL = ROOT / 'build/kernel-wifi-testbed/vmlinuz'
DOCS = ROOT / 'docs/wifi'
AP = WORK / 'wifi-ap'
DHCP = WORK / 'wifi-dhcp'
TESTS = '/usr/libexec/cairn-tests'
WPA2 = 'Cairn Casa'
WPA3 = 'Cairn Seis'
WPA2_KEY = 'montana-alpina-27'
WPA3_KEY = 'lago-azul-de-noche'
# Fila de «Cairn Casa» en Ajustes > Red, a 1280x800; al elegirla se escribe la contraseña.
NETWORK_ROW = (600, 430)


def tools():
    sys.path.insert(0, str(Path(__file__).parent))
    from bootstrap import target_env
    WORK.mkdir(parents=True, exist_ok=True)
    env = target_env()
    gcc = ROOT / 'build/toolchain/bin/x86_64-cairn-linux-gnu-gcc'
    subprocess.run([gcc, f'--sysroot={ROOT / "sysroot"}', '-O2', '-g0', '-static', ROOT / 'tests/wifi-dhcp.c', '-o', DHCP], check=True)
    # Copia aparte de las fuentes verificadas: el wpa_supplicant del sistema no cambia.
    source = WORK / 'wpa_supplicant'
    shutil.rmtree(source, ignore_errors=True)
    shutil.copytree(ROOT / 'build/base/sources/wpa_supplicant-2.12.2', source, symlinks=True)
    (source / 'wpa_supplicant/.config').write_text('\n'.join([
        'CONFIG_DRIVER_NL80211=y', 'CONFIG_LIBNL32=y', 'CONFIG_CTRL_IFACE=y', 'CONFIG_BACKEND=file',
        'CONFIG_TLS=openssl', 'CONFIG_SAE=y', 'CONFIG_AP=y', 'CONFIG_IEEE80211AC=y', 'CONFIG_IEEE80211AX=y']) + '\n')
    env['EXTRA_CFLAGS'] = '-fPIE'
    env['LDFLAGS'] = '-Wl,-z,relro,-z,now -pie'
    subprocess.run(['make', '-C', 'wpa_supplicant', '-j4', 'wpa_supplicant', f'CC={env["CC"]}'], cwd=source, env=env,
                   check=True, stdout=subprocess.DEVNULL)
    shutil.copy2(source / 'wpa_supplicant/wpa_supplicant', AP)
    shutil.rmtree(source)


def access_points():
    """Configuración y guion de root que levantan los dos puntos de acceso."""
    WORK.mkdir(parents=True, exist_ok=True)
    common = 'ctrl_interface=/run/wifi-ap\nap_scan=2\n'
    (WORK / 'ap-wpa2.conf').write_text(common + f'network={{\n mode=2\n ssid="{WPA2}"\n frequency=2437\n'
                                       f' key_mgmt=WPA-PSK\n proto=RSN\n pairwise=CCMP\n psk="{WPA2_KEY}"\n}}\n')
    (WORK / 'ap-wpa3.conf').write_text(common + f'sae_pwe=2\nnetwork={{\n mode=2\n ssid="{WPA3}"\n frequency=2462\n'
                                       f' key_mgmt=SAE\n ieee80211w=2\n proto=RSN\n pairwise=CCMP\n sae_password="{WPA3_KEY}"\n}}\n')
    (WORK / 'ap.sh').write_text(f'''#!/bin/sh
# Puntos de acceso de la prueba; fuera del alcance de dhcpcd.
dhcpcd -x wlan1 2>/dev/null; dhcpcd -x wlan2 2>/dev/null
ip link set wlan1 up; ip link set wlan2 up
ip addr add 10.77.0.1/24 dev wlan1
{TESTS}/wifi-ap -B -D nl80211 -i wlan1 -c {TESTS}/ap-wpa2.conf
{TESTS}/wifi-ap -B -D nl80211 -i wlan2 -c {TESTS}/ap-wpa3.conf
touch /tmp/dhcp.log; chmod 644 /tmp/dhcp.log
{TESTS}/wifi-dhcp wlan1 10.77.0.1 10.77.0.50 >>/tmp/dhcp.log 2>&1 &
echo CAIRN_AP_"READY"
''')


def main():
    if sys.argv[1:] == ['tools']:
        tools()
        return
    from platform_tools import run_linux
    from testbed_session import Session
    if not KERNEL.exists():
        raise SystemExit('Construye primero `build_boot.py wifi-testbed-kernel`')
    run_linux(['python3', str(Path(__file__).resolve()), 'tools'], check=True)
    access_points()
    DOCS.mkdir(parents=True, exist_ok=True)
    files = {f'{TESTS}/wifi-ap': AP, f'{TESTS}/wifi-dhcp': DHCP, f'{TESTS}/ap.sh': WORK / 'ap.sh',
             f'{TESTS}/ap-wpa2.conf': WORK / 'ap-wpa2.conf', f'{TESTS}/ap-wpa3.conf': WORK / 'ap-wpa3.conf'}
    modes = {f'{TESTS}/ap-wpa2.conf': 0o100600, f'{TESTS}/ap-wpa3.conf': 0o100600}
    checks = {}
    log = []
    error = None
    with Session('wifi', files, file_modes=modes, kernel=KERNEL, append='mac80211_hwsim.radios=3') as s:
        def run(command, timeout=60):
            code, out = s.run(command, timeout)
            log.append(f'$ {command}\n{out}(código {code})\n')
            return code, out

        def state():
            return run('cairn-wifi state')[1]

        def waits(command, timeout=30):
            end = time.monotonic() + timeout
            while time.monotonic() < end:
                if run(command)[0] == 0:
                    return True
                time.sleep(1)
            return False

        try:
            checks['adapter'] = waits('cairn-wifi state | grep -qv "no tiene adaptador"', 40)
            s.send(f'sudo sh {TESTS}/ap.sh')
            s.expect('[Cc]ontraseña|[Pp]assword'); s.send(s.password)
            s.expect('CAIRN_AP_READY', 30)
            time.sleep(3)
            checks['networks_listed'] = waits(f'cairn-wifi list | grep -q "{WPA2}" && cairn-wifi list | grep -q "{WPA3}"', 60)
            run('cairn-wifi list')
            code, out = run(f'printf "%s\\n" "clave-equivocada" | cairn-wifi connect "{WPA2}"', 90)
            checks['wrong_password_rejected'] = code != 0 and 'contraseña no es correcta' in out
            checks['wrong_password_not_saved'] = run(f'cairn-wifi list | grep "{WPA2}" | grep -q guardada')[0] != 0
            code, out = run(f'printf "%s\\n" "{WPA2_KEY}" | cairn-wifi connect "{WPA2}"', 90)
            checks['wpa2_connected'] = code == 0 and f'Conectado a «{WPA2}»' in out
            checks['dhcp_address'] = waits('ip -4 addr show wlan0 | grep -q 10.77.0.50', 40)
            checks['dns_from_wifi'] = waits('grep -q "nameserver 10.77.0.1" /etc/resolv.conf', 20)
            checks['network_ready_lists_wifi'] = waits('grep -q wlan0 /run/network.ready', 20)
            checks['lease_from_access_point'] = waits('grep -q CAIRN_WIFI_DHCP_ACK /tmp/dhcp.log', 20)
            checks['default_route_by_wifi'] = waits('ip route show default | grep -q "via 10.77.0.1 dev wlan0"', 20)
            checks['password_not_readable'] = run('cat /var/lib/cairn/wifi/networks.conf')[0] != 0
            # El init vuelve a lanzar el servicio y la red guardada se conecta sola.
            s.send('sudo pkill -x cairn-wifi')
            s.expect('[Cc]ontraseña|[Pp]assword|cairn\\$ ', 10)
            if 'cairn$' not in s.data[s.pos - 8:s.pos].decode(errors='replace'):
                s.send(s.password)
            time.sleep(3)
            checks['reconnects_after_restart'] = waits(f'cairn-wifi state | grep -q "Conectado a «{WPA2}»"', 60)
            code, out = run(f'printf "%s\\n" "{WPA3_KEY}" | cairn-wifi connect "{WPA3}"', 90)
            checks['wpa3_connected'] = code == 0 and f'Conectado a «{WPA3}»' in out
            run('cairn-wifi off')
            checks['turns_off'] = waits('cairn-wifi state | grep -q "Wi-Fi apagado"', 20) and waits('! ip -4 addr show wlan0 | grep -q inet', 20)
            run('cairn-wifi on')
            checks['turns_on_and_reconnects'] = waits('cairn-wifi state | grep -q "Conectado a"', 90)
            run(f'cairn-wifi forget "{WPA3}"')
            run(f'cairn-wifi forget "{WPA2}"')
            checks['forgotten'] = waits(f'cairn-wifi list | grep "Cairn" | grep -vq guardada && ! cairn-wifi list | grep -q guardada', 30)
            checks['disconnected_after_forget'] = waits('cairn-wifi state | grep -q "Sin conexión"', 30)
            # Desde Ajustes: elegir la red, escribir la contraseña y pulsar Intro.
            s.desktop()
            s.run('printf red > $XDG_RUNTIME_DIR/cairn-settings.section; cairn-settings >/tmp/settings.log 2>&1 &')
            time.sleep(8)
            s.shot(DOCS / 'ajustes-redes.png')
            checks['settings_ui_connected'] = settings_join(s, run, waits)
            time.sleep(5)  # Ajustes pregunta el estado cada 2 s.
            s.shot(DOCS / 'ajustes-conectado.png')
        except Exception as e:  # noqa: BLE001 - se informa al final con lo ya comprobado
            error = e
            checks['finished'] = False
        log.append(s.transcript[-6000:])
    (DOCS / 'testbed.log').write_text('\n'.join(log).replace(WPA2_KEY, '[CLAVE]').replace(WPA3_KEY, '[CLAVE]'))
    passed = bool(checks) and all(checks.values())
    (DOCS / 'testbed.json').write_text(json.dumps({'passed': passed, 'kernel': 'build_boot.py wifi-testbed-kernel',
                                                   'radios': 3, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit(f'Falló: {error or [k for k, v in checks.items() if not v]}')
    print('Wi-Fi: correcto.')


def settings_join(s, run, waits):
    """Elige la red en Ajustes con el ratón, escribe la contraseña y pulsa Intro."""
    s.click(*NETWORK_ROW, pause=3)
    s.shot(DOCS / 'ajustes-contrasena.png')
    s.type(WPA2_KEY)
    s.key('ret', pause=2)
    return waits(f'cairn-wifi state | grep -q "Conectado a «{WPA2}»"', 90)


if __name__ == '__main__':
    main()
