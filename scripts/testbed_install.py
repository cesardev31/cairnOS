#!/usr/bin/env python3
"""Instala desde la UI y arranca por UEFI usando exclusivamente discos virtuales."""
import argparse,json,os,secrets,selectors,shutil,socket,subprocess,time
from pathlib import Path
from testbed_base import command, live_command
from testbed import qemu_host,qemu_binary,serial_console
from testbed_graphics import qmp_call,read_ppm,to_png
ROOT=Path(__file__).resolve().parent.parent;WORK=ROOT/'build/installer/testbed';DOCS=ROOT/'docs/install'
class VM:
 def __init__(self,args,password):
  self.args=list(map(str,args));self.password=password;self.data=bytearray();self.p=subprocess.Popen(self.args,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.STDOUT);self.sel=selectors.DefaultSelector();self.sel.register(self.p.stdout,selectors.EVENT_READ)
 def pump(self,seconds=.1):
  end=time.monotonic()+seconds
  while time.monotonic()<end:
   for key,_ in self.sel.select(.05):
    b=os.read(key.fileobj.fileno(),65536)
    if b:self.data.extend(b)
 def wait(self,marker,timeout=120,start=0):
  end=time.monotonic()+timeout
  while marker.encode() not in self.data[start:]:
   self.pump()
   if b'CAIRN_INSTALL_ERROR=' in self.data:raise RuntimeError(self.clean()[-2500:])
   if b'grub> ' in self.data:raise RuntimeError('GRUB no cargó la configuración\n'+self.clean()[-2000:])
   exited=self.p.poll() is not None
   if exited:
    # El proceso puede cerrar justo después de escribir el último marcador.
    rest=self.p.stdout.read()
    if rest:self.data.extend(rest)
    if marker.encode() in self.data[start:]:break
   if exited or time.monotonic()>end:raise RuntimeError('No llegó '+marker+'\n'+self.clean()[-2500:])
 def clean(self):return self.data.decode(errors='replace').replace(self.password,'[redacted]')
 def stop(self,name):
  if self.p.poll() is None:self.p.terminate()
  try:self.p.wait(timeout=5)
  except subprocess.TimeoutExpired:self.p.kill();self.p.wait()
  self.data.extend(self.p.stdout.read());self.sel.close();(DOCS/name).write_text(self.clean())
def key(s,code):qmp_call(s,'send-key',{'keys':[{'type':'qcode','data':code}],'hold-time':30})
def click(s,x,y):
 qmp_call(s,'input-send-event',{'events':[{'type':'abs','data':{'axis':'x','value':round(x*32767/1280)}},{'type':'abs','data':{'axis':'y','value':round(y*32767/800)}}]});time.sleep(.12)
 for down in (True,False):qmp_call(s,'input-send-event',{'events':[{'type':'btn','data':{'button':'left','down':down}}]});time.sleep(.12)
def text(s,value):
 for c in value:
  code='spc' if c==' ' else c
  qmp_call(s,'input-send-event',{'events':[{'type':'key','data':{'down':d,'key':{'type':'qcode','data':code}}}for d in(True,False)]});time.sleep(.055)
def screenshot(s,name):
 p=WORK/(name+'.ppm');qmp_call(s,'screendump',{'filename':str(p),'device':'video0','head':0});w,h,pixels=read_ppm(p);(DOCS/(name+'.png')).write_bytes(to_png(w,h,pixels))
def install(mode,medium='disk'):
 WORK.mkdir(parents=True,exist_ok=True);DOCS.mkdir(parents=True,exist_ok=True)
 live=WORK/'live.ext4';subprocess.run(['cp','--sparse=always','--reflink=auto',ROOT/'images/cairn-live.ext4',live],check=True)
 target=WORK/(mode+'.img')
 with target.open('wb')as f:f.truncate(24*1024**3)
 target.chmod(0o600)
 password=''.join(secrets.choice('abcdefghijklmnopqrstuvwxyz0123456789')for _ in range(24))
 qmp=WORK/'install-qmp.sock';qmp.unlink(missing_ok=True)
 if medium=='iso':
  # Como en un PC: la ISO grabada en una memoria USB, arrancada por UEFI. El banco
  # pide la consola serie en el grubenv de su copia para leer las marcas.
  iso=WORK/'cairnos.iso';shutil.copy2(ROOT/'images/cairnos.iso',iso);serial_console(iso)
  accel,cpu,code,variables=qemu_host();iso_vars=WORK/'iso-OVMF.fd';shutil.copy2(variables,iso_vars)
  args=[qemu_binary('qemu-system-x86_64'),'-machine',f'q35,accel={accel}','-cpu',cpu,'-m','4096','-smp','4','-display','none','-serial','stdio','-monitor','none','-no-reboot','-drive',f'if=pflash,format=raw,readonly=on,file={code}','-drive',f'if=pflash,format=raw,file={iso_vars}','-device','qemu-xhci,id=xhci','-drive',f'file={iso},format=raw,if=none,id=medium','-device','usb-storage,bus=xhci.0,drive=medium,bootindex=1','-netdev','user,id=net0','-device','virtio-net-pci,netdev=net0','-device','virtio-rng-pci','-rtc','base=utc,clock=host']
 else:args=live_command(live)
 args+=['-vga','none','-device','virtio-vga,id=video0','-device','virtio-keyboard-pci','-device','virtio-tablet-pci','-drive',f'file={target},format=raw,if=none,id=destination','-device','virtio-blk-pci,drive=destination,serial=CAIRN_DESTINATION','-qmp',f'unix:{qmp},server=on,wait=off']
 vm=VM(args,password);checks={};root_uuid=None
 try:
  vm.wait('CAIRN_ONBOARDING_READY');vm.pump(1)
  with socket.socket(socket.AF_UNIX)as c:
   c.settimeout(10);c.connect(str(qmp))
   with c.makefile('rwb')as s:
    s.readline();qmp_call(s,'qmp_capabilities');screenshot(s,mode+'-welcome')
    # Coordenadas a 1280x800: `cairn-onboarding --render-ppm X --step N --widgets` las lista.
    NEXT=(1105,724)
    def next_step(i,at=NEXT):
     pos=len(vm.data);click(s,*at);vm.wait('CAIRN_ONBOARDING_STEP='+str(i),30,start=pos);vm.pump(.4)
    next_step(1,(673,541))
    # Teclado de EE. UU.: QMP escribe con códigos de esa distribución.
    click(s,559,327);vm.pump(.4);click(s,559,461);next_step(2)
    # Claro, acento azul, fondo «Noche clara» y movimiento reducido.
    click(s,423,238);click(s,470,322);click(s,617,414);click(s,564,583);next_step(3)
    click(s,768,309)
    if mode=='advanced':
     click(s,553,404);vm.pump(1);click(s,445,468);vm.pump(1);click(s,793,468);vm.pump(1)
    vm.pump(.5);screenshot(s,mode+'-disk');next_step(4)
    # Un formulario vacío no permite avanzar.
    click(s,*NEXT);vm.pump(.4);checks['invalid_account_blocked']=b'CAIRN_ONBOARDING_STEP=5'not in vm.data
    click(s,643,235);text(s,'cairn test')
    click(s,643,315)
    for _ in range(5):key(s,'backspace');time.sleep(.06)
    text(s,'cairnuser');click(s,643,417);text(s,password);click(s,643,497);text(s,password)
    next_step(5);next_step(6)
    # Sin navegador no se avanza; con Firefox y Discord, sí.
    click(s,*NEXT);vm.pump(.6);checks['browser_required']=b'CAIRN_ONBOARDING_STEP=7'not in vm.data
    click(s,414,275);click(s,561,464);vm.pump(.4);screenshot(s,mode+'-apps');next_step(7)
    with target.open('rb')as f:checks['no_writes_before_confirmation']=not any(f.read(1024*1024))
    screenshot(s,mode+'-review');click(s,768,631);vm.pump(.4)
    with target.open('rb')as f:checks['install_requires_confirmation']=not any(f.read(1024*1024))
    pos=len(vm.data);click(s,768,548)
    try:vm.wait('CAIRN_ONBOARDING_CONFIRM=true',10,start=pos)
    except RuntimeError:
     click(s,768,548);vm.wait('CAIRN_ONBOARDING_CONFIRM=true',10,start=pos)
    vm.pump(.3);click(s,768,631);pos=len(vm.data)
    try:vm.wait('CAIRN_INSTALL_PROGRESS=2',20,start=pos)
    except RuntimeError:
     click(s,768,631);vm.wait('CAIRN_INSTALL_PROGRESS=2',20,start=pos)
    vm.wait('CAIRN_INSTALLATION_COMPLETE',2400);vm.pump(2);screenshot(s,mode+'-complete')
    for line in vm.clean().splitlines():
     if line.startswith('CAIRN_INSTALLATION_COMPLETE root_uuid='):root_uuid=line.split('root_uuid=')[1].strip()
    checks['installation_complete']=bool(root_uuid)
    # «Reiniciar» cierra el asistente y reinicia el equipo para arrancar desde el disco.
    click(s,768,489)
  vm.wait('CAIRN_REBOOT',30);vm.p.wait(timeout=15);checks['live_reboots_after_install']=vm.p.returncode==0 and b'CAIRN_POWEROFF' not in vm.data
 finally:vm.stop(mode+'-installer.log')
 if medium=='iso':checks['installed_from_iso']=b'CAIRN_LIVE_MEDIUM=iso' in vm.data
 boot=boot_installed(target,password,root_uuid,mode);checks.update(boot['checks'])
 checks.update(inspect_disk(target,mode))
 if all(checks.values()):
  from accounts import prepare,private_write,SECRETS
  prepare();private_write(SECRETS/('installation-'+mode+'.json'),json.dumps({'username':'cairnuser','password':password,'root_uuid':root_uuid})+'\n')
 return {'passed':all(checks.values()),'checks':checks,'installer_command':vm.args,'boot_command':boot['command'],'root_uuid':root_uuid,'disk_image':str(target),'mode':mode}
def boot_installed(target,password,root_uuid,mode):
 # El medio arrancó con consola serie (última console=): el instalador la deja en la ESP.
 inherited=serial_console(target)
 qmp=WORK/(mode+'-installed-qmp.sock');qmp.unlink(missing_ok=True)
 accel,cpu,code,variables=qemu_host();vars_file=WORK/(mode+'-OVMF.fd');shutil.copy2(variables,vars_file)
 args=[qemu_binary('qemu-system-x86_64'),'-machine',f'q35,accel={accel}','-cpu',cpu,'-m','4096','-smp','4','-display','none','-serial','stdio','-monitor','none','-no-reboot','-drive',f'if=pflash,format=raw,readonly=on,file={code}','-drive',f'if=pflash,format=raw,file={vars_file}','-drive',f'file={target},format=raw,if=none,id=installed','-device','virtio-blk-pci,drive=installed,bootindex=1','-netdev','user,id=net0','-device','virtio-net-pci,netdev=net0','-vga','none','-device','virtio-vga,id=video0','-device','virtio-keyboard-pci','-device','virtio-tablet-pci','-qmp',f'unix:{qmp},server=on,wait=off']
 vm=VM(args,password)
 try:
  vm.wait('Booting `CairnOS',40)
  # Pantalla de inicio gráfica: rechaza una contraseña errónea y abre el escritorio con la buena.
  vm.wait('CAIRN_GREETER_READY',120);vm.pump(2)
  with socket.socket(socket.AF_UNIX)as c:
   c.settimeout(10);c.connect(str(qmp))
   with c.makefile('rwb')as s:
    s.readline();qmp_call(s,'qmp_capabilities');screenshot(s,mode+'-greeter')
    text(s,'incorrecta');key(s,'ret');vm.wait('CAIRN_GREETER_LOGIN_FAILED',30);vm.pump(2.7);screenshot(s,mode+'-greeter-error');vm.pump(.5)
    text(s,password);key(s,'ret');vm.wait('CAIRN_GREETER_LOGIN user=cairnuser',30);vm.pump(12);screenshot(s,mode+'-desktop-after-greeter')
  vm.wait('login:',90);vm.p.stdin.write(b'cairnuser\n');vm.p.stdin.flush();vm.wait('Password:',20);vm.p.stdin.write((password+'\n').encode());vm.p.stdin.flush();vm.wait('cairnuser$ ',20)
  cmd="id; test \"$HOME\" = /home/cairnuser && echo CAIRN_ACCOUNT_OK; test -f /etc/cairn/installed && echo CAIRN_INSTALLED_ROOT_OK; test ! -f /usr/share/cairnos/installer/manifest.json && echo CAIRN_INSTALL_MEDIA_ABSENT; cat /etc/cairn/installed; cat $HOME/.config/cairn/desktop.conf; cat $HOME/.local/state/cairn/install-apps.log; test -d $HOME/.local/share/flatpak/app/org.mozilla.firefox && echo CAIRN_BROWSER_\"\"INSTALLED; test -d $HOME/.local/share/flatpak/app/com.discordapp.Discord && echo CAIRN_APP_\"\"INSTALLED; cat $HOME/.config/cairn/pending-apps; ! grep -qE '^(browser|app)=' $HOME/.config/cairn/pending-apps 2>/dev/null && echo CAIRN_NOTHING_\"\"PENDING; test ! -e /opt/brave && echo CAIRN_NO_BUILTIN_\"\"BROWSER; n=0; while ! grep -q mapped $HOME/.local/state/cairn/shell.log 2>/dev/null; do n=$((n+1)); test $n -lt 120 || break; sleep 0.5; done; grep -q mapped $HOME/.local/state/cairn/shell.log; echo CAIRN_INSTALLED_DESKTOP_RC=$?; cat $HOME/.local/state/cairn/shell.log; sleep 2; echo CAIRN_INSTALLED_SESSION_COMPLETE; sleep 1; exit\n"
  vm.p.stdin.write(cmd.encode());vm.p.stdin.flush();vm.wait('CAIRN_POWEROFF',90);vm.p.wait(timeout=15)
  transcript=vm.clean();checks={k:m in transcript for k,m in {'uefi_root_boot':'CAIRN_PERSISTENT_ROOT_READY','new_account_login':'CAIRN_ACCOUNT_OK','installed_root':'CAIRN_INSTALLED_ROOT_OK','installer_media_removed':'CAIRN_INSTALL_MEDIA_ABSENT','uuid_matches':'root_uuid='+str(root_uuid),'preferences_persisted':'accent=azul','mode_persisted':'mode=light','wallpaper_persisted':'wallpaper=noche','browser_default':'browser=org.mozilla.firefox','browser_installed':'CAIRN_BROWSER_INSTALLED','app_installed':'CAIRN_APP_INSTALLED','nothing_pending':'CAIRN_NOTHING_PENDING','no_builtin_browser':'CAIRN_NO_BUILTIN_BROWSER','greeter_shown':'CAIRN_GREETER_READY','greeter_rejects_wrong_password':'CAIRN_GREETER_LOGIN_FAILED','greeter_login':'CAIRN_GREETER_LOGIN user=cairnuser','installed_desktop':'CAIRN_INSTALLED_DESKTOP_RC=0','desktop_mapped':'"shell":"mapped"','clean_shutdown':'CAIRN_ROOT_READONLY'}.items()};checks['serial_console_inherited']=inherited=='estaba';checks['boot_without_source_media']=not any(v in args for v in ['-kernel','-initrd','-append'])and vm.p.returncode==0
 finally:vm.stop(mode+'-installed-uefi.log')
 return {'checks':checks,'command':vm.args}
def inspect_disk(target,mode):
 import struct,zlib
 with target.open('rb')as f:
  f.seek(512);header=bytearray(f.read(512));crc=struct.unpack_from('<I',header,16)[0];header[16:20]=b'\0'*4
  f.seek(1024);table=f.read(16384);first,last=struct.unpack_from('<QQ',table,128+32)
  esp_first,esp_last=struct.unpack_from('<QQ',table,32)
  f.seek(first*512+1024);sb=f.read(1024);block_count=struct.unpack_from('<I',sb,4)[0];block_size=1024<<struct.unpack_from('<I',sb,24)[0]
  f.seek(target.stat().st_size-512);backup=bytearray(f.read(512));back_crc=struct.unpack_from('<I',backup,16)[0];backup[16:20]=b'\0'*4
 return {'gpt_primary_crc':zlib.crc32(header[:92])==crc,'gpt_backup_crc':zlib.crc32(backup[:92])==back_crc,'gpt_table_crc':zlib.crc32(table)==struct.unpack_from('<I',header,88)[0],'root_filesystem_fills_partition':block_count*block_size==(last-first+1)*512,'partition_sizes':(esp_last-esp_first+1)*512==(1024 if mode=='advanced'else 512)*1024**2 and (mode!='advanced'or(last-first+1)*512==8*1024**3)}
def main():
 p=argparse.ArgumentParser();p.add_argument('--mode',choices=['simple','advanced','both'],default='both');p.add_argument('--medio',choices=['disco','iso'],default='disco',help='iso: arranca images/cairnos.iso como memoria USB');a=p.parse_args();modes=['simple','advanced']if a.mode=='both'else[a.mode];results={}
 for mode in modes:
  try:results[mode]=install(mode,'iso' if a.medio=='iso' else 'disk')
  except Exception as e:results[mode]={'passed':False,'error':str(e)}
 if all(r['passed']for r in results.values()):
  selected='simple'if'simple'in results else'advanced'
  dest=ROOT/'images/cairn-installed.img';subprocess.run(['cp','--sparse=always','--reflink=auto',WORK/(selected+'.img'),dest],check=True)
 report={'passed':all(r['passed']for r in results.values()),'modes':results,'scope':'virtual-disks-only','unverified':['physical-installation','existing-partition-preservation','encryption','secure-boot']};(DOCS/'installation.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps(report,indent=2));return 0 if report['passed']else 1
if __name__=='__main__':raise SystemExit(main())
