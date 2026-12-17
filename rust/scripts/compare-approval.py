#!/usr/bin/env python3
"""Compare untouched original/native approval screenshots; no image synthesis."""
import json
import os
from pathlib import Path
from PIL import Image, ImageChops, ImageStat

ROOT = Path(__file__).resolve().parents[2]
source = ROOT / 'rust/visual/approval-baseline'
native = ROOT / 'rust/visual/native/approval-smoke'
output = ROOT / 'rust/visual/approval-comparison'
output.mkdir(parents=True, exist_ok=True)
pairs = [('Command and app-derived deletion', 'command'), ('Expanded original command', 'command-details'), ('Expanded exact file edit', 'file-details'), ('Failed save leaves the decision pending', 'save-error')]
rows, report = [], []
for name, suffix in pairs:
    a = source / f'electron-basalt-approval-{suffix}.png'
    b = native / f'gpui-state-approval-{suffix}.png'
    with Image.open(a).convert('RGB') as old, Image.open(b).convert('RGB') as new:
        report.append({'name': name, 'source_size': old.size, 'native_size': new.size, 'mean_absolute_rgb_difference': sum(ImageStat.Stat(ImageChops.difference(old, new)).mean) / 3 if old.size == new.size else None})
    rows.append(f'<h2>{name}</h2><div class="pair"><figure><figcaption>Original Electron</figcaption><img src="{os.path.relpath(a, output)}" alt="Original {name}"></figure><figure><figcaption>Native GPUI</figcaption><img src="{os.path.relpath(b, output)}" alt="Native {name}"></figure></div>')
(output / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
(output / 'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria approval cards</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}.pair figure{margin:0;width:49%}.pair img{width:100%;height:auto}figcaption{padding-bottom:8px}</style><h1>Original Electron / native GPUI approval cards</h1><p>The original captures use unchanged AgentTools descriptions and actual ApprovalCard/Deck components, with an owned rejecting save callback for the error state. Native captures use real loopback-provider tool requests, approvals, filesystem effects and an owned failing storage destination. The command, purpose and edited text match. Native later states retain earlier live turns; the original renderer fixture keeps one question. Whole-screen difference includes that history, sidebars and message toolbars and is not a parity score. Native details now use the original padding, font size, line height, sign column, theme colors and full-width diff row backgrounds. Small border/font-metric differences remain, alongside word/reveal/deck animation, queued-card stack, hover tooltips and text selection.</p>' + ''.join(rows))
print(json.dumps(report, indent=2))
