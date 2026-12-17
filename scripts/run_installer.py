#!/usr/bin/env python3
"""Arranca el medio de instalación con pantalla y un disco vacío, para instalar a mano en el banco de pruebas."""
import argparse,platform,subprocess
from pathlib import Path
from testbed_base import command, live_command
ROOT=Path(__file__).resolve().parent.parent

def main():
 p=argparse.ArgumentParser();p.add_argument('--target',type=Path,default=ROOT/'images/cairn-manual.img')
 p.add_argument('--size',type=int,default=24,help='GiB del disco destino');p.add_argument('--memory',type=int,default=4096)
 p.add_argument('--cores',type=int,default=2);p.add_argument('--threads',type=int,default=2);p.add_argument('--fullscreen',action='store_true');a=p.parse_args()
 live=ROOT/'build/installer/runtime/manual-live.ext4';live.parent.mkdir(parents=True,exist_ok=True)
 subprocess.run(['cp','--sparse=always','--reflink=auto',ROOT/'images/cairn-live.ext4',live],check=True)
 a.target.unlink(missing_ok=True)
 with a.target.open('wb')as f:f.truncate(a.size*1024**3)
 args=live_command(live);linux=platform.system()=='Linux'
 args[args.index('-display')+1]='gtk,gl=on'if linux else'cocoa'
 args[args.index('-m')+1]=str(a.memory);args[args.index('-smp')+1]=f'{a.cores*a.threads},sockets=1,cores={a.cores},threads={a.threads}'
 args+=['-vga','none','-device','virtio-vga-gl'if linux else'virtio-vga','-device','virtio-keyboard-pci','-device','virtio-tablet-pci',
  '-drive',f'file={a.target.resolve()},format=raw,if=none,id=destination','-device','virtio-blk-pci,drive=destination,serial=CAIRN_DESTINATION']
 if a.fullscreen:args.append('-full-screen')
 print(f'Disco destino: {a.target}. Al terminar, arráncalo con: python3 scripts/run_installed.py --image {a.target} --fullscreen')
 return subprocess.call(args)
if __name__=='__main__':raise SystemExit(main())
