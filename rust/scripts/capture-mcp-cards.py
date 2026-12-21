#!/usr/bin/env python3
"""Actual Source MCP settings renderer on an isolated software display/profile."""
import importlib.util,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('mcp_card_capture',Path(__file__).with_name('capture-native.py'))
capture=importlib.util.module_from_spec(spec);spec.loader.exec_module(capture)
def main():
    output=Path(os.environ.get('SCORIA_MCP_SOURCE_OUTPUT',ROOT/'rust/visual/mcp-card-original'))
    fixture=Path(os.environ.get('SCORIA_MCP_VISUAL_FIXTURE',ROOT/'rust/visual/native/mcp-card-smoke/source-fixture.json'))
    with capture.NativeCapture(Path(os.environ.get('SCORIA_MCP_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
        capture.run([str(ROOT/'node_modules/.bin/electron'),str(ROOT/'rust/scripts/capture-electron.cjs'),'--mcp-card-screens','--no-sandbox','--disable-gpu','--force-device-scale-factor=1'],dict(ui.env,SCORIA_VISUAL_OUTPUT=str(output),SCORIA_MCP_VISUAL_FIXTURE=str(fixture)),timeout=240)
if __name__=='__main__':main()
