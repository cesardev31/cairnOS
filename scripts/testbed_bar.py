#!/usr/bin/env python3
"""Comprueba la barra completa y su selector de escritorios en la VM."""
import json
import time
import testbed_session as t

t.IMAGE = t.ROOT / 'images/cairn-desktop-test.ext4'
docs = t.ROOT / 'docs/desktop/bar'
docs.mkdir(parents=True, exist_ok=True)
with t.Session('bar', {'/usr/bin/cairn-shell': t.ROOT / 'sysroot/usr/bin/cairn-shell'}) as s:
    s.desktop()
    s.run('cairn-terminal >/tmp/terminal.log 2>&1 &')
    time.sleep(3)
    s.run("mkdir -p ~/.config/cairn; printf 'dock=barra\\nreduced_motion=true\\n' > ~/.config/cairn/desktop.conf")
    s.wait("grep -q FullBar ~/.local/state/cairn/shell.log")
    time.sleep(3)
    s.move(640, 774)
    time.sleep(3)
    s.shot(docs / 'preview.png')
    s.click(40, 774, pause=3)
    s.shot(docs / 'spaces.png')
    checks = {'spaces_button': s.run("grep -q 'bar.*Spaces' ~/.local/state/cairn/shell.log")[0] == 0,
              'panel_open': s.run("grep -q 'spaces-panel.*true' ~/.local/state/cairn/shell.log")[0] == 0}
    s.click(1000, 400, pause=3)
    s.run("printf 'dock=flotante\\nreduced_motion=true\\n' > ~/.config/cairn/desktop.conf")
    time.sleep(4)
    s.shot(docs / 'islands.png')
    (docs / 'session.log').write_text(s.transcript)
    (docs / 'results.json').write_text(json.dumps({'checks': checks}, indent=2) + '\n')
    assert all(checks.values()), checks
    print(checks)
