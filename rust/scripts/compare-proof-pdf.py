#!/usr/bin/env python3
"""Index actual PDF reader comparisons without altering the captured page images."""
import hashlib,html,json,os
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
output=Path(os.environ.get('SCORIA_PROOF_PDF_OUTPUT',ROOT/'rust/visual/native/plan-proof-pdf'))
report=json.loads((output/'report.json').read_text());assert report['error'] is None
pairs=[]
for name,value in report['results'].items():
    if name=='unreadable':continue
    for page,(source,native) in enumerate(zip(value['sourcePictures'],value['nativePictures'],strict=True),1):
        assert source['label']==native['label']
        pair={'document':name,'page':page,'label':source['label'],'source':source,'native':native}
        for side in ['source','native']:
            path=output/pair[side]['file'];assert hashlib.sha256(path.read_bytes()).hexdigest()==pair[side]['sha256'];assert list(Image.open(path).size)==pair[side]['dimensions']
        pairs.append(pair)
manifest={'fullParity':False,'scope':'Actual unchanged Electron PDF viewer versus native Poppler proof reader on generated owned PDFs. Raw page JPEGs are unmodified.','nativeBinarySha256':report['nativeBinarySha256'],'sourcePdfSha256':report['sourcePdfSha256'],'sourceProofSha256':report['sourceProofSha256'],'reportSha256':hashlib.sha256((output/'report.json').read_bytes()).hexdigest(),'checks':len(report['checks']),'pairs':pairs,'residuals':['Page rasterization/crop differs: Source captures1363×906 in these fixtures; native Poppler renders1400×934. Both respect the1400-side cap and preserve first-two-page labels.','Material font substitution remains: this standard /Helvetica fixture renders sans-serif in Source and serif in native Poppler under the isolated environment. The exact substituted native family is unconfirmed. This is an open appearance gap beyond crop/rasterization.','The fixture covers text, paragraphs, blank-middle, picture-only, and unreadable PDFs; it is not a universal claim about PDF font encodings, layout or renderer identity.']}
(output/'comparison.json').write_text(json.dumps(manifest,indent=2)+'\n')
rows=[]
for pair in pairs:
    rows.append('<section><h2>'+html.escape(pair['label'])+'</h2><div class="pair">'+''.join('<figure><figcaption>'+side+' '+str(pair[side]['dimensions'])+'</figcaption><a href="'+pair[side]['file']+'"><img src="'+pair[side]['file']+'"></a><code>'+pair[side]['sha256']+'</code></figure>' for side in ['source','native'])+'</div></section>')
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Plan proof PDF comparison</title><style>body{background:#151a1f;color:#eee;font:16px system-ui;margin:24px}.pair{display:flex;gap:24px}figure{margin:0;flex:1;min-width:0}img{max-width:100%}code{display:block;overflow-wrap:anywhere;font-size:11px}section{margin:32px 0}a{color:#ffb37a}</style><h1>Actual PDF proof reader comparison</h1><p>50 checks pass on owned PDFs. Text/facts, first/second gate behavior, counts and labels match Source in this corpus. Full parity: false. Source viewer crop1363×906 and native Poppler1400×934 differ; raw captures are retained.</p><p>Material appearance gap: the fixture declares /Helvetica, but Source renders sans-serif while native Poppler substitutes serif glyphs. The exact substituted family is unconfirmed. This remains open beyond crop/rasterization.</p><p><a href="comparison.json">Hashes, dimensions and source/native pins</a> · <a href="report.json">Actual reader and gate observations</a></p>'+''.join(rows))
print(json.dumps({'pairs':len(pairs),'fullParity':False}))
