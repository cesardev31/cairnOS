"""Prueba passwd con una raíz desechable y una pseudoterminal de Linux.

Ejecutar desde el repositorio con unshare -Ur --map-auto -m python3 scripts/test_account.py
"""
import os, tempfile, subprocess, shutil, stat
from pathlib import Path
if os.getuid() != 0 or Path('/proc/self/uid_map').read_text().split()[1] == '0':
    raise SystemExit('Ejecuta con unshare -Ur --map-auto -m como usuario normal')
with tempfile.TemporaryDirectory() as d:
    r = Path(d)
    r.chmod(493)
    for name in ('etc', 'dev'):
        (r / name).mkdir()
    shutil.copyfile('sysroot/usr/bin/passwd', r / 'passwd')
    (r / 'passwd').chmod(2541)
    (r / 'dev/urandom').write_bytes(os.urandom(128))
    (r / 'etc/passwd').write_text('ana:x:1000:1000:Ana:/home/ana:/bin/sh\n')
    old = 'old-test-password'
    new = 'new-test-password'

    def hashed(p):
        return subprocess.check_output(['openssl', 'passwd', '-6', '-stdin'], input=p.encode()).decode().strip()
    shadow = r / 'etc/shadow'
    shadow.write_text('root:!:1::::::\nana:' + hashed(old) + ':1:0:99999:7:::\n')
    shadow.chmod(384)

    def setup():
        os.chroot(d)
        os.chdir('/')
        os.setgid(1000)
        os.setuid(1000)

    def run(op, values, success):
        p = subprocess.run(['/passwd', '--' + op], input=('\n'.join(values) + '\n').encode(), preexec_fn=setup, capture_output=True)
        print(op, p.returncode, p.stderr.decode().strip())
        assert (p.returncode == 0) == success
    before = shadow.read_bytes()
    run('change', ['wrong', new, new], False)
    run('change', [old, new, old], False)
    assert before == shadow.read_bytes()
    run('change', [old, new, new], True)
    assert shadow.read_bytes() != before and shadow.stat().st_uid == 0 and (stat.S_IMODE(shadow.stat().st_mode) == 384)
    config = r / 'etc/cairn-autologin'
    run('enable', [old], False)
    assert not config.exists()
    run('enable', [new], True)
    assert config.read_text() == '1000:ana\n'
    run('disable', [new], True)
    assert not config.exists()
    import pty, termios, select
    tty = r / 'dev/tty'
    tty.touch()
    subprocess.run(['mount', '--bind', '/dev/tty', str(tty)], check=True)
    try:
        for cancel in (True, False):
            pid, fd = pty.fork()
            if not pid:
                try:
                    setup()
                    os.execv('/passwd', ['passwd'])
                finally:
                    os._exit(127)
            for value in [new, old, old]:
                assert select.select([fd], [], [], 3)[0]
                data = os.read(fd, 1024)
                assert b': ' in data or b': ' in os.read(fd, 1024)
                assert not termios.tcgetattr(fd)[3] & termios.ECHO
                os.write(fd, b'\x03' if cancel else (value + '\n').encode())
                if cancel:
                    break
            status = os.waitpid(pid, 0)[1]
            print('terminal', 'cancel' if cancel else 'change', status)
            assert (status != 0) == cancel
            assert termios.tcgetattr(fd)[3] & termios.ECHO
            os.close(fd)
    finally:
        subprocess.run(['umount', str(tty)], check=True)
