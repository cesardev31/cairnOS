#!/usr/bin/env python3
"""Sustituye componentes desde el sysroot en una sesión viva; conserva sus ventanas.

El compositor se usa en la siguiente sesión. Los locales y los archivos de /etc
no van por aquí: se instalan con `testbed_update_disk.py` y la máquina apagada."""
import argparse
import hashlib
import json
import socket
from pathlib import Path
ROOT=Path(__file__).resolve().parent.parent
PROGRAMS=('cairn-shell','cairn-settings','cairn-monitor','cairn-calculator','cairn-games','cairn-notes','cairn-files','cairn-store','cairn-terminal','cairn-dialog','cairn-compositor','cairn-screencast')
def upload(programs,port,token):
    files=[]
    for name in programs:
        if name not in PROGRAMS: raise ValueError('Componente no permitido')
        path=ROOT/'sysroot/usr/bin'/name
        files.append((name,path))
        if name=='cairn-monitor': files.append(('org.cairnos.Monitor.desktop',ROOT/'config/base/usr/share/applications/org.cairnos.Monitor.desktop'))
        if name=='cairn-files': files.append(('org.cairnos.Files.desktop',ROOT/'config/base/usr/share/applications/org.cairnos.Files.desktop'))
        if name=='cairn-notes': files.append(('org.cairnos.Notes.desktop',ROOT/'config/desktop/org.cairnos.Notes.desktop'))
        if name=='cairn-games': files.append(('org.cairnos.Games.desktop',ROOT/'config/desktop/org.cairnos.Games.desktop'))
        if name=='cairn-calculator': files.append(('org.cairnos.Calculator.desktop',ROOT/'config/desktop/org.cairnos.Calculator.desktop'))
    with socket.create_connection(('127.0.0.1',port),timeout=30) as c:
        c.sendall(f'CAIRN-DEVSYNC-1 {token}\n{len(files)}\n'.encode())
        for name,path in files:
            with path.open('rb') as source:
                digest=hashlib.file_digest(source,'sha256').hexdigest()
            c.sendall(f'{name} {path.stat().st_size} {digest}\n'.encode())
            with path.open('rb') as f:
                while chunk:=f.read(65536):c.sendall(chunk)
        c.sendall(b'APPLY\n')
        with c.makefile('rb') as f:reply=f.readline(1024).decode().strip()
    if not reply.startswith('OK '):raise RuntimeError(reply)
    return reply
if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument('programs',nargs='*',metavar='COMPONENTE',help='Por omisión, todos')
    args=p.parse_args()
    try:
        conf=json.loads((ROOT/'build/secrets/devsync.json').read_text())
        print(upload(args.programs or PROGRAMS,conf['port'],Path(conf['token_file']).read_text().strip()))
    except (OSError,ValueError,RuntimeError) as error:
        raise SystemExit(f'No se pudo actualizar: {error}')
