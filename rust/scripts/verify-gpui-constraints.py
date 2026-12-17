#!/usr/bin/env python3
"""Compile the independent vendor prototype without editing app Cargo files."""
from pathlib import Path
import os,json,tempfile,subprocess,shutil,sys
root=Path(__file__).resolve().parents[2]
with tempfile.TemporaryDirectory(prefix='scoria-gpui-prototype-')as temporary:
 scratch=Path(temporary);(scratch/'src').mkdir()
 (scratch/'src/lib.rs').write_bytes((root/'rust/vendor/tests/public_constraints.rs').read_bytes())
 interactive='--interactive'in sys.argv
 (scratch/'src/main.rs').write_bytes((root/('rust/vendor/tests/wayland-resize-probe.rs'if interactive else'rust/vendor/tests/wayland-probe.rs')).read_bytes())
 manifest='[package]\nname='+json.dumps('scoria-gpui-resize-prototype'if interactive else'scoria-gpui-constraints-prototype')+'\nversion="0.0.0"\nedition="2024"\n\n[dependencies]\n'
 frontend='--frontend-tests'in sys.argv
 if frontend:
  shutil.copytree(root/'rust/vendor/gpui',scratch/'vendor/gpui')
  # Published GPUI unit tests reference workspace-only fonts. The filtered
  # inset transaction test never uses them; satisfy compilation with an owned
  # copy of an installed public font, without changing any vendored source.
  font=Path('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf')
  for relative in ['ibm-plex-sans/IBMPlexSans-Regular.ttf','lilex/Lilex-Regular.ttf']:
   target=scratch/'assets/fonts'/relative;target.parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(font,target)
 def source(name):return scratch/'vendor/gpui'if frontend and name=='gpui'else root/'rust/vendor'/name
 for name in ['gpui','gpui_platform_linux']:
  manifest+=name+'={path='+json.dumps(str(source(name)))+(',features=["test-support"]'if (name=='gpui_platform_linux'and'--backend-tests'in sys.argv)or(name=='gpui'and frontend)else'')+'}\n'
 if frontend:manifest+='http_client={package="gpui_http_client",version="=0.3.0",features=["test-support"]}\n'
 manifest+='\n[patch.crates-io]\n'
 for name in ['gpui','gpui_platform_linux']:
  manifest+=name+'={path='+json.dumps(str(source(name)))+'}\n'
 if frontend:manifest+='\n[workspace]\nmembers=["vendor/gpui"]\n'
 (scratch/'Cargo.toml').write_text(manifest)
 shutil.copyfile(root/'rust/app/Cargo.lock',scratch/'Cargo.lock')
 env=os.environ.copy();env.setdefault('CARGO_TARGET_DIR',str(root/'rust/app/target'))
 subprocess.run(['cargo','+1.100.1','test','--manifest-path',str(scratch/'Cargo.toml'),'--lib'],env=env,check=True)
 if '--backend-tests'in sys.argv:
  subprocess.run(['cargo','+1.100.1','test','--manifest-path',str(scratch/'Cargo.toml'),'-p','gpui_platform_linux','--lib','resize_constraints_tests'],env=env,check=True)
 if '--frontend-tests'in sys.argv:
  subprocess.run(['cargo','+1.100.1','test','--manifest-path',str(scratch/'Cargo.toml'),'-p','gpui','--features','http_client/test-support','--lib','rejected_client_inset_preserves_frontend'],env=env,check=True)
 subprocess.run(['cargo','+1.100.1','build','--manifest-path',str(scratch/'Cargo.toml')],env=env,check=True)
