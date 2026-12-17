#!/usr/bin/env python3
"""Review matching actual Source/native ask_user poses without altering images."""
import hashlib,html,json,os
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
out=ROOT/'rust/visual/ask-comparison';out.mkdir(parents=True,exist_ok=True)
source=ROOT/'rust/visual/ask-original';native=Path(os.environ.get('SCORIA_ASK_OUTPUT',ROOT/'rust/visual/native/ask-smoke'))
report=json.loads((native/'report.json').read_text());assert report['error']is None
pairs=[('single','single-single'),('own-text','single-own-text'),('deck','deck-deck'),('multiple','deck-multiple'),('multiple-selected','deck-multiple-selected'),('record','single-record'),('deck-record','deck-deck-record')]
rows=[];manifest={'source':'actual Electron AskDeck rendering, inert owned settle callback','native':'actual GPUI ask_user tool request/user response, owned loopback provider','native_binary_sha256':report['binary_sha256'],'pairs':[],'notes':['Same owned questions and initial transcript,1280×840.','Native header retains End while the composer is a question deck.','Shared sidebar/header/transcript toolbar differences remain outside this Ask unit.','Native reveal rows and interaction timing are ported; arbitrary card rotation/height morph are a remaining rendering gap.']}
manifest['full_parity_attested']=False
manifest['source_hashes']={name:hashlib.sha256((ROOT/name).read_bytes()).hexdigest()for name in ['src/agent/ask-card.js','src/chat/chat.js','src/styles/overlays.css','rust/visual/fixtures/ask-user.json','rust/scripts/capture-ask.cjs']}
manifest['source_report_sha256']=hashlib.sha256((source/'report.json').read_bytes()).hexdigest()
manifest['native_report_sha256']=hashlib.sha256((native/'report.json').read_bytes()).hexdigest()
for name,stem in pairs:
 a=source/f'electron-basalt-ask-{name}.png';b=native/f'gpui-state-{stem}.png'
 assert Image.open(a).size==Image.open(b).size==(1280,840)
 manifest['pairs'].append({'name':name,'source':str(a.relative_to(ROOT)),'native':str(b.relative_to(ROOT)),'source_sha256':hashlib.sha256(a.read_bytes()).hexdigest(),'native_sha256':hashlib.sha256(b.read_bytes()).hexdigest()})
 rows.append(f'<section><h2>{html.escape(name)}</h2><div class="pair"><figure><img src="{html.escape(os.path.relpath(a,out))}"><figcaption>Source Electron</figcaption></figure><figure><img src="{html.escape(os.path.relpath(b,out))}"><figcaption>Native GPUI</figcaption></figure></div></section>')
(out/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
(out/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Ask cards comparison</title><style>body{background:#101317;color:#ddd;font:16px system-ui;margin:24px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0}img{width:100%;border:1px solid #444}figcaption{padding:8px}section{margin:28px 0}li{margin:8px 0}</style><h1>Actual Source and native ask_user cards</h1><p>Native binary '+manifest['native_binary_sha256']+'</p><ul>'+''.join('<li>'+html.escape(note)+'</li>'for note in manifest['notes'])+'</ul>'+''.join(rows))
print(json.dumps({'pairs':len(pairs),'binary_sha256':report['binary_sha256'],'output':str(out)},indent=2))
