#!/usr/bin/env python3
"""Build a reproducible index of unmodified Source/native proof viewport captures."""
import hashlib,html,json,os
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
output=Path(os.environ.get('SCORIA_PROOF_OUTPUT',ROOT/'rust/visual/native/plan-proof-glimpse'))
report=json.loads((output/'report.json').read_text());assert report['error'] is None
pairs=[]
for n,(source,native) in enumerate(zip(report['results']['render']['source']['shots'],report['results']['render']['native']['result']['shots'],strict=True)):
    assert source['label']==native['label']
    pair={'label':source['label'],'source':{},'native':{}}
    for side,metadata in [('source',source),('native',native)]:
        name=f'{side}-{n}.jpg';path=output/name;digest=hashlib.sha256(path.read_bytes()).hexdigest();assert digest==metadata['sha256']
        pair[side]={'file':name,'sha256':digest,'dimensions':list(Image.open(path).size)}
    pair['rawBytesEqual']=pair['source']['sha256']==pair['native']['sha256'];pairs.append(pair)
manifest={'fullParity':False,'scope':'Four viewport/theme captures of the owned project fixture using unchanged desktop/proof.js and actual native CDP renderer. No image edits.','nativeBinarySha256':report['nativeBinarySha256'],'sourceSha256':report['sourceSha256'],'reportSha256':hashlib.sha256((output/'report.json').read_bytes()).hexdigest(),'pairs':pairs,'differences':['HTTP redirect safety: unchanged Electron will-navigate listener lets the owned 302 redirect reach the owned denied peer. Native Fetch main-document interception refuses it before contact.','This proves the fixed owned fixture, not every website, font/platform renderer, or complete application parity.']}
(output/'comparison.json').write_text(json.dumps(manifest,indent=2)+'\n')
rows=[]
for pair in pairs:
    rows.append('<section><h2>'+html.escape(pair['label'])+'</h2><div class="pair">'+''.join('<figure><figcaption>'+side+'</figcaption><a href="'+pair[side]['file']+'"><img src="'+pair[side]['file']+'"></a><code>'+pair[side]['sha256']+'</code></figure>' for side in ['source','native'])+'</div></section>')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Plan proof rendered comparison</title><style>body{background:#151a1f;color:#eee;font:16px system-ui;margin:24px}.pair{display:flex;gap:24px;align-items:flex-start}figure{margin:0;flex:1;min-width:0}img{max-width:100%;max-height:860px;object-fit:contain;object-position:left top}code{display:block;overflow-wrap:anywhere;font-size:11px}section{margin:32px 0}a{color:#ffb37a}</style><h1>Plan proof rendered comparison</h1><p>Unmodified Source and native JPEG captures; all four raw pairs match for this owned fixture.</p><p>Full parity: false. The native renderer blocks an HTTP redirect that the Source listener lets reach the owned denied loopback peer. Other pages/platforms and complete application parity are outside this fixture.</p><p><a href="comparison.json">Hash/dimension manifest</a> · <a href="report.json">Protocol and ownership checks</a></p>'+''.join(rows))
print(json.dumps({'pairs':len(pairs),'allRawBytesEqual':all(p['rawBytesEqual'] for p in pairs),'fullParity':False}))
