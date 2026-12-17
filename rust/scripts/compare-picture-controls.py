#!/usr/bin/env python3
"""Pair actual Appearance windows after native picture-control refinement."""
import json,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
native=ROOT/'rust/visual/native/picture-controls-smoke';out=ROOT/'rust/visual/picture-controls-comparison';out.mkdir(parents=True,exist_ok=True)
capture=json.loads((native/'capture-report.json').read_text());rows=[];pairs=[]
for frame in capture['captures']:
    theme=frame['theme'];a=ROOT/f'rust/visual/baseline/electron-{theme}-settings-appearance.png';b=native/frame['file']
    assert a.is_file() and b.is_file()
    pairs.append({'theme':theme,'original':str(a.relative_to(ROOT)),'native':str(b.relative_to(ROOT))})
    rows.append(f'<h2>{theme}</h2><div class="pair"><img alt="Electron original" src="{os.path.relpath(a,out)}"><img alt="Native GPUI" src="{os.path.relpath(b,out)}"></div>')
(out/'report.json').write_text(json.dumps({'binary_sha256':capture['binary_sha256'],'pairs':pairs},indent=2)+'\n')
(out/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria picture controls comparison</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native picture controls</h1><p>Actual windows with fresh profiles. Compare the single-line picture caption, crossed No picture tile, Add tile and selection ring. The separate native interaction captures show an actual private GTK picker, cached red picture, per-theme arrow selection, background rendering and corner removal. Fonts, spacing, settings scrolling, sidebar/chrome, transition animation and focus-visible treatment still differ. Full Appearance and platform parity remain open.</p>'+''.join(rows))
