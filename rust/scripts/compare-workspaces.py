#!/usr/bin/env python3
"""Compare actual original/native kind and draft fixtures without claiming pixel parity."""
import json,os
from pathlib import Path
from PIL import Image,ImageChops,ImageStat
ROOT=Path(__file__).resolve().parents[2]
source=ROOT/'rust/visual/baseline-workspaces';native=ROOT/'rust/visual/native/workspace-smoke';output=ROOT/'rust/visual/workspace-comparison';output.mkdir(parents=True,exist_ok=True)
pairs=[('Imported Scoria record','agent','imported-agent'),('Imported plain record and unsent image','plain','imported-plain'),('Restored Chat draft after navigation','restored-draft','restored-plain-draft')]
rows=[];report=[]
for name,old,new in pairs:
    old=source/f'electron-basalt-workspace-{old}.png';new=native/f'gpui-state-workspace-{new}.png'
    with Image.open(old).convert('RGB') as a,Image.open(new).convert('RGB') as b:
        report.append({'name':name,'source_size':a.size,'native_size':b.size,'mean_absolute_rgb_difference':sum(ImageStat.Stat(ImageChops.difference(a,b)).mean)/3 if a.size==b.size else None})
    rows.append(f'<h2>{name}</h2><div class="pair"><img src="{os.path.relpath(old,output)}"><img src="{os.path.relpath(new,output)}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria workspace modes</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}h2{margin-top:32px}</style><h1>Electron source / GPUI native</h1><p>Both sides use the same imported history, draft image, completed plain-turn bodies and draft text. Native completed turns come from an owned loopback provider; source completed bodies are inserted through its actual restore renderer. Native screenshot of the Scoria record follows a completed plain turn, so its sidebar includes that additional plain record only when Chat is selected. Model chrome, action rows, project labels, spacing and folder naming differ. Source workspace background-turn concurrency and per-workspace split/editor restoration remain required gaps; these screens do not establish full parity.</p>'+''.join(rows))
print(json.dumps(report,indent=2))
