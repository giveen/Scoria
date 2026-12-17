#!/usr/bin/env python3
"""Retain actual Chromium computed-animation samples; no hand-written oracle."""
from pathlib import Path
import hashlib,json
ROOT=Path(__file__).resolve().parents[2]
def main():
    report=ROOT/'rust/visual/antigravity-card-original-visual/report.json';record=json.loads(report.read_text());assert not record.get('error')
    files=['src/styles/media-settings.css','src/styles/shell.css','src/styles/tokens.css']
    output={'source':'Actual original Antigravity waiting node: paused CSSAnimation.currentTime and getComputedStyle; private Electron display/profile; inert account transport.','owners':{file:hashlib.sha256((ROOT/file).read_bytes()).hexdigest()for file in files},'wave':record['accountWave'],'colors':record['accountColors'],'geometry':record['antigravityMetrics']}
    target=ROOT/'rust/app/tests/support/account-waiting.json';target.write_text(json.dumps(output,indent=2)+'\n');print(target)
if __name__=='__main__':main()
