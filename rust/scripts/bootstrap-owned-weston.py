#!/usr/bin/env python3
"""Extract pinned public Ubuntu test tooling into /tmp, never install packages."""
from pathlib import Path
import argparse,hashlib,io,json,os,tarfile,urllib.request
parser=argparse.ArgumentParser();parser.add_argument('--version',choices=['13','16'],default='13');args=parser.parse_args()
destination=Path('/tmp/scoria-owned-weston'+('16'if args.version=='16'else''));destination.mkdir(mode=0o700,exist_ok=True)
if destination.is_symlink()or destination.resolve().parent!=Path('/tmp').resolve()or destination.stat().st_uid!=os.getuid():raise RuntimeError('Test tool destination must be an owned temporary directory')
if (destination/'root').is_symlink():raise RuntimeError('Refusing a symlink test root')
packages=({'weston':'bcf6f344c6d5bede9f3f601be1015b0550fa31dd8c7b3e51ac0fe34702dac73c','libweston-13-0':'ad6a150d0a21674a797091107617ddc9884a9c8b5a4edd1465636b419b05b88f'}if args.version=='13'else{'weston':'de9c14ebba15a95c1f9ee2e3f03659fde14bb5217fdb375c57340d281053963f','libweston-16-0':'b96276132e6d4d8f5722bddd459503d0508b34d2cb68935548dc2324a517b00a'})
records=[]
for package,expected in packages.items():
 name=package+('_13.0.0-4build3_amd64.deb'if args.version=='13'else'_16.0.0-1_amd64.deb')
 url='https://archive.ubuntu.com/ubuntu/pool/universe/w/weston/'+name
 data=urllib.request.urlopen(url,timeout=30).read()
 if hashlib.sha256(data).hexdigest()!=expected:raise RuntimeError('Pinned public test package checksum mismatch: '+name)
 if not data.startswith(b'!<arch>\n'):raise RuntimeError('Invalid Debian archive')
 offset=8;found=False
 while offset+60<=len(data):
  header=data[offset:offset+60];size=int(header[48:58]);member=header[:16].decode().strip().rstrip('/');offset+=60
  body=data[offset:offset+size];offset+=size+(size%2)
  if member.startswith('data.tar'):
   with tarfile.open(fileobj=io.BytesIO(body),mode='r:*')as archive:archive.extractall(destination/'root',filter='data')
   found=True
 if not found:raise RuntimeError('Test package has no data archive')
 records.append({'package':name,'url':url,'sha256':expected})
(destination/'provenance.json').write_text(json.dumps(records,indent=2)+'\n')
print(destination/'root')
