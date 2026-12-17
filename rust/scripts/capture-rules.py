#!/usr/bin/env python3
"""Capture the real Electron Rules editor on an owned software display."""
import argparse,importlib.util,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('rules_capture',Path(__file__).with_name('capture-native.py'))
capture=importlib.util.module_from_spec(spec);spec.loader.exec_module(capture)
def main():
    parser=argparse.ArgumentParser();parser.add_argument('--ask',action='store_true');args=parser.parse_args()
    output=Path(os.environ.get('SCORIA_RULES_ORIGINAL_OUTPUT',ROOT/('rust/visual/ask-original'if args.ask else'rust/visual/rules-original')))
    binary=Path(os.environ.get('SCORIA_RULES_BINARY',ROOT/'rust/app/target/debug/scoria'))
    with capture.NativeCapture(binary,output,software=True)as display:
        env=dict(display.env,SCORIA_VISUAL_OUTPUT=str(output))
        capture.run([str(ROOT/'node_modules/.bin/electron'),str(ROOT/'rust/scripts/capture-electron.cjs'),'--ask-screens'if args.ask else'--rules-screens','--no-sandbox','--disable-gpu','--force-device-scale-factor=1'],env,timeout=240)
if __name__=='__main__':main()
