#!/usr/bin/env python3
"""Compare actual source/native sidebar rows from the same saved chat index."""
import json,os
from pathlib import Path
from PIL import Image,ImageChops,ImageStat
ROOT=Path(__file__).resolve().parents[2];source=ROOT/'rust/visual/baseline-chat-tree';native=ROOT/'rust/visual/native/chat-tree-smoke';output=ROOT/'rust/visual/chat-tree-comparison';output.mkdir(parents=True,exist_ok=True)
pairs=[('Pinned and descendant families','families','source-family-tree'),('Flat Archive and Trash','archive-trash','flat-archive-trash')];rows=[];report=[]
for name,a,b in pairs:
    a=source/f'electron-basalt-chat-tree-{a}.png';b=native/f'gpui-state-chat-tree-{b}.png'
    with Image.open(a).convert('RGB') as old,Image.open(b).convert('RGB') as new:report.append({'name':name,'source_size':old.size,'native_size':new.size,'mean_absolute_rgb_difference':sum(ImageStat.Stat(ImageChops.difference(old,new)).mean)/3 if old.size==new.size else None})
    rows.append(f'<h2>{name}</h2><div class="pair"><img src="{os.path.relpath(a,output)}"><img src="{os.path.relpath(b,output)}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria chat families</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native</h1><p>Both sides load the same 14 saved chat records. Parent-first family ordering, two-step fork indentation, pinned boundaries and recency-ordered flat Archive/Trash sections follow actual ChatList.tree and render filters. Native rows now include the Source preview/timestamp layout, row marks/icons, hover row actions, unread glow and veiled locked titles; these captured pairs may predate the newest visual changes, and folder widgets/hover focus-within/pin refusal/glass/blur approximation still need visual review. These screenshots establish implemented behavior and visible differences, not complete sidebar visual parity.</p>'+''.join(rows))
print(json.dumps(report,indent=2))
