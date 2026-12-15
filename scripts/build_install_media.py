#!/usr/bin/env python3
"""Medio de instalación con raíz inmutable verificada; solo archivos de imagen."""
import hashlib,json,shutil,subprocess,tomllib
from pathlib import Path
from bootstrap import ROOT,SYSROOT,digest
from root_image import build,install_shadow,offline
WORK=ROOT/'build/installer';PAYLOAD=WORK/'payload';DOCS=ROOT/'docs/install'
BOOT=tomllib.loads((ROOT/'config/resources.toml').read_text())['boot']

def main():
 WORK.mkdir(parents=True,exist_ok=True);PAYLOAD.mkdir(exist_ok=True);DOCS.mkdir(parents=True,exist_ok=True)
 for name in ['cairn-onboarding','cairn-installer']:
  if not (SYSROOT/'usr/bin'/name).exists():raise RuntimeError('Construye primero build_compositor.py')
 shutil.copytree(DOCS/'licenses',SYSROOT/'usr/share/licenses/installer-tools',dirs_exist_ok=True)
 for f in ['tools-sources.lock.json','fat-tools-sources.lock.json']:
  shutil.copy2(DOCS/f,SYSROOT/'usr/share/cairnos'/f)
 system=WORK/'system.ext4'
 if system.exists():offline(system);system.unlink()
 build(system)
 install_shadow(system,'!')
 root=PAYLOAD/'root.ext4'
 if root.exists():root.unlink()
 subprocess.run(['cp','--sparse=always','--reflink=auto',system,root],check=True)
 with (DOCS/'payload-build.log').open('w') as log:
  result=subprocess.run(['e2fsck','-fy',root],stdout=log,stderr=log)
  if result.returncode not in (0,1):raise RuntimeError('e2fsck del contenido falló')
  subprocess.run(['resize2fs','-M',root],stdout=log,stderr=log,check=True)
  if not (ROOT/'images/BOOTX64.EFI').is_file():raise RuntimeError('Falta el cargador; ejecuta `make loader`')
  shutil.copy2(ROOT/'images/BOOTX64.EFI',PAYLOAD/'BOOTX64.EFI')
 shutil.copy2(ROOT/f"images/vmlinuz-{BOOT['kernel_release']}",PAYLOAD/'vmlinuz')
 shutil.copy2(ROOT/'images/initramfs.cpio.gz',PAYLOAD/'initramfs.cpio.gz')
 manifest={'root_sha256':digest(root),'root_bytes':root.stat().st_size,'files':{name:digest(PAYLOAD/name) for name in ['BOOTX64.EFI','vmlinuz','initramfs.cpio.gz']}}
 (PAYLOAD/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n');(DOCS/'payload.json').write_text(json.dumps(manifest,indent=2)+'\n')
 live=ROOT/'images/cairn-live.ext4'
 if live.exists():offline(live);live.unlink()
 build(live,installer_payload=PAYLOAD)
 print('Medio preparado:',live,'; contenido:',root.stat().st_size,'bytes')
if __name__=='__main__':main()
