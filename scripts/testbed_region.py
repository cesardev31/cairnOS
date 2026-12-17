#!/usr/bin/env python3
"""Idioma y región en una sesión real: se elige con ratón y teclado en Ajustes y
se comprueba en lo que usa una persona: el reloj de la isla, la terminal, los
programas nuevos, el navegador y lo que sale al escribir."""
import json
import re
import time

import testbed_session as t

DOCS = t.ROOT / 'docs/settings/region'
# Contenido de la ventana de Ajustes al abrirse (980×660).
X, Y = 72, 146
# Zona, idioma y orden de la fecha que ve una página en el navegador.
PAGE = ('<script>console.log("ZONA "+Intl.DateTimeFormat().resolvedOptions().timeZone'
        '+" "+(-new Date().getTimezoneOffset()/60)+" FIN")</script>')


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    checks, seen = {}, {}
    with t.Session('region', ram='4G') as s:
        def at(x, y, **k):
            s.click(X + x, Y + y, **k)

        def choose(x, y, text):
            at(x, y)
            s.type(text)
            time.sleep(.5)
            s.key('ret', pause=2)

        def out(command, **k):
            return s.run(command, **k)[1].strip()

        def environ(name):
            """Idioma y zona del proceso más nuevo llamado así."""
            script = (f'for p in /proc/[0-9]*; do grep -qx {name} $p/comm 2>/dev/null && echo ${{p#/proc/}}; done'
                      ' | sort -n | tail -1')
            pid = out(script)
            text = out(f"tr '\\0' '\\n' </proc/{pid}/environ | grep -E '^(LANG|LC_TIME|TZ)='")
            return dict(line.split('=', 1) for line in text.splitlines() if '=' in line)

        def prefs():
            return dict(line.split('=', 1) for line in out('cat ~/.config/cairn/desktop.conf').splitlines() if '=' in line)

        def browser():
            s.run(f"printf '%s' '{PAGE}' > /tmp/p.html")
            s.run('LANG=es_CO.UTF-8 brave --no-first-run --no-default-browser-check --enable-logging=stderr'
                  ' file:///tmp/p.html >/tmp/brave.log 2>&1 & echo $! >/tmp/brave.pid')
            s.wait('grep -q "ZONA .* FIN" /tmp/brave.log', 90, 'página abierta')
            found = re.search(r'ZONA (.*?) FIN', out('grep ZONA /tmp/brave.log'))
            s.run('kill $(cat /tmp/brave.pid)')
            time.sleep(4)
            return found.group(1)

        s.desktop()
        s.run('cairn-settings >/tmp/settings.log 2>&1 &')
        time.sleep(4)
        at(150, 375)
        s.shot(DOCS / 'inicio.png')

        # Zona con el buscador.
        seen['antes'] = out('date +%z')
        choose(855, 364, 'toki')
        seen['buscador'] = out('readlink /etc/localtime; date +%z; date -u +%H:%M; date +%H:%M')
        checks['zona_con_buscador'] = 'Asia/Tokyo' in seen['buscador'] and '+0900' in seen['buscador']
        s.shot(DOCS / 'tokio.png')
        seen['navegador_tokio'] = browser()
        checks['navegador_en_la_zona'] = seen['navegador_tokio'] == 'Asia/Tokyo 9'

        # Zona con un clic en el mapa.
        s.move(X + 601, Y + 154)
        time.sleep(1)
        s.shot(DOCS / 'mapa.png')
        at(601, 154, pause=2)
        seen['mapa'] = out('readlink /etc/localtime; date +%z')
        checks['zona_en_el_mapa'] = 'Europe/Madrid' in seen['mapa'] and '+0100' in seen['mapa']

        # Idioma y región: el escritorio cambia en el acto y lo nuevo nace traducido.
        choose(870, 479, 'engl')
        s.shot(DOCS / 'ingles.png')
        choose(870, 543, 'united k')
        seen['preferencias'] = {k: prefs().get(k) for k in ('language', 'region')}
        checks['idioma_y_region_guardados'] = seen['preferencias'] == {'language': 'en', 'region': 'en_GB'}
        checks['escritorio_en_ingles'] = s.run('grep -q \'"shell":"language","language":"en"\' ~/.local/state/cairn/shell.log')[0] == 0
        s.shot(DOCS / 'reino-unido.png')
        checks['formatos'] = out('LC_ALL=en_GB.UTF-8 date +%x') != out('LC_ALL=en_US.UTF-8 date +%x')

        # Teclados: se añade el ruso, se cambia con Super + Mayús + Espacio y se escribe.
        s.key('pgdn', pause=.5)
        s.key('pgdn', pause=1)
        s.click(518, 644)
        s.type('russ')
        time.sleep(.5)
        s.key('ret', pause=2)
        seen['teclados'] = prefs().get('keyboard')
        s.key('pgdn', pause=1)
        s.click(560, 674, pause=.5)
        # La misma tecla a la derecha de la L: ñ en latinoamericano, ж en ruso.
        s.key('semicolon')
        s.key('spc')
        s.key('meta_l', 'shift', 'spc', pause=.8)
        s.shot(DOCS / 'aviso-teclado.png')
        for key in 'ghbdtn':
            s.key(key, pause=.15)
        time.sleep(1)
        s.shot(DOCS / 'teclados.png')
        checks['teclado_anadido'] = seen['teclados'] == 'latam,ru'
        checks['teclado_sin_cerrar_sesion'] = s.run('grep -q \'"layouts":"latam,ru"\' /tmp/session.log')[0] == 0
        checks['super_espacio'] = s.run('grep -q \'"shell":"keyboard","layout":"ru"\' ~/.local/state/cairn/shell.log')[0] == 0
        s.key('meta_l', 'shift', 'spc')

        # Lo que se abre desde el Dock nace con el idioma y la región nuevos.
        s.click(634, 755, pause=4)
        seen['terminal'] = environ('foot')
        checks['terminal_en_ingles'] = seen['terminal'] == {'LANG': 'en_GB.UTF-8', 'LC_TIME': 'en_GB.UTF-8'}
        s.click(524, 755, pause=12)
        seen['navegador_idioma'] = out("cat /proc/[0-9]*/cmdline 2>/dev/null | tr '\\0' ' ' | grep -ao -- '--lang=[a-zA-Z-]*' | sort -u")
        checks['navegador_en_ingles'] = '--lang=en-GB' in seen['navegador_idioma']
        s.shot(DOCS / 'aplicaciones.png')
        (DOCS / 'shell.log').write_text(out('cat ~/.local/state/cairn/shell.log') + '\n')
        (DOCS / 'session.log').write_text(s.transcript)
    result = {'command': 'python3 scripts/testbed_region.py', 'passed': all(checks.values()), 'checks': checks, 'seen': seen}
    (DOCS / 'results.json').write_text(json.dumps(result, indent=2, ensure_ascii=False) + '\n')
    print(json.dumps(result, indent=2, ensure_ascii=False))
    raise SystemExit(0 if result['passed'] else 1)


if __name__ == '__main__':
    main()
