#!/usr/bin/env python3
"""Observed original/native message action screens; no pixel-parity assertion."""
import json,os
from pathlib import Path
from PIL import Image,ImageChops,ImageStat
ROOT=Path(__file__).resolve().parents[2]
source=ROOT/'rust/visual/baseline-message-actions';native=ROOT/'rust/visual/native/message-edit-smoke';output=ROOT/'rust/visual/message-edit-comparison';output.mkdir(parents=True,exist_ok=True)
pairs=[('Initial four-message transcript',source/'electron-plain-message-actions.png',native/'gpui-state-message-edit-initial-actions.png'),('Inline editor',source/'electron-inline-message-editor.png',native/'gpui-state-message-edit-edit-selected-text.png')]
rows=[];report=[]
for name,old,new in pairs:
    with Image.open(old).convert('RGB') as a,Image.open(new).convert('RGB') as b:
        report.append({'name':name,'source_size':a.size,'native_size':b.size,'mean_absolute_rgb_difference':sum(ImageStat.Stat(ImageChops.difference(a,b)).mean)/3 if a.size==b.size else None})
    rows.append(f'<h2>{name}</h2><div class="pair"><img src="{os.path.relpath(old,output)}"><img src="{os.path.relpath(new,output)}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria edit and regenerate</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}h2{margin-top:32px}</style><h1>Electron source / GPUI native</h1><p>Initial transcript bodies use the same four-message fixture. Native regeneration deliberately repairs the proven source assistant-index defect. The editor pair compares actual original selected question with the native cancelled-edit trial after regeneration; their history and entered text differ. Provider chrome and native action-row styling differ. These are observed screens, not a parity waiver.</p>'+''.join(rows))
print(json.dumps(report,indent=2))
