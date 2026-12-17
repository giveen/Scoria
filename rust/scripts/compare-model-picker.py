#!/usr/bin/env python3
"""Compare actual original and native model chooser fixtures without parity thresholds."""
import json,os
from pathlib import Path
from PIL import Image,ImageChops,ImageStat
ROOT=Path(__file__).resolve().parents[2];source=ROOT/'rust/visual/model-picker-original';native=ROOT/'rust/visual/native/model-picker-smoke';output=ROOT/'rust/visual/model-picker-comparison';output.mkdir(parents=True,exist_ok=True)
pairs=[('Grouped catalogue and selected company','model-groups','model-groups-selected-company-open'),('Compact-before-switch confirmation','model-switch-confirm','switch-cancel-confirm')];rows=[];report=[]
for name,a,b in pairs:
    a=source/f'electron-basalt-{a}.png';b=native/f'gpui-state-{b}.png'
    with Image.open(a).convert('RGB') as old,Image.open(b).convert('RGB') as new:report.append({'name':name,'source_size':old.size,'native_size':new.size,'mean_absolute_rgb_difference':sum(ImageStat.Stat(ImageChops.difference(old,new)).mean)/3 if old.size==new.size else None})
    rows.append(f'<h2>{name}</h2><div class="pair"><img alt="Electron original" src="{os.path.relpath(a,output)}"><img alt="Native GPUI" src="{os.path.relpath(b,output)}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria model chooser comparison</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native</h1><p>Both catalogues have seven Alpha models, six Beta models, one excluded small-window model, and the same selected model. Both confirmation screens have the same two message bodies and 128K-to-256K model change. Native tests exercise physical keys and clicks plus owned HTTP. Source captures invoke the original renderer. The native centered list, typography, focus background, veil, button shape, and placement differ; Electron uses composer anchoring, background/focus blur and animated drum effects. These screenshots do not establish visual or complete multi-model parity.</p>'+''.join(rows))
print(json.dumps(report,indent=2))
