#!/usr/bin/env python3
"""Arrastrar al borde superior maximiza; arrastrar hacia abajo restaura."""
import json
import time
import testbed_session as t
from testbed_graphics import qmp_call

t.IMAGE = t.ROOT / 'images/cairn-desktop-test.ext4'
docs = t.ROOT / 'docs/desktop/window-drag'
docs.mkdir(parents=True, exist_ok=True)
files = {f'/usr/bin/{name}': t.ROOT / 'sysroot/usr/bin' / name for name in ('cairn-shell', 'cairn-compositor')}
with t.Session('window-drag', files) as s:
    s.desktop()
    s.run("mkdir -p ~/.config/cairn; printf 'reduced_motion=true\\n' > ~/.config/cairn/desktop.conf")
    s.run('cairn-terminal >/tmp/terminal.log 2>&1 &')
    time.sleep(4)
    def drag(start, end):
        s.move(*start)
        qmp_call(s.stream, 'input-send-event', {'events': [{'type':'btn','data':{'button':'left','down':True}}]})
        time.sleep(.3)
        s.move(*end)
        time.sleep(.3)
        qmp_call(s.stream, 'input-send-event', {'events': [{'type':'btn','data':{'button':'left','down':False}}]})
        time.sleep(3)
    drag((400,129), (640,0))
    s.wait('grep -q \'"window":"maximize"\' /tmp/session.log')
    s.move(1000,400)
    time.sleep(3)
    s.shot(docs / 'maximized.png')
    drag((400,16), (500,200))
    s.wait('grep -q drag-restore /tmp/session.log')
    s.move(1000,500)
    time.sleep(2)
    s.shot(docs / 'restored.png')
    log = s.run('cat /tmp/session.log')[1]
    (docs / 'compositor.log').write_text(log)
    (docs / 'session.log').write_text(s.transcript)
    checks = {'top_drag_maximizes':'"window":"maximize"' in log, 'down_drag_restores':'drag-restore' in log}
    (docs / 'results.json').write_text(json.dumps({'passed':all(checks.values()),'checks':checks},indent=2)+'\n')
    assert all(checks.values()), checks
    print(checks)
