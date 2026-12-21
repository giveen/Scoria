#!/usr/bin/env python3
"""Rebuild a literal Source/native MCP screen comparison with exact input hashes."""
import hashlib,html,json
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
VISUAL=ROOT/'rust/visual'
def sha(path):return hashlib.sha256(path.read_bytes()).hexdigest()
def main():
    source=VISUAL/'mcp-card-original';native=VISUAL/'native/mcp-card-smoke';output=VISUAL/'mcp-card-comparison';output.mkdir(exist_ok=True)
    report=json.loads((native/'report.json').read_text());assert report['error'] is None
    original=json.loads((source/'report.json').read_text());assert not original.get('error')
    manifest={'fullParity':False,'nativeBinary':report['binary_sha256'],'sourceFiles':{name:sha(ROOT/name) for name in ['desktop/mcp.js','src/settings/settings-mcp.js','src/styles/settings-mcp.css','src/styles/media-settings.css','src/styles/overlays.css','src/styles/tokens.css','src/i18n/i18n.js','index.html']},'fixture':sha(native/'source-fixture.json'),'pairs':[],'residuals':['Native explicit trust is retained: discovery Add saves an inert, untrusted configuration; Source adds enabled configurations immediately.','Shared glass/backdrop rendering, surrounding sidebar state and font rasterization remain outside this dedicated panel comparison.','Error frames use actual original-SDK/native initialization refusal against separate private executable copies; their disposable absolute command paths differ.','The native component consumes the GPUI reduced-motion flag; automatic OS reduced-motion synchronization remains a separate application gap.','Switch spring/background transitions and button press-scale animation remain unported; connecting status uses the original1.2s CSS timing and easing.','The generic Add/Edit/Import forms still need their own full visual comparison; all existing functional form assertions are retained.']}
    for name in ['cards','tools','resources','prompts','discovery','disabled','connecting','error']:
        paths=[source/f'electron-basalt-mcp-{name}.png',native/report['screens'][name]]
        frames=[]
        for path in paths:
            with Image.open(path) as image:size=list(image.size)
            frames.append({'path':str(path.relative_to(VISUAL)),'sha256':sha(path),'dimensions':size})
        manifest['pairs'].append({'state':name,'source':frames[0],'native':frames[1]})
    (output/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    sections=[]
    for pair in manifest['pairs']:
        images=''.join(f'<figure><figcaption>{label}</figcaption><a href="../{item["path"]}"><img src="../{item["path"]}" alt="{label} {pair["state"]}"></a><code>{item["sha256"]}</code></figure>' for label,item in [('Source',pair['source']),('GPUI',pair['native'])])
        sections.append(f'<section><h2>{html.escape(pair["state"])}</h2><div class="pair">{images}</div></section>')
    notes=''.join(f'<li>{html.escape(note)}</li>' for note in manifest['residuals'])
    (output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>MCP settings comparison</title><style>body{background:#111820;color:#e9ecee;font:15px system-ui;margin:24px}.pair{display:flex;gap:12px}figure{margin:0;min-width:0;flex:1}img{width:100%}code{font-size:10px;overflow-wrap:anywhere}section{margin:32px 0}a{color:#83b8ef}</style><h1>Source / GPUI MCP settings</h1><p>Actual unaltered full frames. Full appearance parity is not asserted. Native binary: <code>'+report['binary_sha256']+'</code>.</p><ul>'+notes+'</ul>'+''.join(sections))
if __name__=='__main__':main()
