#!/usr/bin/env python3
"""Unmodified Electron header controls on an owned software display/profile."""
import importlib.util,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('header_capture',Path(__file__).with_name('capture-native.py'))
capture=importlib.util.module_from_spec(spec);spec.loader.exec_module(capture)
def main():
 output=Path(os.environ.get('SCORIA_HEADER_SOURCE_OUTPUT',ROOT/'rust/visual/header-original'))
 with capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True)as ui:
  env=ui.env.copy();env['SCORIA_VISUAL_OUTPUT']=str(output)
  result=capture.run([str(ROOT/'node_modules/.bin/electron'),str(ROOT/'rust/scripts/capture-electron.cjs'),'--header-screens','--no-sandbox','--disable-gpu','--force-device-scale-factor=1'],env,timeout=240,check=False)
  (output/'capture.log').write_text(result.stdout+'\n'+result.stderr)
  if result.returncode:raise RuntimeError('Source header capture failed; see capture.log')
if __name__=='__main__':main()
