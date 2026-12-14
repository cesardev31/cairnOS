#!/usr/bin/env python3
"""Herramientas ext4 del instalador, desde fuentes upstream con hash fijado."""
import json, os, shutil, subprocess, tarfile
from pathlib import Path
from bootstrap import ROOT, SYSROOT, TARGET, download, digest, target_env

WORK=ROOT/'build/installer'
DOCS=ROOT/'docs/install'
SOURCE={'name':'e2fsprogs','version':'1.47.3',
 'url':'https://mirrors.edge.kernel.org/pub/linux/kernel/people/tytso/e2fsprogs/v1.47.3/e2fsprogs-1.47.3.tar.xz',
 'sha256':'857e6ef800feaa2bb4578fbc810214be5d3c88b072ea53c5384733a965737329',
 'checksum_source':'https://mirrors.edge.kernel.org/pub/linux/kernel/people/tytso/e2fsprogs/v1.47.3/sha256sums.asc'}

def main():
 WORK.mkdir(parents=True,exist_ok=True);DOCS.mkdir(parents=True,exist_ok=True)
 archive=ROOT/'downloads'/SOURCE['url'].split('/')[-1]
 download(SOURCE['url'],archive)
 if digest(archive)!=SOURCE['sha256']:raise RuntimeError('Hash incorrecto de e2fsprogs')
 src=WORK/'e2fsprogs-1.47.3'
 if not src.exists():
  with tarfile.open(archive) as f:f.extractall(WORK,filter='data')
 licenses=DOCS/'licenses/e2fsprogs';licenses.mkdir(parents=True,exist_ok=True)
 for p in src.rglob('COPYING*'):
  if p.is_file():
   d=licenses/p.relative_to(src);d.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(p,d)
 for p in src.glob('*'):
  if p.is_file() and (p.name.startswith('COPYING') or p.name.startswith('NOTICE')):shutil.copy2(p,licenses/p.name)
 obj=WORK/'objects';obj.mkdir(exist_ok=True)
 env=target_env();env['CFLAGS']='-O2 -g0';env['LDFLAGS']='-Wl,-z,relro,-z,now'
 with (DOCS/'tools-build.log').open('w') as log:
  def run(args):subprocess.run(list(map(str,args)),cwd=obj,env=env,stdout=log,stderr=log,check=True)
  if not (obj/'Makefile').exists():run([src/'configure','--prefix=/usr',f'--host={TARGET}','--disable-elf-shlibs','--enable-libblkid','--enable-libuuid','--disable-fsck','--disable-nls','--disable-fuse2fs','--disable-uuidd','--disable-mmp','--disable-e2initrd-helper'])
  run(['make','-j4'])
 for name in ['resize/resize2fs','misc/tune2fs']:
  dest=SYSROOT/'usr/sbin'/Path(name).name;shutil.copy2(obj/name,dest)
 (DOCS/'tools-sources.lock.json').write_text(json.dumps({**SOURCE,'verified':True,'licenses':'licenses/e2fsprogs'},indent=2)+'\n')
 dos={'name':'dosfstools','version':'4.2','url':'https://github.com/dosfstools/dosfstools/releases/download/v4.2/dosfstools-4.2.tar.gz','sha256':'64926eebf90092dca21b14259a5301b7b98e7b1943e8a201c7d726084809b527','checksum_source':'https://android-kvm.googlesource.com/buildroot/+/refs/tags/2025.02.9/package/dosfstools/dosfstools.hash'}
 archive=ROOT/'downloads'/dos['url'].split('/')[-1];download(dos['url'],archive)
 if digest(archive)!=dos['sha256']:raise RuntimeError('Hash incorrecto de dosfstools')
 src=WORK/'dosfstools-4.2'
 if not src.exists():
  with tarfile.open(archive) as f:f.extractall(WORK,filter='data')
 obj=WORK/'fat-objects';obj.mkdir(exist_ok=True)
 with (DOCS/'fat-tools-build.log').open('w') as log:
  def run(args):subprocess.run(list(map(str,args)),cwd=obj,env=env,stdout=log,stderr=log,check=True)
  if not (obj/'Makefile').exists():run([src/'configure','--prefix=/usr',f'--host={TARGET}','--without-udev'])
  run(['make','-j4'])
 shutil.copy2(obj/'src/mkfs.fat',SYSROOT/'usr/sbin/mkfs.fat')
 licenses=DOCS/'licenses/dosfstools';licenses.mkdir(parents=True,exist_ok=True)
 shutil.copy2(src/'COPYING',licenses/'COPYING')
 (DOCS/'fat-tools-sources.lock.json').write_text(json.dumps({**dos,'verified':True,'licenses':'licenses/dosfstools'},indent=2)+'\n')
 print('Herramientas ext4 y FAT construidas desde fuentes verificadas')
if __name__=='__main__':main()
