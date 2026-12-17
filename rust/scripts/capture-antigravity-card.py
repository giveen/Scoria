#!/usr/bin/env python3
"""Capture actual original card markup/state with inert account transports."""
import importlib.util,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('agy_card_capture',Path(__file__).with_name('capture-native.py'))
capture=importlib.util.module_from_spec(spec);spec.loader.exec_module(capture)
def main():
    output=Path(os.environ.get('SCORIA_AGY_ORIGINAL_OUTPUT',ROOT/'rust/visual/antigravity-card-original'))
    with capture.NativeCapture(Path(os.environ.get('SCORIA_AGY_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as display:
        capture.run([str(ROOT/'node_modules/.bin/electron'),str(ROOT/'rust/scripts/capture-electron.cjs'),'--antigravity-card-screens','--no-sandbox','--disable-gpu','--force-device-scale-factor=1'],dict(display.env,SCORIA_VISUAL_OUTPUT=str(output)),timeout=240)
if __name__=='__main__':main()
