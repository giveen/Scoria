#!/usr/bin/env python3
"""Refresh bounded Look controls comparison from actual window captures."""
import json,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
native=ROOT/'rust/visual/native/look-smoke';out=ROOT/'rust/visual/look-comparison';out.mkdir(parents=True,exist_ok=True)
capture=json.loads((native/'capture-report.json').read_text());rows=[];pairs=[]
for frame in capture['captures']:
    theme=frame['theme'];a=ROOT/f'rust/visual/baseline/electron-{theme}-settings-appearance.png';b=native/frame['file']
    assert a.is_file() and b.is_file()
    pairs.append({'theme':theme,'original':str(a.relative_to(ROOT)),'native':str(b.relative_to(ROOT))})
    rows.append(f'<h2>{theme}</h2><div class="pair"><img alt="Electron original" src="{os.path.relpath(a,out)}"><img alt="Native GPUI" src="{os.path.relpath(b,out)}"></div>')
(out/'report.json').write_text(json.dumps({'binary_sha256':capture['binary_sha256'],'pairs':pairs},indent=2)+'\n')
(out/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria Look comparison</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native Look controls</h1><p>Actual windows. This update restores the source Default swatch presentation, source color values, outer selection rings, matching-color order and keyboard control. Fonts, row spacing, picture controls, sidebar/chrome and motion still differ. Full Appearance parity remains open. A separate native interaction image shows the reordered Bone/Ink pair; exact order and keyboard behavior are checked against the unchanged original code.</p>'+''.join(rows))
