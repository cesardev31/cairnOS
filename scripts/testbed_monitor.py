#!/usr/bin/env python3
"""Monitor con datos reales y cierre confirmado de un proceso de la cuenta."""
import json
import time
import testbed_session as t

t.IMAGE=t.ROOT/'images/cairn-desktop-test.ext4'
docs=t.ROOT/'docs/desktop/monitor';docs.mkdir(parents=True,exist_ok=True)
with t.Session('monitor',{'/usr/bin/cairn-monitor':t.ROOT/'sysroot/usr/bin/cairn-monitor'},file_modes={'/usr/bin/cairn-monitor':0o102755},file_gids={'/usr/bin/cairn-monitor':26}) as s:
 s.desktop()
 s.run('sleep 1234 & echo $! >/tmp/monitor-victim.pid')
 s.run('cairn-monitor >/tmp/monitor.log 2>&1 & echo $! >/tmp/monitor.pid')
 s.wait('kill -0 $(cat /tmp/monitor.pid)')
 time.sleep(5)
 s.shot(docs/'performance.png')
 snapshot=s.run('cairn-monitor --snapshot')[1]
 data=json.loads(snapshot.strip());assert data['memory_total']>0 and data['processes']>40
 s.key('ctrl','f')
 from testbed_graphics import qmp_call
 for key in 'sleep':
  qmp_call(s.stream,'input-send-event',{'events':[{'type':'key','data':{'down':down,'key':{'type':'qcode','data':key}}}for down in (True,False)]})
  time.sleep(.2)
 time.sleep(3)
 s.shot(docs/'processes.png')
 s.click(220,445,pause=1)
 s.click(945,665,pause=2)
 s.shot(docs/'confirmation.png')
 s.click(695,477,pause=3)
 checks={'real_snapshot':True,'ordinary_user_cannot_read_root_processes':s.run('test ! -r /proc/1/stat')[0]==0,'terminated':s.run('test ! -d /proc/$(cat /tmp/monitor-victim.pid)')[0]==0}
 s.shot(docs/'terminated.png')
 (docs/'session.log').write_text(s.transcript)
 (docs/'results.json').write_text(json.dumps({'passed':all(checks.values()),'checks':checks,'snapshot':data},indent=2)+'\n')
 print(checks)
 assert all(checks.values()),checks
