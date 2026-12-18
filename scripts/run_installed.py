#!/usr/bin/env python3
"""Arranca el disco instalado en el banco de pruebas, sin medio externo."""
import argparse,platform,shutil,subprocess,json
from pathlib import Path
from testbed import qemu_host,qemu_binary
ROOT=Path(__file__).resolve().parent.parent

def main():
 p=argparse.ArgumentParser();p.add_argument('--image',type=Path,default=ROOT/'images/cairn-installed.img');p.add_argument('--headless',action='store_true')
 p.add_argument('--memory',type=int,default=4096,help='MiB de RAM');p.add_argument('--cores',type=int,default=2);p.add_argument('--threads',type=int,default=2)
 p.add_argument('--fullscreen',action='store_true');p.add_argument('--no-sound',dest='sound',action='store_false',help='Sin altavoces ni micrófono');a=p.parse_args()
 if not a.image.is_file():raise SystemExit('El destino debe ser un archivo de disco virtual existente.')
 with a.image.open('rb')as f:f.seek(512);gpt=f.read(8)==b'EFI PART'
 if not gpt:raise SystemExit(f'{a.image} está vacío: primero termina la instalación con scripts/run_installer.py y cierra esa ventana.')
 acc,cpu,code,variables=qemu_host();work=ROOT/'build/installer/runtime';work.mkdir(parents=True,exist_ok=True);var=work/'OVMF.fd'
 if not var.exists():shutil.copy2(variables,var)
 display='none'if a.headless else('gtk,gl=on'if platform.system()=='Linux'else'cocoa')
 gpu='virtio-vga-gl'if not a.headless and platform.system()=='Linux'else'virtio-vga'
 cmd=[qemu_binary('qemu-system-x86_64'),'-machine',f'q35,accel={acc}','-cpu',cpu,'-m',str(a.memory),'-smp',f'{a.cores*a.threads},sockets=1,cores={a.cores},threads={a.threads}','-display',display,'-serial','stdio','-monitor','none','-drive',f'if=pflash,format=raw,readonly=on,file={code}','-drive',f'if=pflash,format=raw,file={var}','-drive',f'file={a.image.resolve()},format=raw,if=none,id=installed','-device','virtio-blk-pci,drive=installed,bootindex=1','-device','virtio-rng-pci','-netdev','user,id=net0','-device','virtio-net-pci,netdev=net0','-vga','none','-device',gpu,'-device','virtio-keyboard-pci','-device','virtio-tablet-pci']
 dev=ROOT/'build/secrets/devsync.json'
 if dev.exists():
  conf=json.loads(dev.read_text())
  if Path(conf['image']).resolve()==a.image.resolve():
   net=cmd.index('user,id=net0');cmd[net]+=f",hostfwd=tcp:127.0.0.1:{conf['port']}-:7823"
 if a.sound:
  # Altavoces y micrófono del anfitrión; el micrófono solo se abre si el invitado graba.
  cmd+=['-audiodev',f"{'pipewire'if platform.system()=='Linux'else'coreaudio'},id=sound",'-device','ich9-intel-hda','-device','hda-duplex,audiodev=sound']
 if a.fullscreen and not a.headless:cmd.append('-full-screen')
 print('Cuenta de prueba: build/secrets/installation-simple.json (archivo privado).')
 print('En modo sin pantalla, selecciona «CairnOS (consola serie)» en GRUB.')
 return subprocess.call(cmd)
if __name__=='__main__':raise SystemExit(main())
