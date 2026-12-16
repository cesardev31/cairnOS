import sys,time,json
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parent))
import testbed_session as t
t.IMAGE=t.ROOT/'images/cairn-desktop-test.ext4'
docs=t.ROOT/'docs/desktop/dock/ui';docs.mkdir(parents=True,exist_ok=True)
checks=[]
with t.Session('dock-modes') as s:
 s.desktop()
 s.run('cairn-settings >/tmp/settings.log 2>&1 &')
 time.sleep(4)
 s.move(900,500);s.key('pgdn');s.key('pgdn');time.sleep(2)
 for i,mode in enumerate(['lateral','barra','flotante']*6):
  s.click({'flotante':450,'barra':680,'lateral':900}[mode],600,pause=.3)
  s.wait("test $(grep -c dock-mode ~/.local/state/cairn/shell.log) -ge " + str(i+1), 15)
  time.sleep(3)
  assert s.run('grep -qx dock='+mode+' ~/.config/cairn/desktop.conf')[0] == 0
  checks.append({'iteration':i,'mode':mode,'alive':s.run('grep -lx cairn-shell /proc/[0-9]*/comm >/dev/null')[0]==0})
  if i>=15:
   s.shot(docs/f'{mode}.png')
 s.click(90,129)
 s.click(*t.SPACES_BUTTON,pause=3)
 s.shot(docs/'escritorios.png')
 code,out=s.run("cat ~/.local/state/cairn/shell.log")
 (docs/'session.log').write_text(s.transcript)
 (docs/'shell.log').write_text(out)
 result={'command':'python3 scripts/testbed_dock_ui.py','image':'images/cairn-desktop-test.ext4','checks':checks,'mode_events':out.count('dock-mode'),'spaces_opened':'spaces-panel' in out}
 (docs/'results.json').write_text(json.dumps(result,indent=2)+'\n')
 print(json.dumps(result))
