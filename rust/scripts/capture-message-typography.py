#!/usr/bin/env python3
"""Capture actual Source transcript on an owned software display/profile."""
import importlib.util, os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('typography_capture', Path(__file__).with_name('capture-native.py'))
capture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)

def main():
    output = Path(os.environ.get('SCORIA_TYPOGRAPHY_SOURCE_OUTPUT', ROOT / 'rust/visual/message-typography-original'))
    binary = Path(os.environ.get('SCORIA_TYPOGRAPHY_BINARY', ROOT / 'rust/app/target/debug/scoria'))
    with capture.NativeCapture(binary, output, software=True) as ui:
        env = ui.env.copy()
        env['SCORIA_VISUAL_OUTPUT'] = str(output)
        result = capture.run([str(ROOT/'node_modules/.bin/electron'), str(Path(__file__).with_suffix('.cjs')), '--no-sandbox', '--disable-gpu', '--force-device-scale-factor=1'], env, timeout=180, check=False)
        (output/'capture.log').write_text(result.stdout + '\n' + result.stderr)
        if result.returncode:
            raise RuntimeError('Source typography capture failed; see capture.log')

if __name__ == '__main__':
    main()
