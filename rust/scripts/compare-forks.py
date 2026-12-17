#!/usr/bin/env python3
"""Observed source/native fork workflows using the same source-format history."""
import json,os
from pathlib import Path
from PIL import Image,ImageChops,ImageStat
ROOT=Path(__file__).resolve().parents[2];source=ROOT/'rust/visual/baseline-forks';native=ROOT/'rust/visual/native/fork-smoke';output=ROOT/'rust/visual/fork-comparison';output.mkdir(parents=True,exist_ok=True)
pairs=[('Original source history','initial','initial'),('Fork before the user question','user-question','user-question-restored'),('Fork after the assistant turn','assistant','assistant-fork')];rows=[];report=[]
for name,a,b in pairs:
    a=source/f'electron-basalt-fork-{a}.png';b=native/f'gpui-state-fork-{b}.png'
    with Image.open(a).convert('RGB') as old,Image.open(b).convert('RGB') as new:report.append({'name':name,'source_size':old.size,'native_size':new.size,'mean_absolute_rgb_difference':sum(ImageStat.Stat(ImageChops.difference(old,new)).mean)/3 if old.size==new.size else None})
    rows.append(f'<h2>{name}</h2><div class="pair"><img src="{os.path.relpath(a,output)}"><img src="{os.path.relpath(b,output)}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria forks</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native</h1><p>Both sides start with the same question, cached document/video metadata, assistant body and owned image bytes. The source captures invoke actual Chat.forkAt/Library.fork. Native user forks additionally preserve cached file/video/provider metadata until submitted; the source restores only text and embedded image files. Native assistant capture follows a separate edited user fork, so its sidebar contains that additional branch. Native action rows, branch marker, tree presentation, image size and spacing differ visibly; these comparisons do not establish full visual parity.</p>'+''.join(rows))
print(json.dumps(report,indent=2))
