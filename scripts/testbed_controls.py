#!/usr/bin/env python3
"""Centro de control, energía, privacidad y cambio de sesión en la máquina de prueba.

Se usa como una persona: ratón en los iconos de la isla derecha. Cada cambio se
comprueba fuera del escritorio (`wpctl`, archivos, procesos, mensajes del init).
La máquina de prueba no tiene batería, brillo ni perfiles del procesador: eso lo
cubren las pruebas de `cairn-power` y `cairn-shell` con un `/sys` de portátil.
"""
import json
import re
import sys
import time
from pathlib import Path

from testbed_graphics import qmp_call
from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/desktop/controls'
WORK = ROOT / 'build/graphics/testbed'
CONTROL, POWER, PRIVACY = (1215, 24), (1247, 24), (1180, 24)
# Botones de la pregunta, centrada en 1280×800.
CANCEL, ACCEPT = (545, 462), (735, 462)
SOUND = ['-audiodev', 'none,id=sound', '-device', 'intel-hda', '-device', 'hda-duplex,audiodev=sound']
LOG = '~/.local/state/cairn/shell.log'


def button(s, down):
    qmp_call(s.stream, 'input-send-event', {'events': [{'type': 'btn', 'data': {'down': down, 'button': 'left'}}]})


def secret(s, text):
    """Teclea en la distribución «es» de la pantalla de inicio."""
    for c in text:
        if c in '-_':
            s.key(*(['shift'] if c == '_' else []), 'slash', pause=.12)
        else:
            s.key(*(['shift'] if c.isupper() else []), c.lower(), pause=.12)


def waits(s, pattern, timeout=15):
    """Espera una línea nueva en el registro del escritorio."""
    try:
        s.wait(f"grep -qE '{pattern}' {LOG}", timeout)
        return True
    except RuntimeError:
        return False


def desktop(checks):
    with Session('controls', extra_args=SOUND, ram='4096') as s:
        def volume():
            return s.run('wpctl get-volume @DEFAULT_AUDIO_SINK@')[1].strip()

        def clear():
            s.run(f': > {LOG}')

        try:
            s.desktop()
            s.wait('wpctl status | grep -q "\\[vol"', 20, 'salida de sonido')
            time.sleep(4)
            s.shot(DOCS / 'isla.png')
            # En reposo nadie debe hablar con PipeWire: un aviso que provoque otro
            # dejaría al escritorio gastando procesador para siempre.
            used = lambda: int(s.run("cat $(grep -lxE 'wireplumber|pipewire|pw-dump|cairn-shell' /proc/[0-9]*/comm | while read -r c; do echo ${c%comm}stat; done) | awk '{n+=$14+$15+$16+$17} END{print n}'")[1].strip())
            idle = used(); time.sleep(10); idle = used() - idle
            print(f'Escritorio y sonido en reposo: {idle / 10:.1f} % de un núcleo')
            checks['idle_is_quiet'] = idle < 60
            s.click(*CONTROL)
            checks['control_opens'] = waits(s, 'quick-panel.*Control')
            time.sleep(1.5)
            s.shot(DOCS / 'control.png')
            # Panel de 372 px pegado a la derecha (x 896); deslizador tras las tarjetas.
            row = 51 + 14 + 84 + 8 + 19
            s.click(960, row)
            before = volume()
            s.move(1000, row); button(s, True)
            for x in range(1010, 1171, 10):
                s.move(x, row)
            button(s, False)
            time.sleep(2)
            after = volume()
            number = lambda t: float(t.split()[1])
            checks['volume_drag'] = number(after) > number(before) + .3
            s.click(926, row)
            checks['mute'] = 'MUTED' in volume()
            s.click(926, row)
            checks['unmute'] = 'MUTED' not in volume()
            s.click(1208, 100)
            checks['microphone_mute'] = 'MUTED' in s.run('wpctl get-volume @DEFAULT_AUDIO_SOURCE@')[1]
            s.click(1208, 100)
            s.click(1080, 100, pause=3)
            checks['dark_saved'] = s.run('grep -qx mode=light ~/.config/cairn/desktop.conf')[0] == 0
            s.shot(DOCS / 'control-claro.png')
            s.click(1080, 100, pause=3)
            s.click(960, 100)
            checks['do_not_disturb'] = s.run('test -e ~/.local/state/cairn/do-not-disturb')[0] == 0
            s.click(960, 100)
            s.key('esc')
            checks['escape_closes'] = waits(s, 'quick-panel.*None')

            # Privacidad: sale sola y se va sola.
            clear()
            s.run("pw-loopback --capture-props='{ application.name = Grabadora }' >/dev/null 2>&1 & rec=$!")
            checks['microphone_shown'] = waits(s, 'privacy.*Grabadora')
            s.run('source=$(cairn-screencast --list | head -1 | cut -f1); sleep 300 | cairn-screencast --source $source >/tmp/cast 2>&1 &')
            checks['screen_shown'] = waits(s, 'privacy.*"screen":true')
            time.sleep(2)
            s.shot(DOCS / 'privacidad-isla.png')
            s.click(*PRIVACY, pause=2)
            s.shot(DOCS / 'privacidad.png')
            # Micrófono con su botón y, debajo, la pantalla con el suyo.
            s.click(1100, 51 + 14 + 24 + 60 + 42 + 60 + 17, pause=3)
            checks['sharing_stopped'] = s.run('cat /proc/[0-9]*/comm | grep -qx cairn-screencas')[0] != 0
            s.key('esc')
            clear()
            s.run('kill $rec')
            checks['privacy_leaves'] = waits(s, '"microphone":\\[\\],"camera":\\[\\],"screen":false')
            # Sin cámara en la máquina: un archivo con su nombre, abierto por un programa.
            s.send('sudo sh -c "touch /dev/video9; chmod 644 /dev/video9"')
            s.expect('[Cc]ontraseña|[Pp]assword'); s.send(s.password); time.sleep(3)
            s.run('sleep 300 < /dev/video9 & cam=$!')
            checks['camera_shown'] = waits(s, 'privacy.*"camera":\\["sleep"\\]')
            s.run('kill $cam')

            s.click(*POWER, pause=2)
            s.shot(DOCS / 'energia.png')
            # Reiniciar pregunta antes; cancelar no hace nada.
            # La tarjeta virtual pierde la imagen al suspender: esa opción no sale.
            restart = 51 + 14 + 48 * 1 + 22
            s.click(1136, restart, pause=3)
            s.shot(DOCS / 'confirmar.png')
            s.click(*CANCEL, pause=3)
            checks['cancel_keeps_session'] = waits(s, 'quick-click.*Cancel') and s.run(f'grep -q \'"shell":"power"\' {LOG}')[0] != 0
            s.click(*POWER, pause=2); s.click(1136, restart, pause=2)
            s.click(*ACCEPT, pause=1)
            s.expect('CAIRN_REBOOT', 40)
            checks['restart'] = True
            s.process.wait(20)
        finally:
            (DOCS / 'controls.log').write_text(s.transcript)


def suspend(checks):
    """Suspender de verdad, sin la tarjeta virtual que no vuelve: se pide al servicio."""
    with Session('suspend', display=False) as s:
        try:
            checks['suspend_offered'] = 'suspend=1' in s.run('cairn-power state')[1]
            s.send('cairn-power suspend')
            time.sleep(8)
            checks['suspended'] = qmp_call(s.stream, 'query-status').get('status') == 'suspended'
            qmp_call(s.stream, 'system_wakeup')
            time.sleep(3)
            # El puerto serie pierde lo primero que llega al despertar.
            s.send(''); time.sleep(2)
            s.run('true', 40)
            checks['woke_up'] = s.run('cairn-power state', 20)[0] == 0
        finally:
            (DOCS / 'suspend.log').write_text(s.transcript)


def sessions(checks):
    empty = WORK / 'installed'
    WORK.mkdir(parents=True, exist_ok=True)
    empty.write_text('')
    with Session('sessions', {'/etc/cairn/installed': empty}, extra_args=SOUND, ram='4096',
                 file_modes={'/etc/cairn/installed': 0o100644}, screen_console=True) as s:
        # La consola serie entra con la misma cuenta; el escritorio va en la pantalla.
        log = LOG
        ready = lambda: len(re.findall(r'CAIRN_GREETER_READY', s.transcript))

        def greeter(count, timeout=60):
            end = time.monotonic() + timeout
            while ready() < count:
                if time.monotonic() > end:
                    raise RuntimeError('No salió la pantalla de inicio')
                s.run('sleep 1')
            time.sleep(4)

        try:
            greeter(1)
            secret(s, s.password); s.key('ret')
            s.wait(f'grep -q mapped {log}', 60, 'escritorio')
            time.sleep(5)
            s.run('export XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=cairn-0')
            s.run('sleep 1234 &')
            compositor = "grep -lx cairn-composito /proc/[0-9]*/comm | head -1"
            first = s.run(compositor)[1].strip()
            s.click(*POWER, pause=3)
            s.shot(DOCS / 'energia-instalado.png')
            row = lambda i: 51 + 14 + 48 * i + 22
            s.click(1136, row(0), pause=2)
            greeter(2)
            s.shot(DOCS / 'cambiar-sesion.png')
            checks['switch_shows_greeter'] = True
            checks['session_kept'] = s.run(f'test -d {first.rsplit("/", 1)[0]}')[0] == 0
            secret(s, s.password); s.key('ret')
            s.expect('CAIRN_SESSION_RESUMED', 40)
            time.sleep(6)
            s.shot(DOCS / 'sesion-recuperada.png')
            checks['session_resumed'] = s.run(compositor)[1].strip() == first
            # El teclado y el ratón vuelven a la sesión recuperada.
            s.run(f': > {log}')
            s.click(*CONTROL, pause=2)
            checks['input_after_switch'] = waits(s, 'quick-panel.*Control')
            s.key('esc')
            s.click(*POWER, pause=2)
            s.click(1136, row(1), pause=2); s.click(*ACCEPT, pause=2)
            greeter(3)
            s.shot(DOCS / 'sesion-cerrada.png')
            checks['logged_out'] = s.run(f'test -d {first.rsplit("/", 1)[0]}')[0] != 0
            secret(s, s.password); s.key('ret')
            time.sleep(12)
            s.click(*POWER, pause=2)
            s.click(1136, row(3), pause=2); s.key('ret')
            s.expect('CAIRN_POWEROFF', 40)
            checks['power_off'] = True
        finally:
            (DOCS / 'sessions.log').write_text(s.transcript)


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    only = sys.argv[1] if len(sys.argv) > 1 else None
    checks = {}
    error = None
    for part in (desktop, suspend, sessions):
        if only and part.__name__ != only:
            continue
        try:
            part(checks)
        except Exception as e:  # noqa: BLE001 - se informa al final con lo ya comprobado
            checks[part.__name__ + '_finished'] = False
            error = error or e
    passed = all(checks.values())
    (DOCS / 'controls.json').write_text(json.dumps({'passed': passed, 'checks': checks}, indent=2) + '\n')
    print(json.dumps(checks, indent=2))
    if not passed:
        raise SystemExit(f'Falló: {error or [k for k, v in checks.items() if not v]}'[-3000:])
    print('Centro de control, energía, privacidad y sesiones: correcto.')


if __name__ == '__main__':
    main()
