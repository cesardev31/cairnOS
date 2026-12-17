#!/usr/bin/env python3
"""Docker en CairnOS, como lo usa una persona, en la máquina de prueba y con internet.

La cuenta (administradora) instala Docker con `cairn`. Comprueba que:

- el núcleo trae grupos de control v2 y `cairn-init` los monta;
- `cairn-services` arranca dockerd en cuanto se instala, sin reiniciar ni
  cerrar sesión, y el socket es de `wheel`;
- un contenedor corre, sale a internet, publica un puerto en el equipo y puede
  ganar privilegios dentro (sin NoNewPrivs heredado);
- al quitar Docker su servicio se para.

El guion de la cuenta es `tests/guest/containers-user.sh`.
"""
import json
from pathlib import Path

from testbed_session import Session

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / 'docs/containers'
SYSROOT = ROOT / 'sysroot/usr/bin'
SCRIPT = '/usr/libexec/cairn-tests/containers-user.sh'
MARKERS = ['CGROUPS_OK', 'SERVICE_OK', 'RUN_OK', 'NETWORK_OK', 'PORT_OK', 'PRIVILEGES_OK', 'LIMITS_OK', 'REMOVE_OK']


def main():
    DOCS.mkdir(parents=True, exist_ok=True)
    files = {'/usr/bin/cairn': SYSROOT / 'cairn',
             '/usr/bin/cairn-services': SYSROOT / 'cairn-services',
             SCRIPT: ROOT / 'tests/guest/containers-user.sh'}
    result, error = {}, None
    with Session('containers', files, display=False) as s:
        try:
            s.wait('test -f /run/network.ready', 60, 'red')
            s.send('sudo -v; echo CAIRN_AUTH_"DONE"')
            if b'DONE' not in s.expect(r'[Cc]ontraseña|[Pp]assword|CAIRN_AUTH_DONE', 30).group(0):
                s.send(s.password)
                s.expect('CAIRN_AUTH_DONE', 30)
            code, out = s.run(f'sh {SCRIPT} 2>&1', 900)
            result['code'] = code
            # Avisos de dockerd: lo que le falte al sistema aparece aquí.
            result['warnings'] = s.run("sudo grep -a -E 'level=(warning|error)' /var/log/cairn/docker.log | "
                                       "sed 's/^time=\"[^\"]*\" //' | sort | uniq -c")[1]
        except RuntimeError as e:
            error = str(e)
        transcript = s.transcript
    checks = {m.lower(): f'CAIRN_CONTAINERS_{m}' in transcript for m in MARKERS}
    checks['script_finished_ok'] = result.get('code') == 0
    passed = error is None and all(checks.values())
    (DOCS / 'testbed.log').write_text(transcript)
    (DOCS / 'testbed.json').write_text(json.dumps(
        {'passed': passed, 'checks': checks, 'error': error,
         'dockerd_warnings': result.get('warnings', '').splitlines()}, indent=2, ensure_ascii=False) + '\n')
    for name, ok in checks.items():
        print(('PASS ' if ok else 'FAIL ') + name)
    if not passed:
        print(transcript[-6000:])
        raise SystemExit(f'Falló la prueba de contenedores; consulta {DOCS}/testbed.json')
    print('Docker con cairn-services: correcto.')


if __name__ == '__main__':
    main()
