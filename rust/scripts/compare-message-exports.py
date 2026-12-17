#!/usr/bin/env python3
"""Build an observed source/native export gallery, without declaring pixel parity."""
import html
import json
import subprocess
from pathlib import Path
from PIL import Image,ImageChops,ImageStat

ROOT=Path(__file__).resolve().parents[2]
source=ROOT/'rust/visual/baseline-exports'
native=ROOT/'rust/visual/native/message-export-smoke'
output=ROOT/'rust/visual/message-export-comparison';output.mkdir(parents=True,exist_ok=True)
for name,path in [('electron',source/'original-chat.pdf'),('gpui',native/'exports/chat.pdf')]:
    subprocess.run(['pdftoppm','-png','-singlefile','-r','96',str(path),str(output/f'{name}-pdf')],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
pairs=[('Message download controls',source/'electron-basalt-message-export-controls.png',native/'gpui-state-exports-conversation-download-controls.png'),('Chat export menu',source/'electron-basalt-chat-export-menu.png',native/'gpui-state-exports-chat-export-menu.png'),('Printed transcript',output/'electron-pdf.png',output/'gpui-pdf.png')]
report={'checks':{},'pairs':[]}
for name,old,new in [('message Markdown',source/'original-message.md',native/'exports/message.md'),('chat Markdown',source/'original-chat.md',native/'exports/chat.md'),('chat HTML',source/'original-chat.html',native/'exports/chat.html')]:
    report['checks'][name]=old.read_bytes()==new.read_bytes()
    assert report['checks'][name],f'{name} differs from actual original export'
rows=[]
for title,old,new in pairs:
    with Image.open(old).convert('RGB') as a,Image.open(new).convert('RGB') as b:
        metric=sum(ImageStat.Stat(ImageChops.difference(a,b)).mean)/3 if a.size==b.size else None
        report['pairs'].append({'name':title,'source_size':a.size,'native_size':b.size,'mean_absolute_rgb_difference':metric})
    oldrel=Path(__import__('os').path.relpath(old,output));newrel=Path(__import__('os').path.relpath(new,output))
    rows.append(f'<h2>{html.escape(title)}</h2><div class="pair"><img src="{oldrel}"><img src="{newrel}"></div>')
(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria message exports</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}h2{margin-top:32px}</style><h1>Electron source / GPUI native</h1><p>Same public transcript fixture. Native assistant ledger rows remain separate; source groups a tool-assisted part. Menus retain current native layout. Save dialog filters are not exposed by the GPUI API. Markdown and HTML bytes are compared exactly; PDF appearance is observed below.</p>'+''.join(rows))
print(json.dumps(report,indent=2))
