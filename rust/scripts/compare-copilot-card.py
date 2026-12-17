#!/usr/bin/env python3
"""Present actual Electron and native fixture captures without altering images."""
from pathlib import Path
import hashlib, html, json

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / 'rust/visual/copilot-card-comparison'
PAIRS = [('idle', 'idle'), ('cli-connected', 'cli-connected'),
         ('cli-waiting', 'cli-waiting'), ('token-accepted', 'token-accepted'),
         ('token-rejected', 'token-rejected')]

def main():
    OUT.mkdir(parents=True, exist_ok=True)
    rows, manifest = [], []
    for original, native in PAIRS:
        paths = [ROOT / f'rust/visual/copilot-card-original/electron-basalt-copilot-card-{original}.png',
                 ROOT / f'rust/visual/native/copilot-card-smoke/gpui-state-copilot-card-{native}.png']
        images = []
        for name, path in zip(['Electron original', 'GPUI native'], paths):
            manifest.append({'path':str(path.relative_to(ROOT)), 'sha256':hashlib.sha256(path.read_bytes()).hexdigest()})
            images.append(f'<figure><figcaption>{name}</figcaption><img src="../{html.escape(str(path.relative_to(ROOT / "rust/visual")))}"></figure>')
        rows.append(f'<h2>{html.escape(original)}</h2><div>{"".join(images)}</div>')
    (OUT / 'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Copilot card comparison</title><style>body{background:#14191d;color:#ddd;font:16px system-ui;margin:24px}div{display:flex;gap:16px}figure{margin:0;width:50%}img{width:100%}figcaption{padding:8px}</style><h1>Copilot account card</h1><p>Original Electron and actual native screenshots; isolated fixtures, no live accounts. Layout and text are comparable; rendering differs between engines. Native waiting currently lacks the original text shimmer.</p>'+''.join(rows))
    (OUT / 'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')

if __name__ == '__main__': main()
