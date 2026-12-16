#!/usr/bin/env python3
"""Audio y vídeo HTML reales, detectados por MPRIS y controlados desde la isla."""
import json
import subprocess
import time
import testbed_session as t

t.IMAGE = t.ROOT / 'images/cairn-desktop-test.ext4'
docs = t.ROOT / 'docs/desktop/media-controls'
docs.mkdir(parents=True, exist_ok=True)
t.WORK.mkdir(parents=True, exist_ok=True)
clip = t.WORK / 'media-controls.webm'
subprocess.run(['ffmpeg', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=size=320x180:rate=15',
                '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000', '-t', '8',
                '-c:v', 'libvpx', '-b:v', '150k', '-c:a', 'libopus', str(clip)], check=True)
page = t.WORK / 'media-controls.html'
page.write_text('''<!doctype html><meta charset=utf-8><title>Multimedia CairnOS</title>
<style>body{margin:0;background:#123;color:white}button{width:48%;height:200px;font:28px sans-serif}video{width:320px}</style>
<button id=music>Música</button><button id=movie>Vídeo</button><audio id=a loop src=clip.webm></audio><video id=v loop src=clip.webm></video>
<script>
let active;
for(const p of [a,v]) {
 p.onplay=()=>console.log('CHECK '+p.id+' playing');
 p.onpause=()=>console.log('CHECK '+p.id+' paused');
}
function start(p,title){if(active)active.pause();active=p;
 navigator.mediaSession.metadata=new MediaMetadata({title,artist:'CairnOS'});
 navigator.mediaSession.setActionHandler('play',()=>p.play());
 navigator.mediaSession.setActionHandler('pause',()=>p.pause());
 p.play();}
music.onclick=()=>start(a,'Musica Cairn');movie.onclick=()=>start(v,'Video Cairn');
</script>''')
files = {'/usr/bin/cairn-shell': t.ROOT / 'sysroot/usr/bin/cairn-shell',
         '/usr/libexec/cairn-tests/media.html': page, '/usr/libexec/cairn-tests/clip.webm': clip}
checks = {}
with t.Session('media-controls', files, ['-audiodev', 'none,id=sound', '-device', 'intel-hda',
                                       '-device', 'hda-output,audiodev=sound']) as s:
    s.desktop()
    s.run("mkdir -p ~/.config/cairn; printf 'reduced_motion=true\\n' > ~/.config/cairn/desktop.conf")
    time.sleep(3)
    s.run('LANG=es_CO.UTF-8 brave --no-first-run --no-default-browser-check --start-maximized --enable-logging=stderr '
          'file:///usr/libexec/cairn-tests/media.html >/tmp/brave.log 2>&1 &')
    s.wait('grep -q brave-browser /tmp/session.log', 90)
    time.sleep(12)
    s.click(200, 250, pause=5)
    s.wait('grep -q "CHECK a playing" /tmp/brave.log', 30)
    s.wait('grep -q \'media.*Musica Cairn.*true\' ~/.local/state/cairn/shell.log', 30)
    checks['music_detected'] = True
    s.move(1100, 500)
    time.sleep(3)
    s.shot(docs / 'music-autohidden.png')
    s.move(640, 0)
    time.sleep(3)
    s.shot(docs / 'music-compact.png')
    s.move(640, 0)
    time.sleep(3)
    s.click(640, 24, pause=3)
    s.click(470, 30, pause=3)
    s.shot(docs / 'music-controls.png')
    # Coordenadas del botón central de Ahora a 1280x800.
    s.click(700, 148, pause=4)
    s.shot(docs / 'after-pause.png')
    checks['pause'] = s.run('grep -q "CHECK a paused" /tmp/brave.log')[0] == 0
    if checks['pause']:
        s.click(700, 148, pause=4)
        s.wait('grep -q \'media.*Musica Cairn.*true\' ~/.local/state/cairn/shell.log', 20)
        checks['resume'] = s.run('grep -c "CHECK a playing" /tmp/brave.log')[1].strip() == '2'
    s.click(1100, 500, pause=3)
    s.click(800, 250, pause=5)
    s.wait('grep -q "CHECK v playing" /tmp/brave.log', 30)
    s.wait('grep -q \'media.*Video Cairn.*true\' ~/.local/state/cairn/shell.log', 30)
    checks['video_detected'] = True
    s.move(640, 0)
    time.sleep(3)
    s.click(640, 24, pause=3)
    s.click(470, 30, pause=3)
    s.shot(docs / 'video-controls.png')
    s.click(700, 148, pause=4)
    checks['video_pause'] = s.run('grep -q "CHECK v paused" /tmp/brave.log')[0] == 0
    s.run("for p in /proc/[0-9]*/comm; do if grep -qx brave \"$p\"; then kill $(echo \"$p\" | cut -d/ -f3); fi; done")
    time.sleep(5)
    checks['closed_player'] = s.run("tail -n 15 ~/.local/state/cairn/shell.log | grep -q '\"player\":\"\"'")[0] == 0
    (docs / 'shell.log').write_text(s.run('cat ~/.local/state/cairn/shell.log')[1])
    (docs / 'browser.log').write_text(s.run('grep CHECK /tmp/brave.log')[1])
    (docs / 'session.log').write_text(s.transcript)
    (docs / 'results.json').write_text(json.dumps({'passed': all(checks.values()), 'command': 'python3 scripts/testbed_media_controls.py', 'accelerator': 'kvm', 'checks': checks}, indent=2) + '\n')
    print(checks)
    assert all(checks.values()), checks
