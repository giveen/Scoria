#!/usr/bin/env python3
"""Pair unaltered settings captures; do not infer pixel parity from a gallery."""
import hashlib
import html
import json
import os
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]


def frame(path):
    with Image.open(path) as image:
        dimensions = list(image.size)
    assert dimensions == [1280, 840], (path, dimensions)
    return {"path": path.relative_to(ROOT).as_posix(), "sha256": hashlib.sha256(path.read_bytes()).hexdigest(), "dimensions": dimensions}


def main():
    output = ROOT / "rust/visual/settings-frame-comparison"
    output.mkdir(parents=True, exist_ok=True)
    pairs, rows, reports, binaries = [], [], [], set()
    for directory in ["settings-frame-final", "settings-frame-bottom"]:
        source = ROOT / "rust/visual/native" / directory
        report_path = source / "capture-report.json"
        report = json.loads(report_path.read_text())
        assert not report["missing"], report["missing"]
        binaries.add(report["binary_sha256"])
        reports.append({"path": report_path.relative_to(ROOT).as_posix(), "sha256": hashlib.sha256(report_path.read_bytes()).hexdigest()})
        for capture in report["captures"]:
            name = f"{capture['theme']}-{capture['screen']}"
            original = ROOT / f"rust/visual/baseline/electron-{name}.png"
            native = source / capture["file"]
            pairs.append({"state": name, "electron": frame(original), "gpui": frame(native)})
            rows.append(f'<section><h2>{html.escape(name)}</h2><div class="pair"><figure><figcaption>Electron</figcaption><img src="{html.escape(os.path.relpath(original, output))}"></figure><figure><figcaption>GPUI</figcaption><img src="{html.escape(os.path.relpath(native, output))}"></figure></div></section>')
    assert len(binaries) == 1, "All settings captures must use one pinned binary"
    assert len(pairs) == 36 and len({pair["state"] for pair in pairs}) == 36
    residuals = [
        "Settings body controls, typography and row spacing still have page-specific differences; this checkpoint addresses the shared frame and focus behavior.",
        "Source scrollbar and scroll-edge fades, panel transitions, spring navigation glider and hover/press motion remain open.",
        "Responsive narrow/short geometry, custom appearance combinations and real Windows/macOS rendering require separate validation.",
        "Background app/sidebar/message chrome still differs from Electron. Full application parity is not attested.",
    ]
    manifest = {"full_parity_attested": False, "native_binary_sha256": next(iter(binaries)), "reports": reports, "pairs": pairs, "residuals": residuals}
    (output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    (output / "index.html").write_text('<!doctype html><meta charset="utf-8"><title>Scoria settings comparison</title><style>body{background:#111820;color:#e8ecef;font:15px system-ui;margin:24px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0}img{width:100%}section{margin-top:32px}</style><h1>Settings frame: Electron / GPUI</h1><p>Actual unaltered windows. Complete parity is not attested.</p><ul>' + ''.join('<li>' + html.escape(item) + '</li>' for item in residuals) + '</ul>' + ''.join(rows))
    print(json.dumps({"pairs": len(pairs), "binary_sha256": next(iter(binaries)), "full_parity_attested": False}))


if __name__ == "__main__":
    main()
