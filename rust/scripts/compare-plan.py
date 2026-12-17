#!/usr/bin/env python3
"""Pair unmodified actual Source/native PlanIsland endpoint captures."""
import hashlib,html,json
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
output=ROOT/'rust/visual/plan-comparison';output.mkdir(parents=True,exist_ok=True)
report=json.loads((ROOT/'rust/visual/native/plan-smoke/report.json').read_text());assert report['error']is None and all(check['passed']for check in report['checks'])
pairs=[]
for name in ['active','panel','proof','waiting','waiting-panel','finished','finished-panel']:
 source=ROOT/f'rust/visual/plan-original/electron-basalt-plan-{name}.png';native=ROOT/f'rust/visual/native/plan-smoke/gpui-state-plan-{name}.png'
 for path in [source,native]:
  with Image.open(path)as image:assert image.size==(1280,840),(path,image.size)
 pairs.append({'screen':name,'source':str(source.relative_to(ROOT)),'native':str(native.relative_to(ROOT)),'source_sha256':hashlib.sha256(source.read_bytes()).hexdigest(),'native_sha256':hashlib.sha256(native.read_bytes()).hexdigest()})
manifest={'binary_sha256':report['binary_sha256'],'native_checks':len(report['checks']),'pairs':pairs,'notes':['Actual Source PlanIsland methods and native saved-plan UI use the identical owned fixture. PNGs are unmodified.','Actual native live-plan/provider/proof-reader/judge run is recorded separately in report.json and completed screenshots; those are not mislabeled as the static Source fixture.','Header/sidebar/transcript differences remain broader port work. Waiting-light phase may differ.','Source panel morph, word blur/slide, progress interpolation and proof-height transitions remain animation follow-up; endpoint pairs do not establish motion parity.']}
manifest['full_parity_attested']=False
manifest['source_report_sha256']=hashlib.sha256((ROOT/'rust/visual/plan-original/report.json').read_bytes()).hexdigest()
manifest['native_report_sha256']=hashlib.sha256((ROOT/'rust/visual/native/plan-smoke/report.json').read_bytes()).hexdigest()
manifest['source_hashes']={path:hashlib.sha256((ROOT/path).read_bytes()).hexdigest()for path in ['src/chat/chat.js','src/agent/agent-plan.js','src/agent/plan-proof.js','src/agent/plan-island.js','rust/visual/fixtures/live-plan.json','rust/scripts/capture-plan.cjs']}
(output/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
rows=''.join(f'<section><h2>{html.escape(pair["screen"])}</h2><div class="pair"><figure><figcaption>Electron Source</figcaption><img src="../../../{pair["source"]}"></figure><figure><figcaption>GPUI native</figcaption><img src="../../../{pair["native"]}"></figure></div></section>'for pair in pairs)
(output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria native plan comparison</title><style>body{background:#151a1e;color:#eee;font:15px system-ui;margin:24px}h1,h2{font-weight:550}.pair{display:flex;gap:16px}figure{margin:0;width:50%}img{display:block;width:100%;margin:8px 0}p{max-width:1100px;color:#bcc5cb}</style><h1>PlanIsland Source/native comparison</h1>'+''.join('<p>'+html.escape(note)+'</p>'for note in manifest['notes'])+rows)
print(json.dumps({'pairs':len(pairs),'native_checks':len(report['checks']),'binary_sha256':report['binary_sha256']}))
