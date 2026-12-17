#!/usr/bin/env python3
"""Pair actual Electron Appearance screens with native theme-preview captures."""
import json, os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
output = ROOT / 'rust/visual/theme-preview-comparison'
output.mkdir(parents=True, exist_ok=True)
native = ROOT / 'rust/visual/native/theme-preview-smoke'
capture = json.loads((native / 'capture-report.json').read_text())
pairs, rows = [], []
for frame in capture['captures']:
    theme = frame['theme']
    original = ROOT / f'rust/visual/baseline/electron-{theme}-settings-appearance.png'
    current = native / frame['file']
    assert original.is_file() and current.is_file()
    pairs.append({'theme': theme, 'original': str(original.relative_to(ROOT)), 'native': str(current.relative_to(ROOT))})
    rows.append(f'<h2>{theme}</h2><div class="pair"><img alt="Electron original" src="{os.path.relpath(original, output)}"><img alt="Native GPUI" src="{os.path.relpath(current, output)}"></div>')
(output / 'report.json').write_text(json.dumps({'binary_sha256': capture['binary_sha256'], 'pairs': pairs}, indent=2) + '\n')
(output / 'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria Appearance comparison</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair img{width:49%;object-fit:contain;align-self:start}</style><h1>Electron source / GPUI native Appearance</h1><p>Compare the four theme miniatures, selection ring, check mark, labels and diagonal System preview. Actual application windows, with isolated profiles. Fonts, settings scrollbars, other Appearance controls and background sidebar still differ. This is a bounded theme-preview comparison, not a full Appearance parity claim. The original Basalt default swatch is white; native Basalt currently uses its accent. Transition animation and focus-visible styling remain open.</p>' + ''.join(rows))
