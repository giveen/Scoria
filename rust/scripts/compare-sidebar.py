#!/usr/bin/env python3
"""Source/native sidebar fixtures; describe visible differences without a parity score."""
import json,os
from pathlib import Path
from PIL import Image,ImageChops,ImageStat
ROOT=Path(__file__).resolve().parents[2];source=ROOT/'rust/visual/baseline-sidebar';native=ROOT/'rust/visual/native/sidebar-sections-smoke';output=ROOT/'rust/visual/sidebar-comparison';output.mkdir(parents=True,exist_ok=True)
pairs=[('Home previews and saved folds','home-previews','home-preview-and-folded-projects'),('Show less retains the active family','active-family','active-late-family'),('Routine and project sections','projects-routines','expanded-project-and-routines')];rows=[];report=[]
for name,a,b in pairs:
    a=source/f'electron-basalt-sidebar-{a}.png';b=native/f'gpui-state-sidebar-{b}.png'
    with Image.open(a).convert('RGB') as old,Image.open(b).convert('RGB') as new:report.append({'name':name,'source_size':old.size,'native_size':new.size,'mean_absolute_rgb_difference':sum(ImageStat.Stat(ImageChops.difference(old,new)).mean)/3 if old.size==new.size else None})
    rows.append(f'<h2>{name}</h2><div class="pair"><img src="{os.path.relpath(a,output)}"><img src="{os.path.relpath(b,output)}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria sidebar sections</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native</h1><p>Both sides load the same saved source-format histories, private user photo, routines and project groups. The historical row timestamps are fixed; next-run labels use the current capture date. Home/Project/Routine folds, source family trimming, row previews/timestamps, row marks/icons, hover split/pin/more actions, unread glow, blurred veiled protected titles and the anchored routine editor are implemented; these captured pairs may predate the newest row/routine panel changes, and spacing/typography/glass/blur approximation still need fresh visual review, so these frames do not establish full sidebar or application visual parity.</p>'+''.join(rows))
print(json.dumps(report,indent=2))
