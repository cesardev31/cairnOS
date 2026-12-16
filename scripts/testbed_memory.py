#!/usr/bin/env python3
"""Mide memoria disponible y PSS del escritorio con el mismo recorrido."""
import argparse
import json
import time
from pathlib import Path
import testbed_session as t
p=argparse.ArgumentParser();p.add_argument('--label',required=True);p.add_argument('--shell',type=Path,required=True);args=p.parse_args()
t.IMAGE=t.ROOT/'images/cairn-desktop-test.ext4'
docs=t.ROOT/'docs/desktop/memory';docs.mkdir(parents=True,exist_ok=True)
with t.Session('memory-'+args.label,{'/usr/bin/cairn-shell':args.shell.resolve()}) as s:
 print('desktop',flush=True);s.desktop();s.run("mkdir -p ~/.config/cairn; printf 'reduced_motion=true\\n' > ~/.config/cairn/desktop.conf");time.sleep(3)
 s.click(*t.SPACES_BUTTON,pause=2);s.click(1100,500,pause=2)
 s.click(765,755,pause=2);s.key('esc',pause=2)
 time.sleep(3)
 script="cat /proc/meminfo; for p in /proc/[0-9]*; do n=$(cat $p/comm 2>/dev/null); case $n in cairn-shell|cairn-composito*) echo PROCESS=$n; cat $p/smaps_rollup 2>/dev/null ;; esac; done"
 code,out=s.run(script)
 (docs/(args.label+'.log')).write_text(out)
 result={'label':args.label,'command':str(args.shell),'raw':out}
 (docs/(args.label+'.json')).write_text(json.dumps(result,indent=2)+'\n')
 print(out)
