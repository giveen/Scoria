#!/usr/bin/env python3
"""Index unchanged full-frame Source/native screenshots with exact provenance."""
from pathlib import Path
import hashlib,html,json,struct,os
ROOT=Path(__file__).resolve().parents[2]
def digest(path):return hashlib.sha256(path.read_bytes()).hexdigest()
def frame(path):
    data=path.read_bytes();assert data[:8]==b'\x89PNG\r\n\x1a\n'
    width,height=struct.unpack('>II',data[16:24]);assert(width,height)==(1280,840)
    return {'path':path.relative_to(ROOT).as_posix(),'width':width,'height':height,'sha256':digest(path)}
def main():
    original=Path(os.environ.get('SCORIA_AGY_COMPARE_SOURCE',ROOT/'rust/visual/antigravity-card-original'));native=Path(os.environ.get('SCORIA_AGY_COMPARE_NATIVE',ROOT/'rust/visual/native/antigravity-card-smoke'))
    source_report=json.loads((original/'report.json').read_text());native_report=json.loads((native/'report.json').read_text())
    assert not source_report.get('error')and native_report.get('error')is None
    assert len(native_report['checks'])>=30 and all(check['passed']for check in native_report['checks'])
    pairs=[]
    for state,source_name,native_name,description in [
        ('idle','idle','idle','Disabled; no account probe or transient key.'),
        ('connected','connected','key-connected','Connected via agy, Owned tier, one model, transient key cleared.'),
        ('waiting','waiting','waiting','Disconnected account; Gemini login pending with owned-delayed-key still masked.'),
        ('refused','refused','refused','Connect refused as not signed in; empty key field.'),
        ('key-masked','key-masked','key-masked','Not-signed-in explanation plus the same typed owned-rejected-key, masked before submit.'),
    ]:
        pairs.append({'state':state,'description':description,'source':frame(original/f'electron-basalt-antigravity-card-{source_name}.png'),'native':frame(native/f'gpui-state-antigravity-card-{native_name}.png')})
    residuals=[
        'Approximate idle y coordinates from full-frame inspection: Source/native All services 229/220; Antigravity hero 267/259; Connect 348/353; key row 392/396; address row 654/666.',
        'Hint line wrapping differs. Source provider rows use 14px vertical padding; native currently uses 18px. Source labels use 15px/22.5px; native currently uses 14px/20px.',
        'Source title explicitly uses 27px/1.15 leading and subtitle 13px/18px. Native inherits title/subtitle leading. Source back control has 4px vertical padding; native back does not.',
        'The Source waiting text has a 1.9-second compact-wave gradient; native waiting text is static. Stills do not establish motion parity.',
        'Shared outer rim, close glyph and scrollbars differ and belong to the separate shared-settings chrome work. Native field typography and font shaping also differ.',
    ]
    visual=os.environ.get('SCORIA_AGY_COMPARE_VISUAL')=='1'
    if visual:
        residuals=[
            'Source title letter-spacing is -0.01em. Native GPUI title text currently uses its default letter spacing; glyph metrics/rasterization can still differ.',
            'Shared settings glass remains an explicit opaque fallback; full live blur is not implemented. Shared frame/scrollbar behavior is reviewed in its own checkpoint.',
            'The native waiting component honors GPUI reduced motion and stops requesting frames when hidden. Production OS-to-GPUI reduced-motion synchronization remains a separate gap.',
            'The native gradient uses actual Source timing/gradient values with physical-pixel glyph clipping, not a CSS renderer. Antialiasing/text-input rendering still belongs to each platform renderer.',
        ]
    manifest={'scope':'Functional account-card checkpoint; visual differences remain explicit. These pairs are the same account/input states, not a pixel-identity claim.','native_binary_sha256':native_report['binary_sha256'],'native_capture':'Guarded private-profile binary from the full working tree; no claim that a clean HEAD alone produced it.','source_owners':{path:digest(ROOT/path)for path in ['src/settings/settings.js','desktop/antigravity.js','src/styles/media-settings.css']},'reports':{'source':digest(original/'report.json'),'native':digest(native/'report.json')},'pairs':pairs,'remaining_visual_work':residuals}
    if visual:
        manifest['scope']='Source typography/spacing and native account-waiting gradient follow-up. These raw full-frame pairs do not attest pixel-identical rendering.'
        manifest['source_geometry']=source_report['antigravityMetrics'];manifest['source_wave']=source_report['accountWave']
        manifest['source_field_values']={'address':native_report.get('fixture_address'),'waiting_key':'owned-delayed-key','masked_key':'owned-rejected-key'}
    (native/'comparison.json').write_text(json.dumps(manifest,indent=2)+'\n')
    body=[]
    for pair in pairs:
        columns=[]
        for label,key in [('Original Electron','source'),('Native GPUI','native')]:
            item=pair[key]
            relative=Path(os.path.relpath(ROOT/item['path'],native))
            columns.append(f'<figure><figcaption>{label} · {item["width"]}×{item["height"]}</figcaption><a href="{relative}"><img src="{relative}" alt="{label} {pair["state"]}"></a><code>{item["sha256"]}</code></figure>')
        body.append(f'<section id="{pair["state"]}"><h2>{pair["state"]}</h2><p>{html.escape(pair["description"])}</p><div class="pair">'+''.join(columns)+'</div></section>')
    document='<!doctype html><meta charset="utf-8"><title>Antigravity account card comparison</title><style>body{font:15px system-ui;background:#121719;color:#ddd;margin:24px}a{color:#f98b55}section{margin:32px 0}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0;min-width:0}img{width:100%;height:auto;display:block;margin:8px 0}code{font-size:11px;overflow-wrap:anywhere}body.full .pair{grid-template-columns:1280px 1280px}body.full img{width:1280px}li{margin:8px 0}</style><h1>Antigravity: original and native</h1><p>Unchanged full-frame screenshots. Click a frame for its raw PNG. Functional parity evidence with explicit visual work remaining.</p><button onclick="document.body.classList.toggle(\'full\')">Toggle full-size frames</button><p>Native binary SHA-256 <code>'+manifest['native_binary_sha256']+'</code> · <a href="comparison.json">Exact manifest</a></p><ul>'+''.join('<li>'+html.escape(value)+'</li>'for value in residuals)+'</ul>'+''.join(body)
    (native/'index.html').write_text(document+'\n');print(json.dumps({'pairs':len(pairs),'native_binary':manifest['native_binary_sha256'],'index':str(native/'index.html')}))
if __name__=='__main__':main()
