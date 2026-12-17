#!/usr/bin/env python3
"""Original renderer / physical native Basalt settings screenshots."""
import json,os
from pathlib import Path
from PIL import Image,ImageChops,ImageStat
ROOT=Path(__file__).resolve().parents[2];source=ROOT/'rust/visual/basalt-card-original';native=ROOT/'rust/visual/native/basalt-card-smoke';output=ROOT/'rust/visual/basalt-card-comparison';output.mkdir(parents=True,exist_ok=True)
rows=[];report=[]
for portion,frame in [('top','initial'),('middle','middle'),('bottom','bottom')]:
    a=source/f'electron-basalt-basalt-card-{portion}.png';b=native/f'gpui-state-basalt-card-{frame}.png'
    with Image.open(a).convert('RGB')as old,Image.open(b).convert('RGB')as new:report.append({'portion':portion,'source_size':old.size,'native_size':new.size,'mean_absolute_rgb_difference':sum(ImageStat.Stat(ImageChops.difference(old,new)).mean)/3 if old.size==new.size else None})
    rows.append(f'<h2>{portion}</h2><div class="pair"><img alt="Electron original" src="{os.path.relpath(a,output)}"><img alt="Native GPUI" src="{os.path.relpath(b,output)}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n');(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria Basalt card comparison</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native Basalt card</h1><p>Original Settings.initBasalt closures paint matching owned status/metrics/model data. Native frames come from actual owned HTTP and a sleeping mock child. Paths, ports and live timestamps are fixtures; fonts, focus, placement, native selector structure, scroll offsets and animation differ. These images measure differences and do not assert pixel equality.</p>'+''.join(rows));print(json.dumps(report,indent=2))
