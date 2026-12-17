#!/usr/bin/env python3
"""Compare real Electron/GPUI captures without treating a screenshot as feature proof."""

import argparse
import html
import json
import os
from pathlib import Path
from urllib.parse import quote

from PIL import Image, ImageChops, ImageStat


def compare(baseline: Path, native: Path, output: Path, pairs=None, only=None) -> dict:
    output.mkdir(parents=True, exist_ok=True)
    rows = []
    for original in sorted(baseline.glob("electron-*.png")):
        name = original.name.removeprefix("electron-")
        if only is not None and name.removesuffix('.png') not in only:
            continue
        replacement = native / (pairs or {}).get(name.removesuffix('.png'), f"gpui-{name}")
        row = {"screen": name.removesuffix(".png"), "electron": str(original.resolve())}
        if not replacement.is_file():
            row["status"] = "missing native capture"
        else:
            row["gpui"] = str(replacement.resolve())
            with Image.open(original) as first, Image.open(replacement) as second:
                row["electron_size"] = first.size
                row["gpui_size"] = second.size
                if first.size != second.size:
                    row["status"] = "different capture dimensions"
                else:
                    difference = ImageChops.difference(first.convert("RGB"), second.convert("RGB"))
                    row["status"] = "captured; requires visual and functional review"
                    row["mean_absolute_rgb_error"] = round(sum(ImageStat.Stat(difference).mean) / 3, 3)
                    red, green, blue = difference.split()
                    histogram = ImageChops.lighter(ImageChops.lighter(red, green), blue).histogram()
                    row["pixels_changed_more_than_16_levels_pct"] = round(100 * sum(histogram[17:]) / (first.width * first.height), 3)
                    difference_file = output / f"difference-{name}"
                    difference.save(difference_file)
                    row["difference"] = str(difference_file.resolve())
        rows.append(row)
    report = {"note": "Pixel differences describe visual change, not functional parity. Missing views are not passes.", "screens": rows}
    (output / "comparison.json").write_text(json.dumps(report, indent=2) + "\n")
    parts = ['<!doctype html><meta charset="utf-8"><title>Scoria Electron / GPUI comparison</title>',
             '<style>body{font:15px system-ui;background:#151a1f;color:#ddd;margin:24px}section{margin:30px 0} .pair{display:flex;gap:12px}figure{margin:0;flex:1;min-width:0}img{width:100%;border:1px solid #555}figcaption{padding:8px 0;color:#aaa}p{color:#bbb}</style>',
             '<h1>Scoria Electron / GPUI comparison</h1><p>Pixel metrics describe visual changes. They do not establish behavioral parity.</p>']
    for row in rows:
        parts.append(f'<section><h2>{html.escape(row["screen"])}</h2><p>{html.escape(row["status"])}</p><div class="pair">')
        for key, label in (("electron", "Electron baseline"), ("gpui", "GPUI native")):
            if key in row:
                relative = Path(os.path.relpath(row[key], output.resolve())).as_posix()
                parts.append(f'<figure><img loading="lazy" src="{html.escape(quote(relative))}"><figcaption>{label}</figcaption></figure>')
        parts.append('</div>')
        if "mean_absolute_rgb_error" in row:
            parts.append(f'<p>Mean RGB error: {row["mean_absolute_rgb_error"]} / 255; changed pixels (&gt;16): {row["pixels_changed_more_than_16_levels_pct"]}%.</p>')
        parts.append('</section>')
    (output / "index.html").write_text("\n".join(parts) + "\n")
    return {"baseline_screens": len(rows), "matched_captures": sum("gpui" in row for row in rows), "missing_captures": sum("gpui" not in row for row in rows), "report": str((output / "index.html").resolve())}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, default=Path(__file__).parent / "baseline")
    parser.add_argument("--native", type=Path, required=True)
    parser.add_argument("--output", type=Path, default=Path(__file__).parent / "comparison")
    parser.add_argument("--pairs", type=Path, help="Explicit reference-screen to native-filename mapping")
    parser.add_argument("--only", action="append", help="Limit this comparison to named baseline screens")
    args = parser.parse_args()
    print(json.dumps(compare(args.baseline, args.native, args.output, json.loads(args.pairs.read_text()) if args.pairs else None, args.only)))
