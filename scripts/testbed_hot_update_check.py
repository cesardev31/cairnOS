#!/usr/bin/env python3
"""Actualización autenticada del shell dentro de una VM sin perder su terminal."""
import json
import secrets
import time
import socket
from accounts import SECRETS,prepare,private_write
import testbed_session as t
from testbed_hot_update import upload

t.IMAGE=t.ROOT/'images/cairn-desktop-test.ext4'
prepare();token=secrets.token_hex(32);tokenfile=SECRETS/'devsync-check.token';private_write(tokenfile,token+'\n')
docs=t.ROOT/'docs/desktop/hot-update';docs.mkdir(parents=True,exist_ok=True)
files={'/usr/bin/cairn-session':t.ROOT/'sysroot/usr/lib/cairn/cairn-session','/usr/bin/cairn-devsync':t.ROOT/'sysroot/usr/bin/cairn-devsync','/etc/cairn/devsync.token':tokenfile}
with t.Session('hot-update',files,file_modes={'/etc/cairn/devsync.token':0o100400},forward_port=17823) as s:
 s.desktop();s.run('cairn-terminal >/tmp/terminal.log 2>&1 &');time.sleep(3)
 def pids(name):return s.run(f'for p in /proc/[0-9]*/comm; do if grep -qx {name} "$p"; then echo "$p" | cut -d/ -f3; fi; done')[1].strip().split()
 before={'shell':pids('cairn-shell'),'compositor':pids('cairn-composito'),'terminal':pids('foot')}
 (docs/'startup.log').write_text(s.transcript)
 assert 'CAIRN_SERVICE_STARTED devsync' in s.transcript, s.transcript[-3000:]
 with socket.create_connection(('127.0.0.1',17823),timeout=10) as c:
  c.sendall(b'CAIRN-DEVSYNC-1 invalid\n');denied=c.recv(1024).decode().startswith('ERROR')
 reply=upload(['cairn-shell','cairn-monitor'],17823,token)
 time.sleep(5)
 after={'shell':pids('cairn-shell'),'compositor':pids('cairn-composito'),'terminal':pids('foot')}
 s.shot(docs/'after-update.png')
 snapshot=json.loads(s.run('cairn-monitor --snapshot')[1].strip())
 checks={'unauthenticated_rejected':denied,'shell_replaced':bool(after['shell']) and before['shell']!=after['shell'],'compositor_preserved':bool(before['compositor']) and before['compositor']==after['compositor'],'terminal_preserved':bool(before['terminal']) and before['terminal']==after['terminal'],'monitor_installed':s.run('test -x /usr/bin/cairn-monitor')[0]==0,'monitor_reads_system_processes':snapshot['processes']>40}
 (docs/'session.log').write_text(s.transcript)
 (docs/'results.json').write_text(json.dumps({'passed':all(checks.values()),'checks':checks,'reply':reply,'before':before,'after':after},indent=2)+'\n')
 print(checks)
 assert all(checks.values()),checks
tokenfile.unlink(missing_ok=True)
