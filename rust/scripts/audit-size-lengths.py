#!/usr/bin/env python3
"""Read-only inventory for the explicit GPUI design-length conversion.

Only literal style arguments are mechanical candidates. Every other px call,
including measured geometry, stays in the manual review list. This script never
rewrites source or changes a Git index.
"""
import json
from pathlib import Path
import re

root = Path(__file__).resolve().parents[1] / "app" / "src"
styles = set("w h min_w min_h max_w max_h size min_size max_size gap gap_x gap_y p px py pl pr pt pb m mx my ml mr mt mb top bottom left right inset border border_t border_b border_l border_r rounded rounded_t rounded_b rounded_l rounded_r text_size line_height".split())
paths = [root / "ui.rs", root / "input.rs", root / "markdown.rs", *sorted((root / "ui").glob("*.rs"))]
result = {"literal_design_candidates": [], "manual_geometry_review": [], "fixed_utilities_review": []}
for path in paths:
    text = path.read_text()
    for match in re.finditer(r"(?<![.\w])px\(", text):
        start = match.end()
        depth, end = 1, start
        while end < len(text) and depth:
            depth += (text[end] == "(") - (text[end] == ")")
            end += 1
        argument = text[start:end-1].strip()
        prefix = re.search(r"\.([a-z_]+)\(\s*$", text[max(0, match.start()-60):match.start()])
        method = prefix.group(1) if prefix else None
        entry = {"file": str(path.relative_to(root)), "line": text.count("\n", 0, match.start())+1, "argument": argument, "method": method}
        category = "literal_design_candidates" if method in styles and re.fullmatch(r"-?\d+(?:\.\d*)?", argument) else "manual_geometry_review"
        # Parent owns current source Look parity: inventory it, do not convert it yet.
        entry["held_by_root"] = path.name in {"appearance_panel.rs", "theme_panel.rs"}
        result[category].append(entry)
    # GPUI rounded_sm/md/lg/... already use rems; border_N helpers use Pixels.
    for match in re.finditer(r"\.border(?:_[tblrxy])?_[1-9]\(\)", text):
        result["fixed_utilities_review"].append({"file": str(path.relative_to(root)), "line": text.count("\n", 0, match.start())+1,"expression":match.group(),"held_by_root":path.name in {"appearance_panel.rs", "theme_panel.rs"}})
print(json.dumps({"counts": {key: len(value) for key,value in result.items()}, **result}, indent=2))
