#!/usr/bin/env python3
"""Compare unchanged Electron provider cards with physical native captures."""
import json, os
from pathlib import Path
from PIL import Image, ImageChops, ImageStat
ROOT=Path(__file__).resolve().parents[2]
source=ROOT/'rust/visual/provider-cards-original';native=ROOT/'rust/visual/native/provider-cards-smoke';output=ROOT/'rust/visual/provider-cards-comparison';output.mkdir(parents=True,exist_ok=True)
rows=[];report=[]
for provider in ['anthropic','deepseek','openrouter','local','custom']:
    for suffix in ['', '-bottom'] if provider in ['local','custom'] else ['']:
        a=source/f'electron-basalt-provider-{provider}-card{suffix}.png';b=native/f'gpui-state-provider-{provider}-initial{suffix}.png'
        with Image.open(a).convert('RGB') as old,Image.open(b).convert('RGB') as new:report.append({'provider':provider,'portion':suffix or 'top','source_size':old.size,'native_size':new.size,'mean_absolute_rgb_difference':sum(ImageStat.Stat(ImageChops.difference(old,new)).mean)/3 if old.size==new.size else None})
        rows.append(f'<h2>{provider}{suffix}</h2><div class="pair"><img alt="Electron original" src="{os.path.relpath(a,output)}"><img alt="Native GPUI" src="{os.path.relpath(b,output)}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria provider cards comparison</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native</h1><p>Original renderer cards and isolated native profiles use the same provider types. The original local fixture starts accepted with a small window; the native local profile discovers that catalogue asynchronously. Loopback port numbers differ. Compare card structure, branding, hints and fields; fonts, spacing, scroll position, focus, window chrome and Source animated transitions differ. These images do not assert pixel equality.</p>'+''.join(rows))
print(json.dumps(report,indent=2))
